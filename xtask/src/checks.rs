//! Extra quality-gate subcommands kept separate from `cargo xtask ci`:
//! `wasm`, `ext`, `python`, and `deny`.
//!
//! `cargo xtask ci` stays lean so upstream runners without `wasm32-unknown-unknown`,
//! Node.js, Python, or `cargo-deny` do not break. Contributors and targeted jobs
//! invoke these subcommands explicitly.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;

const WASM_TARGET: &str = "wasm32-unknown-unknown";
const WASM_MANIFEST: &str = "apps/grammarcraft-browser-extension/wasm/Cargo.toml";
const EXT_DIR: &str = "apps/grammarcraft-browser-extension";
const EXT_REQUIRED_JS: &[&str] = &["background.js", "content.js", "popup.js"];
const EXT_OPTIONAL_JS: &[&str] = &["lib/text_utils.js"];
const PYTHON_SCRIPT_DIRS: &[&str] = &["training", "benchmarks"];
const PYTHON_TEST_DIR: &str = "training/tests";

/// `cargo xtask wasm`: clippy the browser-extension WASM crate and check
/// `grammarcraft-core` + `grammarcraft-rules` against `wasm32-unknown-unknown`.
pub fn cmd_wasm(root: &Path) -> Result<(), String> {
    ensure_wasm_target(root)?;

    let mut clippy = cargo_in(root);
    clippy.args([
        "clippy",
        "--manifest-path",
        WASM_MANIFEST,
        "--target",
        WASM_TARGET,
        "--",
        "-D",
        "warnings",
    ]);
    crate::run(
        clippy,
        &format!(
            "cargo clippy --manifest-path {WASM_MANIFEST} --target {WASM_TARGET} -- -D warnings"
        ),
    )?;

    let mut check = cargo_in(root);
    check.args([
        "check",
        "-p",
        "grammarcraft-core",
        "-p",
        "grammarcraft-rules",
        "--target",
        WASM_TARGET,
    ]);
    crate::run(
        check,
        &format!("cargo check -p grammarcraft-core -p grammarcraft-rules --target {WASM_TARGET}"),
    )
}

/// `cargo xtask ext`: syntax-check browser extension JS files with `node --check`,
/// run `smoke-test.mjs` when `dist/grammarcraft_wasm.wasm` exists, and run
/// `extension.test.mjs` when present.
pub fn cmd_ext(root: &Path) -> Result<(), String> {
    for rel_path in ext_js_files(root) {
        let mut command = tool_in(root, "node");
        command.arg("--check").arg(&rel_path);
        run_tool(
            command,
            &format!("node --check {}", rel_path.display()),
            "install Node.js 18+ and ensure `node` is on PATH",
        )?;
    }

    let wasm_bundle = root.join(EXT_DIR).join("dist/grammarcraft_wasm.wasm");
    let smoke_test = PathBuf::from(EXT_DIR).join("smoke-test.mjs");
    if wasm_bundle.is_file() && root.join(&smoke_test).is_file() {
        let mut command = tool_in(root, "node");
        command.arg(&smoke_test);
        run_tool(
            command,
            &format!("node {}", smoke_test.display()),
            "install Node.js 18+ and ensure `node` is on PATH",
        )?;
    } else {
        println!("ext: dist/grammarcraft_wasm.wasm not present; skipping smoke-test.mjs");
    }

    let ext_tests = PathBuf::from(EXT_DIR).join("extension.test.mjs");
    if root.join(&ext_tests).is_file() {
        let mut command = tool_in(root, "node");
        command.arg("--test").arg(&ext_tests);
        run_tool(
            command,
            &format!("node --test {}", ext_tests.display()),
            "install Node.js 18+ and ensure `node` is on PATH",
        )?;
    } else {
        println!("ext: extension.test.mjs not present; skipping node --test");
    }

    Ok(())
}

/// `cargo xtask python`: byte-compile `training/*.py` and `benchmarks/*.py`,
/// and run `python3 -m unittest discover -s training/tests -v` when present.
pub fn cmd_python(root: &Path) -> Result<(), String> {
    let scripts = collect_python_files(root, PYTHON_SCRIPT_DIRS)?;
    if !scripts.is_empty() {
        let mut command = tool_in(root, "python3");
        command.args(["-m", "py_compile"]);
        for script in &scripts {
            command.arg(script);
        }
        run_tool(
            command,
            &format!(
                "python3 -m py_compile ({} file(s) in training/ and benchmarks/)",
                scripts.len()
            ),
            "install Python 3 and ensure `python3` is on PATH",
        )?;
    }

    if root.join(PYTHON_TEST_DIR).is_dir() {
        let mut command = tool_in(root, "python3");
        command.args(["-m", "unittest", "discover", "-s", PYTHON_TEST_DIR, "-v"]);
        run_tool(
            command,
            &format!("python3 -m unittest discover -s {PYTHON_TEST_DIR} -v"),
            "install Python 3 and ensure `python3` is on PATH",
        )?;
    } else {
        println!("python: {PYTHON_TEST_DIR}/ not present; skipping unittest discovery");
    }

    Ok(())
}

/// `cargo xtask deny`: check workspace dependency licenses with `cargo-deny`.
pub fn cmd_deny(root: &Path) -> Result<(), String> {
    let installed = cargo_in(root)
        .args(["deny", "--version"])
        .output()
        .is_ok_and(|out| out.status.success());
    if !installed {
        return Err(missing_cargo_deny_message());
    }

    let mut command = cargo_in(root);
    command.args(["deny", "check", "licenses"]);
    crate::run(command, "cargo deny check licenses")
}

fn ensure_wasm_target(root: &Path) -> Result<(), String> {
    if let Ok(output) = tool_in(root, "rustup")
        .args(["target", "list", "--installed"])
        .output()
        && output.status.success()
    {
        let stdout = String::from_utf8_lossy(&output.stdout);
        return if has_installed_target(&stdout, WASM_TARGET) {
            Ok(())
        } else {
            Err(missing_wasm_target_message())
        };
    }

    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
    if let Ok(output) = tool_in(root, &rustc)
        .args(["--print", "target-libdir", "--target", WASM_TARGET])
        .output()
        && output.status.success()
    {
        let libdir = String::from_utf8_lossy(&output.stdout);
        let path = Path::new(libdir.trim());
        if path.is_dir() {
            return Ok(());
        }
    }

    Err(missing_wasm_target_message())
}

pub(crate) fn has_installed_target(rustup_stdout: &str, target: &str) -> bool {
    rustup_stdout.lines().any(|line| line.trim() == target)
}

pub(crate) fn missing_wasm_target_message() -> String {
    format!(
        "Rust target `{WASM_TARGET}` is not installed.\n\
         Install it with:\n  rustup target add {WASM_TARGET}"
    )
}

pub(crate) fn missing_cargo_deny_message() -> String {
    "cargo-deny is not installed.\n\
     Install it with:\n  cargo install cargo-deny --locked"
        .to_owned()
}

pub(crate) fn ext_js_files(root: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = EXT_REQUIRED_JS
        .iter()
        .map(|name| PathBuf::from(EXT_DIR).join(name))
        .collect();
    for optional in EXT_OPTIONAL_JS {
        let rel = PathBuf::from(EXT_DIR).join(optional);
        if root.join(&rel).is_file() {
            files.push(rel);
        }
    }
    files
}

/// Returns sorted paths relative to `root` for every direct `*.py` file in `dirs`.
pub(crate) fn collect_python_files(root: &Path, dirs: &[&str]) -> Result<Vec<PathBuf>, String> {
    let mut files = Vec::new();
    for dir in dirs {
        let full_dir = root.join(dir);
        let entries = std::fs::read_dir(&full_dir)
            .map_err(|error| format!("{}: {error}", full_dir.display()))?;
        for entry in entries {
            let entry = entry.map_err(|error| format!("{}: {error}", full_dir.display()))?;
            let file_type = entry
                .file_type()
                .map_err(|error| format!("{}: {error}", entry.path().display()))?;
            if !file_type.is_file() {
                continue;
            }
            let path = entry.path();
            if path.extension().and_then(std::ffi::OsStr::to_str) == Some("py") {
                files.push(PathBuf::from(dir).join(entry.file_name()));
            }
        }
    }
    files.sort();
    Ok(files)
}

fn cargo_in(root: &Path) -> Command {
    let mut command = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    command.current_dir(root);
    command
}

fn tool_in(root: &Path, program: &str) -> Command {
    let mut command = Command::new(program);
    command.current_dir(root);
    command
}

fn run_tool(mut command: Command, what: &str, install_hint: &str) -> Result<(), String> {
    eprintln!("$ {what}");
    let status = command.status().map_err(|error| {
        if error.kind() == ErrorKind::NotFound {
            format!("{what}: tool not found ({install_hint})")
        } else {
            format!("{what}: could not start: {error}")
        }
    })?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{what}: exited with {status}"))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        collect_python_files, ext_js_files, has_installed_target, missing_cargo_deny_message,
        missing_wasm_target_message,
    };
    use std::path::PathBuf;

    fn unique_temp_dir(label: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |duration| duration.subsec_nanos());
        std::env::temp_dir().join(format!(
            "grammarcraft-xtask-{label}-{}-{nanos}",
            std::process::id()
        ))
    }

    #[test]
    fn installed_target_parser_matches_exact_lines() {
        let output = "x86_64-unknown-linux-gnu\nwasm32-unknown-unknown\r\naarch64-apple-darwin\n";
        assert!(has_installed_target(output, "wasm32-unknown-unknown"));
        assert!(!has_installed_target(output, "wasm32-wasip1"));
        assert!(!has_installed_target(
            "x86_64-unknown-linux-gnu\n",
            "wasm32-unknown-unknown"
        ));
    }

    #[test]
    fn actionable_install_messages_name_exact_commands() {
        assert!(missing_wasm_target_message().contains("rustup target add wasm32-unknown-unknown"));
        assert!(missing_cargo_deny_message().contains("cargo install cargo-deny --locked"));
    }

    #[test]
    fn ext_js_files_includes_optional_helper_only_when_present() {
        let root = unique_temp_dir("ext-js");
        let ext = root.join("apps/grammarcraft-browser-extension");
        std::fs::create_dir_all(&ext).ok();

        let baseline = ext_js_files(&root);
        assert_eq!(baseline.len(), 3);
        assert!(baseline.iter().any(|p| p.ends_with("background.js")));
        assert!(baseline.iter().any(|p| p.ends_with("content.js")));
        assert!(baseline.iter().any(|p| p.ends_with("popup.js")));

        std::fs::create_dir_all(ext.join("lib")).ok();
        std::fs::write(ext.join("lib/text_utils.js"), "").ok();
        let with_helper = ext_js_files(&root);
        let _ = std::fs::remove_dir_all(&root);

        assert_eq!(with_helper.len(), 4);
        assert!(with_helper.iter().any(|p| p.ends_with("lib/text_utils.js")));
    }

    #[test]
    fn collect_python_files_returns_sorted_direct_py_scripts() {
        let root = unique_temp_dir("py-files");
        std::fs::create_dir_all(root.join("training/__pycache__")).ok();
        std::fs::create_dir_all(root.join("benchmarks")).ok();
        std::fs::write(root.join("training/b.py"), "").ok();
        std::fs::write(root.join("training/a.py"), "").ok();
        std::fs::write(root.join("training/notes.md"), "").ok();
        std::fs::write(root.join("training/__pycache__/ignored.py"), "").ok();
        std::fs::write(root.join("benchmarks/run.py"), "").ok();

        let files = collect_python_files(&root, &["training", "benchmarks"]);
        let _ = std::fs::remove_dir_all(&root);

        let files = files.expect("temp dirs should be readable");
        assert_eq!(
            files,
            vec![
                PathBuf::from("benchmarks/run.py"),
                PathBuf::from("training/a.py"),
                PathBuf::from("training/b.py"),
            ]
        );
    }

    #[test]
    fn collect_python_files_errors_on_missing_directory() {
        let root = unique_temp_dir("py-missing");
        let _ = std::fs::remove_dir_all(&root);
        assert!(collect_python_files(&root, &["training"]).is_err());
    }
}
