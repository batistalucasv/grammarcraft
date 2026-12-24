use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;

use craft::automation::args::{ControlOptions, EnvNames, FlagNames, USAGE_EXIT_CODE, control_port};
use craft::automation::control::{ControlRequest, Reply};
use craft::automation::server::{Listening, serve};
use craft::ui::runtime::windows::WindowHost;
use grammarcraft_engine::CmdError;
use serde_json::{Value, json};

use crate::state::{GrammarCraftApp, SidebarTab};

#[derive(Debug, Clone, Default)]
pub struct LaunchArgs {
    pub control: ControlOptions,
    pub read_root: Option<PathBuf>,
    pub write_root: Option<PathBuf>,
    pub onnx_pt_dir: Option<PathBuf>,
    pub onnx_en_dir: Option<PathBuf>,
    pub model_file: Option<PathBuf>,
    pub files: Vec<String>,
    pub quick_review: bool,
    pub overlay: bool,
    pub initial_text: Option<String>,
    pub from_clipboard: bool,
    pub help: bool,
    pub version: bool,
}

pub fn parse_launch_args(raw: &[String]) -> Result<LaunchArgs, (i32, String)> {
    let mut parsed = LaunchArgs::default();
    let mut flags = ControlOptions::default();
    let mut i = 0usize;
    while let Some(arg) = raw.get(i) {
        if !parse_model_flag(arg, raw, &mut i, &mut parsed)? {
            parse_general_arg(arg, raw, &mut i, &mut parsed, &mut flags)?;
        }
        i += 1;
    }

    let env_names = EnvNames::for_app("GRAMMARCRAFT");
    let flag_names = FlagNames::default();
    let resolved = ControlOptions::resolve(flags, &env_names)
        .map_err(|e| (USAGE_EXIT_CODE, format!("error: {e}")))?;
    resolved
        .check(&flag_names, &env_names)
        .map_err(|e| (USAGE_EXIT_CODE, format!("error: {e}")))?;
    parsed.control = resolved;
    require_automation_roots(&parsed)?;
    Ok(parsed)
}

/// The control socket (flag or environment) must never run with unconfined file access.
pub(crate) fn require_automation_roots(parsed: &LaunchArgs) -> Result<(), (i32, String)> {
    if parsed.control.port.is_none() || parsed.help || parsed.version {
        return Ok(());
    }
    let missing: Vec<&str> = [
        (&parsed.read_root, "`--automation-read-root <DIR>`"),
        (&parsed.write_root, "`--automation-write-root <DIR>`"),
    ]
    .into_iter()
    .filter_map(|(root, flag)| root.is_none().then_some(flag))
    .collect();
    if missing.is_empty() {
        return Ok(());
    }
    Err((
        USAGE_EXIT_CODE,
        format!(
            "error: the control server requires {}",
            missing.join(" and ")
        ),
    ))
}

fn parse_model_flag(
    arg: &str,
    raw: &[String],
    i: &mut usize,
    parsed: &mut LaunchArgs,
) -> Result<bool, (i32, String)> {
    match arg {
        "--onnx-pt-dir" => {
            parsed.onnx_pt_dir = Some(non_empty_path(
                next_arg(raw, i, "--onnx-pt-dir")?,
                "--onnx-pt-dir",
            )?);
        }
        other if other.starts_with("--onnx-pt-dir=") => {
            parsed.onnx_pt_dir = Some(non_empty_path(
                other.trim_start_matches("--onnx-pt-dir="),
                "--onnx-pt-dir",
            )?);
        }
        "--onnx-en-dir" => {
            parsed.onnx_en_dir = Some(non_empty_path(
                next_arg(raw, i, "--onnx-en-dir")?,
                "--onnx-en-dir",
            )?);
        }
        other if other.starts_with("--onnx-en-dir=") => {
            parsed.onnx_en_dir = Some(non_empty_path(
                other.trim_start_matches("--onnx-en-dir="),
                "--onnx-en-dir",
            )?);
        }
        "--model-file" => {
            parsed.model_file = Some(non_empty_path(
                next_arg(raw, i, "--model-file")?,
                "--model-file",
            )?);
        }
        other if other.starts_with("--model-file=") => {
            parsed.model_file = Some(non_empty_path(
                other.trim_start_matches("--model-file="),
                "--model-file",
            )?);
        }
        _ => return Ok(false),
    }
    Ok(true)
}

fn parse_general_arg(
    arg: &str,
    raw: &[String],
    i: &mut usize,
    parsed: &mut LaunchArgs,
    flags: &mut ControlOptions,
) -> Result<(), (i32, String)> {
    match arg {
        "--help" | "-h" => parsed.help = true,
        "--version" | "-V" => parsed.version = true,
        "--quick-review" => parsed.quick_review = true,
        "--overlay" => parsed.overlay = true,
        "--from-clipboard" => parsed.from_clipboard = true,
        "--text" => {
            let val = next_arg(raw, i, "--text")?;
            parsed.initial_text = Some(val.to_owned());
        }
        other if other.starts_with("--text=") => {
            parsed.initial_text = Some(other.trim_start_matches("--text=").to_owned());
        }
        "--file" => {
            let val = next_arg(raw, i, "--file")?;
            parsed.files.push(val.to_owned());
        }
        other if other.starts_with("--file=") => {
            parsed
                .files
                .push(other.trim_start_matches("--file=").to_owned());
        }
        "--control" => {
            let val = next_arg(raw, i, "--control")?;
            let port = control_port(val).map_err(|_| {
                (
                    USAGE_EXIT_CODE,
                    format!("error: invalid value '{val}' for '--control <PORT>'"),
                )
            })?;
            flags.port = Some(port);
            flags.sources.port = Some(craft::automation::args::Source::Flag);
        }
        "--control-token" => {
            let val = next_arg(raw, i, "--control-token")?;
            flags.token = Some(val.to_owned());
            flags.sources.token = Some(craft::automation::args::Source::Flag);
        }
        "--control-token-file" => {
            let val = next_arg(raw, i, "--control-token-file")?;
            flags.token_file = Some(PathBuf::from(val));
            flags.sources.token_file = Some(craft::automation::args::Source::Flag);
        }
        "--automation-read-root" => {
            let val = next_arg(raw, i, "--automation-read-root")?;
            parsed.read_root = Some(PathBuf::from(val));
        }
        "--automation-write-root" => {
            let val = next_arg(raw, i, "--automation-write-root")?;
            parsed.write_root = Some(PathBuf::from(val));
        }
        other if other.starts_with('-') => {
            return Err((USAGE_EXIT_CODE, format!("error: unknown flag `{other}`")));
        }
        file => parsed.files.push(file.to_owned()),
    }
    Ok(())
}

fn non_empty_path(raw: &str, flag: &str) -> Result<PathBuf, (i32, String)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err((USAGE_EXIT_CODE, format!("error: `{flag}` requires a value")));
    }
    Ok(PathBuf::from(trimmed))
}

fn next_arg<'a>(raw: &'a [String], i: &mut usize, flag: &str) -> Result<&'a str, (i32, String)> {
    *i += 1;
    raw.get(*i)
        .map(String::as_str)
        .ok_or_else(|| (USAGE_EXIT_CODE, format!("error: `{flag}` requires a value")))
}

// Default deny: the automation roots confine file paths only, so commands that reach the OS
// selection or clipboard, AI consent or model downloads stay off this list.
pub(crate) const ALLOWED_COMMANDS: &[&str] = &[
    "doc.set_text",
    "doc.new",
    "doc.get",
    "doc.clear",
    "doc.save",
    "doc.open",
    "history.undo",
    "history.redo",
    "goals.set",
    "stats.measure",
    "review.check",
    "review.apply",
    "review.apply_all",
    "review.dismiss",
    "dict.add",
    "dict.remove",
    "dict.import",
    "dict.export",
    "style.add_rule",
    "style.remove_rule",
    "style.list",
    "style.export",
    "style.import",
    "style.preset",
    "snippet.add",
    "snippet.remove",
    "snippet.expand",
    "snippet.list",
    "ai.status",
    "ai.models",
    "ai.selectModel",
    "ai.rewrite",
    "ai.adjustTone",
    "ai.summarize",
    "ai.expand",
    "ai.draft",
    "ai.applyResult",
    "ai.discardResult",
    "similarity.check",
    "citations.validate",
    "citations.format",
    "translate.configure",
    "translate.live",
    "translate.status",
    "dataset.generate",
    "dataset.tag",
    "dataset.eval_frozen",
    "model.train_calibrate",
    "model.quantize",
    "model.benchmark_latency",
    "model.infer",
    "review.clarity_tone",
    "review.rewrite",
];

pub struct ControlServer {
    pub addr: std::net::SocketAddr,
    listening: Listening,
}

impl ControlServer {
    pub fn start(
        options: &ControlOptions,
        port: u16,
        host: WindowHost,
    ) -> Result<(Receiver<ControlRequest>, Self), String> {
        let listener = TcpListener::bind(("127.0.0.1", port))
            .map_err(|e| format!("cannot bind 127.0.0.1:{port}: {e}"))?;
        let token = options
            .server_token()
            .map_err(|e| format!("cannot configure control token: {e}"))?;
        let notice = options.token_notice(&token);
        let (rx, listening) = serve(listener, token, host)
            .map_err(|e| format!("cannot start control server: {e}"))?;
        let addr = listening.addr;
        eprintln!("control server listening on {addr}, {notice}");
        Ok((rx, Self { addr, listening }))
    }

    pub fn shut_down(self) {
        drop(self.listening);
    }
}

pub fn handle_request(
    app: &mut GrammarCraftApp,
    _ctx: &egui::Context,
    req: &ControlRequest,
) -> Reply {
    match req.method.as_str() {
        "engine.commands" => Reply::from_result(Ok(control_commands())),
        "engine.execute" => handle_execute(app, &req.params),
        "document.inspect" => Reply::from_result(Ok(inspect_document(app))),
        "ui.inspect" => Reply::from_result(Ok(inspect_ui(app))),
        "ui.accessTree" => Reply::access_tree(),
        other => Reply::from_result(Err(format!("unknown control method `{other}`"))),
    }
}

fn control_commands() -> Value {
    let mut commands = grammarcraft_engine::registry().describe();
    if let Some(list) = commands.as_array_mut() {
        list.retain(|spec| {
            spec["id"]
                .as_str()
                .is_some_and(|id| ALLOWED_COMMANDS.contains(&id))
        });
    }
    commands
}

pub(crate) fn handle_execute(app: &mut GrammarCraftApp, params: &Value) -> Reply {
    let Some(command) = params.get("command").and_then(Value::as_str) else {
        return Reply::from_result(Err("`command` (string) is required".to_owned()));
    };
    if !ALLOWED_COMMANDS.contains(&command) {
        return Reply::from_result(Err(refusal(command)));
    }
    let cmd_params = params
        .get("params")
        .cloned()
        .unwrap_or_else(|| Value::Object(serde_json::Map::new()));
    // A person may be editing this document: replacing it must be asked for.
    let replaces = matches!(command, "doc.new" | "doc.open");
    let discard = cmd_params.get("discard").and_then(Value::as_bool) == Some(true);
    if replaces && !discard && app.session.is_dirty() {
        return Reply::from_result(Err(format!(
            "`{command}` would discard unsaved changes; save first or pass \"discard\": true"
        )));
    }
    let document = app.session.document_id();
    let before = app.session.doc().text().to_owned();
    let result = app.dispatch(command, cmd_params).map_err(|e| e.to_string());
    if result.is_ok() {
        app.sync_editor_from_session();
    } else {
        app.sync_editor_if_changed(&before);
    }
    if app.session.document_id() != document {
        app.dismiss_prompts();
    }
    Reply::from_result(result)
}

fn refusal(command: &str) -> String {
    if grammarcraft_engine::registry().get(command).is_none() {
        return CmdError::UnknownCommand(command.to_owned()).to_string();
    }
    let hint = if command == "ai.consent" {
        "; the user gives consent in the app"
    } else {
        ""
    };
    format!("command `{command}` is not permitted over the control socket{hint}")
}

fn inspect_document(app: &GrammarCraftApp) -> Value {
    let stats = app.session.doc().stats();
    let score = app.writing_score();
    json!({
        "text": app.session.doc().text(),
        "language": app.session.language_tag(),
        "stats": {
            "bytes": stats.bytes,
            "chars": stats.chars,
            "words": stats.words,
            "sentences": stats.sentences,
            "paragraphs": stats.paragraphs,
        },
        "score": score.score,
        "issue_count": app.issues().len(),
        "path": app.session.bound_path(),
        "dirty": app.session.is_dirty(),
        "has_pending_ai_proposal": app.session.has_pending_ai_proposal(),
    })
}

fn inspect_ui(app: &GrammarCraftApp) -> Value {
    let tab = match app.active_tab {
        SidebarTab::Alerts => "alerts",
        SidebarTab::GoalsAndScore => "goals_and_score",
        SidebarTab::Tone => "tone",
        SidebarTab::StyleAndSnippets => "style_and_snippets",
        SidebarTab::AiAssist => "ai_assist",
        SidebarTab::CitationsAndSimilarity => "citations_and_similarity",
    };
    json!({
        "theme": app.theme_mode.label().to_ascii_lowercase(),
        "quick_review": app.quick_review,
        "overlay": app.overlay_mode,
        "active_tab": tab,
        "score": app.writing_score().score,
        "issue_count": app.issues().len(),
        "onnx_specialists": app.session.loaded_onnx_specialists(),
        "can_undo": app.session.can_undo(),
        "can_redo": app.session.can_redo(),
    })
}
