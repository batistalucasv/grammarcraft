//! Drives the built binary, not the library: argument parsing, exit codes,
//! `check` diagnostics and `mcp` root confinement.

use std::io::Write;
use std::process::{Command, Output, Stdio};

fn cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_grammarcraft-cli"))
        .args(args)
        .output()
        .expect("the test binary can be spawned")
}

#[test]
fn commands_lists_the_registry_as_json() {
    let output = cli(&["commands"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let parsed: serde_json::Value = serde_json::from_slice(&output.stdout).expect("stdout is JSON");
    let ids: Vec<&str> = parsed
        .as_array()
        .expect("an array")
        .iter()
        .filter_map(|entry| entry.get("id").and_then(serde_json::Value::as_str))
        .collect();
    for expected in [
        "doc.set_text",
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
        "review.dismiss",
        "dict.add",
        "dict.remove",
        "dict.import",
        "dict.export",
        "style.add_rule",
        "style.remove_rule",
        "style.list",
        "snippet.add",
        "snippet.remove",
        "snippet.expand",
        "snippet.list",
        "ai.status",
        "ai.consent",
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
    ] {
        assert!(ids.contains(&expected), "missing `{expected}` in {ids:?}");
    }
}

#[test]
fn a_command_runs_and_prints_its_result() {
    let output = cli(&[
        "run",
        "doc.set_text",
        r#"{"text":"Hello, world! Second line."}"#,
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let parsed: serde_json::Value = serde_json::from_slice(&output.stdout).expect("stdout is JSON");
    assert_eq!(
        parsed.get("words").and_then(serde_json::Value::as_u64),
        Some(4)
    );
    assert_eq!(
        parsed.get("sentences").and_then(serde_json::Value::as_u64),
        Some(2)
    );
}

#[test]
fn check_subcommand_analyzes_a_file_and_prints_json_report() {
    let base = std::env::temp_dir().join(format!("gc-cli-check-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("temp dir");
    let file = base.join("sample.txt");
    std::fs::write(&file, "Teh system was reviewed in order to ship.").expect("seed");

    let output = cli(&["check", &file.to_string_lossy()]);
    let _ = std::fs::remove_dir_all(&base);

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let parsed: serde_json::Value = serde_json::from_slice(&output.stdout).expect("stdout is JSON");
    assert!(
        parsed
            .get("issues")
            .and_then(serde_json::Value::as_array)
            .is_some_and(|a| !a.is_empty())
    );
    assert!(parsed.get("readability").is_some());
    assert!(parsed.get("score").is_some());
    assert!(parsed.get("tone").is_some());
}

#[test]
fn mcp_refuses_to_start_without_both_automation_roots() {
    let base = std::env::temp_dir().join(format!("gc-cli-mcp-missing-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("temp dir");
    let dir = base.to_string_lossy().into_owned();

    let missing_both = cli(&["mcp"]);
    assert!(!missing_both.status.success());
    assert!(String::from_utf8_lossy(&missing_both.stderr).contains("--automation-read-root"));

    let missing_write = cli(&["mcp", "--automation-read-root", &dir]);
    assert!(!missing_write.status.success());
    assert!(String::from_utf8_lossy(&missing_write.stderr).contains("--automation-write-root"));

    let missing_read = cli(&["mcp", "--automation-write-root", &dir]);
    assert!(!missing_read.status.success());
    assert!(String::from_utf8_lossy(&missing_read.stderr).contains("--automation-read-root"));

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn mcp_serves_initialize_tools_list_and_confines_file_access() {
    let base = std::env::temp_dir().join(format!("gc-cli-mcp-stdio-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let read_dir = base.join("read");
    let write_dir = base.join("write");
    let outside_dir = base.join("outside");
    std::fs::create_dir_all(&read_dir).expect("read dir");
    std::fs::create_dir_all(&write_dir).expect("write dir");
    std::fs::create_dir_all(&outside_dir).expect("outside dir");
    std::fs::write(outside_dir.join("secret.txt"), "secret").expect("outside file");

    let mut child = Command::new(env!("CARGO_BIN_EXE_grammarcraft-cli"))
        .args([
            "mcp",
            "--automation-read-root",
            &read_dir.to_string_lossy(),
            "--automation-write-root",
            &write_dir.to_string_lossy(),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("mcp starts with valid roots");

    {
        let stdin = child.stdin.as_mut().expect("stdin");
        let outside_path = outside_dir.join("secret.txt");
        let requests = format!(
            "{}\n{}\n{}\n",
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#,
            serde_json::json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {
                    "name": "engine_execute",
                    "arguments": {
                        "command": "doc.open",
                        "params": { "path": outside_path }
                    }
                }
            })
        );
        stdin.write_all(requests.as_bytes()).expect("write stdin");
    }

    let output = child.wait_with_output().expect("mcp exits cleanly on EOF");
    let _ = std::fs::remove_dir_all(&base);

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<serde_json::Value> = stdout
        .lines()
        .map(|l| serde_json::from_str(l).expect("valid json line"))
        .collect();
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[0]["id"], 1);
    assert!(lines[0]["result"]["capabilities"]["tools"].is_object());
    assert_eq!(lines[1]["id"], 2);
    assert!(lines[1]["result"]["tools"].is_array());
    assert_eq!(lines[2]["id"], 3);
    assert_eq!(lines[2]["result"]["isError"], true);
    assert!(
        lines[2]["result"]["content"][0]["text"]
            .as_str()
            .is_some_and(|t| t.contains("outside the read root"))
    );
}

#[test]
fn a_failing_command_exits_one() {
    let bad_params = cli(&["run", "doc.set_text", r#"{"text":""}"#]);
    assert_eq!(bad_params.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&bad_params.stderr).contains("bad parameters"));

    let disabled = cli(&["run", "doc.clear"]);
    assert_eq!(disabled.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&disabled.stderr).contains("not available"));
}

#[test]
fn an_unknown_command_exits_one() {
    let output = cli(&["run", "doc.teleport"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("unknown command"));
}

#[test]
fn a_wrong_command_line_exits_two() {
    assert_eq!(cli(&["frobnicate"]).status.code(), Some(2));
    assert_eq!(cli(&["run"]).status.code(), Some(2));
    assert_eq!(cli(&["check"]).status.code(), Some(2));
    assert_eq!(
        cli(&["run", "doc.set_text", "{not json"]).status.code(),
        Some(2)
    );
}

#[test]
fn stats_on_a_fresh_session_is_all_zeros() {
    let output = cli(&["stats"]);
    assert!(output.status.success());
    let parsed: serde_json::Value = serde_json::from_slice(&output.stdout).expect("stdout is JSON");
    assert_eq!(
        parsed.get("words").and_then(serde_json::Value::as_u64),
        Some(0)
    );
    assert_eq!(
        parsed.get("bytes").and_then(serde_json::Value::as_u64),
        Some(0)
    );
}

#[test]
fn quick_review_supports_text_file_stdin_goals_and_apply_all() {
    let text_out = cli(&[
        "quick-review",
        "--text",
        "Teh system is gonna ship in order to help.",
        "--lang",
        "en-US",
        "--audience",
        "specialized",
        "--formality",
        "formal",
    ]);
    assert!(
        text_out.status.success(),
        "{}",
        String::from_utf8_lossy(&text_out.stderr)
    );
    let compact = String::from_utf8_lossy(&text_out.stdout);
    assert_eq!(compact.trim().lines().count(), 1, "expected compact JSON");
    let parsed: serde_json::Value =
        serde_json::from_str(compact.trim()).expect("compact JSON parses");
    assert_eq!(parsed["language"], "en-US");
    assert!(parsed["issues"].as_array().is_some_and(|a| !a.is_empty()));
    assert!(parsed["score"]["score"].is_number());
    assert!(parsed["tone"].is_object());

    let apply_out = cli(&[
        "quick-review",
        "--text",
        "Teh cat recieve teh note.",
        "--apply-all",
    ]);
    assert!(
        apply_out.status.success(),
        "{}",
        String::from_utf8_lossy(&apply_out.stderr)
    );
    let corrected = String::from_utf8_lossy(&apply_out.stdout);
    assert!(corrected.contains("receive"), "{corrected}");
    assert!(!corrected.contains("recieve"), "{corrected}");
    assert!(!corrected.contains("Teh"), "{corrected}");

    let base = std::env::temp_dir().join(format!("gc-cli-qr-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("temp dir");
    let file = base.join("note.md");
    std::fs::write(&file, "Ficou cada vez mas claro.").expect("write md");
    let file_out = cli(&[
        "quick-review",
        "--file",
        file.to_str().expect("utf8 path"),
        "--lang",
        "pt-BR",
        "--apply-all",
    ]);
    let _ = std::fs::remove_dir_all(&base);
    assert!(
        file_out.status.success(),
        "{}",
        String::from_utf8_lossy(&file_out.stderr)
    );
    let file_corrected = String::from_utf8_lossy(&file_out.stdout);
    assert_eq!(file_corrected.trim(), "Ficou cada vez mais claro.");

    let mut child = Command::new(env!("CARGO_BIN_EXE_grammarcraft-cli"))
        .args(["quick-review", "--stdin", "--lang", "en-US"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn quick-review --stdin");
    child
        .stdin
        .as_mut()
        .expect("stdin")
        .write_all(b"Their is an issue.")
        .expect("write stdin");
    let stdin_out = child.wait_with_output().expect("wait stdin");
    assert!(
        stdin_out.status.success(),
        "{}",
        String::from_utf8_lossy(&stdin_out.stderr)
    );
    let stdin_json: serde_json::Value =
        serde_json::from_slice(&stdin_out.stdout).expect("stdin JSON");
    assert!(
        stdin_json["issues"]
            .as_array()
            .is_some_and(|a| a.iter().any(|i| i["excerpt"] == "Their"))
    );

    assert_eq!(cli(&["quick-review"]).status.code(), Some(2));
    assert_eq!(
        cli(&["quick-review", "--text", "a", "--stdin"])
            .status
            .code(),
        Some(2)
    );
    assert_eq!(
        cli(&["quick-review", "--text", "a", "--bogus"])
            .status
            .code(),
        Some(2)
    );

    let mut oversized = Command::new(env!("CARGO_BIN_EXE_grammarcraft-cli"))
        .args(["quick-review", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn oversized quick-review --stdin");
    let too_big = vec![b'a'; 1024 * 1024 + 1];
    oversized
        .stdin
        .as_mut()
        .expect("stdin")
        .write_all(&too_big)
        .expect("write oversized stdin");
    let oversized_out = oversized.wait_with_output().expect("wait oversized");
    assert_eq!(oversized_out.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&oversized_out.stderr).contains("exceeds maximum size"),
        "{}",
        String::from_utf8_lossy(&oversized_out.stderr)
    );
}

#[test]
fn hotkey_overlay_validates_binding_and_triggers_overlay_with_mock_once() {
    let bad = cli(&["hotkey-overlay", "--hotkey", "NoModifier", "--once"]);
    assert_eq!(bad.status.code(), Some(2));

    let triggered = cli(&[
        "hotkey-overlay",
        "--hotkey",
        "ctrl+shift+g",
        "--once",
        "--mock-trigger",
        "--mock-text",
        "Teh draft.",
    ]);
    assert!(
        triggered.status.success(),
        "{}",
        String::from_utf8_lossy(&triggered.stderr)
    );
    let parsed: serde_json::Value =
        serde_json::from_slice(&triggered.stdout).expect("hotkey JSON output");
    assert_eq!(parsed["triggered"], true);
    assert_eq!(parsed["hotkey"], "Ctrl+Shift+G");
    assert_eq!(parsed["action"], "overlay");
    assert_eq!(parsed["overlay"]["text"], "Teh draft.");
}

#[test]
fn check_and_quick_review_support_sarif_and_text_formats() {
    let base = std::env::temp_dir().join(format!("gc-cli-sarif-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("temp dir");
    let file = base.join("sample.txt");
    std::fs::write(&file, "First line stays clear.\nSecond line has Teh error.")
        .expect("seed file");

    let sarif_out = cli(&["check", &file.to_string_lossy(), "--format", "sarif"]);
    assert!(
        sarif_out.status.success(),
        "{}",
        String::from_utf8_lossy(&sarif_out.stderr)
    );
    let sarif: serde_json::Value =
        serde_json::from_slice(&sarif_out.stdout).expect("valid SARIF JSON");
    assert_eq!(sarif["version"], "2.1.0");
    assert!(
        sarif["$schema"]
            .as_str()
            .is_some_and(|s| s.contains("sarif"))
    );
    assert_eq!(sarif["runs"][0]["tool"]["driver"]["name"], "GrammarCraft");
    let results = sarif["runs"][0]["results"]
        .as_array()
        .expect("results array");
    assert!(!results.is_empty());
    let first_region = &results[0]["locations"][0]["physicalLocation"]["region"];
    assert_eq!(first_region["startLine"], 2);
    assert!(first_region["startColumn"].as_u64().is_some_and(|c| c >= 1));
    assert!(first_region["endLine"].as_u64().is_some_and(|l| l >= 2));
    assert!(first_region["endColumn"].as_u64().is_some_and(|c| c >= 1));
    assert!(first_region["byteOffset"].as_u64().is_some());
    assert!(first_region["byteLength"].as_u64().is_some_and(|n| n >= 1));

    let text_out = cli(&["check", &file.to_string_lossy(), "--format=text"]);
    let _ = std::fs::remove_dir_all(&base);
    assert!(
        text_out.status.success(),
        "{}",
        String::from_utf8_lossy(&text_out.stderr)
    );
    let text_str = String::from_utf8_lossy(&text_out.stdout);
    assert!(text_str.contains("GrammarCraft report"), "{text_str}");
    assert!(text_str.contains(":2:"), "{text_str}");

    let qr_sarif = cli(&[
        "quick-review",
        "--text",
        "We need less steps.",
        "--format",
        "sarif",
    ]);
    assert!(qr_sarif.status.success());
    let qr_parsed: serde_json::Value =
        serde_json::from_slice(&qr_sarif.stdout).expect("valid quick-review SARIF");
    assert_eq!(qr_parsed["version"], "2.1.0");
    assert!(
        qr_parsed["runs"][0]["results"]
            .as_array()
            .is_some_and(|r| r.iter().any(|res| res["ruleId"] == "grammar.less_vs_fewer"))
    );

    let qr_text = cli(&[
        "quick-review",
        "--text",
        "We need less steps.",
        "--format=text",
    ]);
    assert!(qr_text.status.success());
    assert!(String::from_utf8_lossy(&qr_text.stdout).contains("grammar.less_vs_fewer"));

    let bad_fmt = cli(&["quick-review", "--text", "Ok.", "--format", "xml"]);
    assert_eq!(bad_fmt.status.code(), Some(2));
}

#[test]
fn translate_subcommand_translates_text_stdin_and_rejects_invalid_target() {
    let json_out = cli(&[
        "translate",
        "--target",
        "en",
        "--text",
        "Bom dia.",
        "--format",
        "json",
    ]);
    assert!(
        json_out.status.success(),
        "{}",
        String::from_utf8_lossy(&json_out.stderr)
    );
    let parsed: serde_json::Value =
        serde_json::from_slice(&json_out.stdout).expect("translate stdout is JSON");
    assert_eq!(parsed["source_text"], "Bom dia.");
    assert_eq!(parsed["translated_text"], "Good morning.");
    assert_eq!(parsed["source_lang"], "pt");
    assert_eq!(parsed["target_lang"], "en");
    assert_eq!(parsed["provider"], "phrasebook");
    assert_eq!(parsed["partial"], false);
    assert_eq!(parsed["unchanged"], false);
    assert_eq!(parsed["coverage"], 1.0);

    let text_out = cli(&[
        "translate",
        "--target",
        "es",
        "--text",
        "Obrigado.",
        "--format",
        "text",
    ]);
    assert!(
        text_out.status.success(),
        "{}",
        String::from_utf8_lossy(&text_out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&text_out.stdout).trim(), "Gracias.");

    let mut child = Command::new(env!("CARGO_BIN_EXE_grammarcraft-cli"))
        .args(["translate", "--target", "en", "--stdin", "--format", "json"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn translate --stdin");
    child
        .stdin
        .as_mut()
        .expect("stdin")
        .write_all("Olá, bom dia.".as_bytes())
        .expect("write stdin");
    let stdin_out = child.wait_with_output().expect("wait translate --stdin");
    assert!(
        stdin_out.status.success(),
        "{}",
        String::from_utf8_lossy(&stdin_out.stderr)
    );
    let stdin_json: serde_json::Value =
        serde_json::from_slice(&stdin_out.stdout).expect("stdin translate JSON");
    assert_eq!(stdin_json["translated_text"], "Hello, good morning.");

    let bad_target = cli(&["translate", "--target", "fr", "--text", "Bonjour"]);
    assert_eq!(bad_target.status.code(), Some(2));
}

#[test]
fn api_serves_stateful_v1_ndjson_requests_and_rejects_disallowed_calls() {
    let bad_flag = cli(&["api", "--unknown"]);
    assert_eq!(bad_flag.status.code(), Some(2));

    let mut child = Command::new(env!("CARGO_BIN_EXE_grammarcraft-cli"))
        .args(["api", "--stdio"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn grammarcraft-cli api");

    {
        let stdin = child.stdin.as_mut().expect("stdin");
        writeln!(
            stdin,
            r#"{{"api_version":"1","id":1,"method":"v1.health"}}"#
        )
        .expect("write");
        writeln!(
            stdin,
            r#"{{"api_version":"1","id":2,"method":"v1.doc.set_text","params":{{"text":"Teh cat recieve teh package."}}}}"#
        )
        .expect("write");
        writeln!(
            stdin,
            r#"{{"api_version":"1","id":3,"method":"v1.review.check","params":{{"lang":"en-US"}}}}"#
        )
        .expect("write");
        writeln!(
            stdin,
            r#"{{"api_version":"1","id":4,"method":"v1.review.apply_all","params":{{"lang":"en-US"}}}}"#
        )
        .expect("write");
        writeln!(
            stdin,
            r#"{{"api_version":"1","id":5,"method":"v1.history.undo"}}"#
        )
        .expect("write");
        writeln!(
            stdin,
            r#"{{"api_version":"1","id":6,"method":"v1.doc.get"}}"#
        )
        .expect("write");
        writeln!(
            stdin,
            r#"{{"api_version":"1","id":7,"method":"v1.doc.open","params":{{"path":"/etc/passwd"}}}}"#
        )
        .expect("write");
        writeln!(
            stdin,
            r#"{{"api_version":"99","id":8,"method":"v1.health"}}"#
        )
        .expect("write");
        writeln!(stdin, "{{not-json").expect("write");
    }

    let output = child.wait_with_output().expect("wait api");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<serde_json::Value> = stdout
        .lines()
        .map(|l| serde_json::from_str(l).expect("valid NDJSON reply"))
        .collect();
    assert_eq!(lines.len(), 9, "expected 9 NDJSON replies: {lines:?}");
    assert_eq!(lines[0]["ok"], true);
    assert_eq!(lines[0]["result"]["status"], "ok");
    assert_eq!(lines[1]["ok"], true);
    assert_eq!(lines[2]["ok"], true);
    assert!(
        !lines[2]["result"]["issues"]
            .as_array()
            .expect("issues")
            .is_empty()
    );
    assert_eq!(lines[3]["ok"], true);
    assert!(lines[3]["result"]["applied_count"].as_u64().unwrap_or(0) >= 2);
    assert_eq!(lines[4]["ok"], true);
    assert_eq!(lines[5]["result"]["text"], "Teh cat recieve teh package.");
    assert_eq!(lines[6]["ok"], false);
    assert_eq!(lines[7]["ok"], false);
    assert_eq!(lines[8]["ok"], false);
}

#[test]
fn api_listen_rejects_non_loopback_requires_token_and_serves_multiple_clients() {
    use std::io::{BufRead, BufReader};
    use std::net::TcpStream;

    let non_loopback = cli(&["api", "--listen", "0.0.0.0:9999", "--token", "secret"]);
    assert_eq!(non_loopback.status.code(), Some(2));

    let missing_token = cli(&["api", "--listen", "127.0.0.1:0"]);
    assert_eq!(missing_token.status.code(), Some(2));

    let mut child = Command::new(env!("CARGO_BIN_EXE_grammarcraft-cli"))
        .args([
            "api",
            "--listen",
            "127.0.0.1:0",
            "--token",
            "test-secret-0123456789",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn api --listen");

    let mut stdout_reader = BufReader::new(child.stdout.take().expect("stdout"));
    let mut ready_line = String::new();
    stdout_reader
        .read_line(&mut ready_line)
        .expect("read listening line");
    let ready: serde_json::Value = serde_json::from_str(ready_line.trim()).expect("listening JSON");
    assert_eq!(ready["status"], "listening");
    let addr = ready["addr"].as_str().expect("bound addr");

    // Client 1: rejected without token, then sets text with valid token.
    let mut client1 = TcpStream::connect(addr).expect("connect client1");
    writeln!(
        client1,
        r#"{{"api_version":"1","id":1,"method":"v1.health"}}"#
    )
    .expect("write");
    client1.flush().expect("flush");
    let mut r1 = BufReader::new(client1.try_clone().expect("clone"));
    let mut line1 = String::new();
    r1.read_line(&mut line1).expect("read unauth");
    let unauth: serde_json::Value = serde_json::from_str(line1.trim()).expect("json");
    assert_eq!(unauth["ok"], false);

    writeln!(
        client1,
        r#"{{"api_version":"1","token":"test-secret-0123456789","id":2,"method":"v1.doc.set_text","params":{{"text":"Teh cat recieve teh package."}}}}"#
    )
    .expect("write set_text");
    client1.flush().expect("flush");
    line1.clear();
    r1.read_line(&mut line1).expect("read set_text");
    let set_rep: serde_json::Value = serde_json::from_str(line1.trim()).expect("json");
    assert_eq!(set_rep["ok"], true);

    // Client 2: shares the persistent Session and reads issues from Client 1's text.
    let mut client2 = TcpStream::connect(addr).expect("connect client2");
    writeln!(
        client2,
        r#"{{"api_version":"1","token":"test-secret-0123456789","id":3,"method":"v1.review.check","params":{{"language":"en-US"}}}}"#
    )
    .expect("write check");
    client2.flush().expect("flush");
    let mut r2 = BufReader::new(client2);
    let mut line2 = String::new();
    r2.read_line(&mut line2).expect("read check");
    let check_rep: serde_json::Value = serde_json::from_str(line2.trim()).expect("json");
    assert_eq!(check_rep["ok"], true);
    assert!(
        !check_rep["result"]["issues"]
            .as_array()
            .expect("issues")
            .is_empty()
    );

    // Client 3: HTTP POST /v1/check with Bearer auth, delta offset, char_offset & latency_ms.
    let body = r#"{"text":"Como nós estamos aqui fazendo oque?","lang":"pt-BR","fast_only":true,"offset":10,"char_offset":8,"categories":["spelling"]}"#;
    let mut http_client = TcpStream::connect(addr).expect("connect http");
    let req = format!(
        "POST /v1/check HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer test-secret-0123456789\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    http_client.write_all(req.as_bytes()).expect("write http");
    http_client.flush().expect("flush");
    let mut http_resp = String::new();
    std::io::Read::read_to_string(&mut http_client, &mut http_resp).expect("read http");
    assert!(http_resp.starts_with("HTTP/1.1 200 OK"), "{http_resp}");
    let (_, json_part) = http_resp.split_once("\r\n\r\n").expect("http body");
    let parsed: serde_json::Value = serde_json::from_str(json_part).expect("valid JSON");
    assert_eq!(parsed["ok"], true);
    assert!(parsed["result"]["latency_ms"].as_f64().is_some());
    let issues = parsed["result"]["issues"].as_array().expect("issues");
    assert!(
        !issues.is_empty(),
        "expected shifted spelling issue: {parsed}"
    );
    assert!(issues[0]["start"].as_u64().unwrap_or(0) >= 10);
    assert!(issues[0]["char_start"].as_u64().unwrap_or(0) >= 8);
    assert_eq!(issues[0]["source"], "spelling");

    // Client 4: HTTP POST /v1/clarity-tone (Phase 5 optional off-hot-path module).
    let ct_body = r#"{"text":"Maybe the report was written by the team in order to make a decision. Please ship immediately, thanks!","lang":"en-US"}"#;
    let mut ct_client = TcpStream::connect(addr).expect("connect clarity-tone http");
    let ct_req = format!(
        "POST /v1/clarity-tone HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer test-secret-0123456789\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{ct_body}",
        ct_body.len()
    );
    ct_client
        .write_all(ct_req.as_bytes())
        .expect("write clarity-tone");
    ct_client.flush().expect("flush clarity-tone");
    let mut ct_resp = String::new();
    std::io::Read::read_to_string(&mut ct_client, &mut ct_resp).expect("read clarity-tone");
    assert!(ct_resp.starts_with("HTTP/1.1 200 OK"), "{ct_resp}");
    let (_, ct_json_part) = ct_resp.split_once("\r\n\r\n").expect("ct http body");
    let ct_parsed: serde_json::Value = serde_json::from_str(ct_json_part).expect("valid ct JSON");
    assert_eq!(ct_parsed["ok"], true);
    assert_eq!(ct_parsed["result"]["module"], "clarity_tone");
    assert_eq!(ct_parsed["result"]["off_hot_path"], true);
    assert!(ct_parsed["result"]["latency_ms"].as_f64().is_some());
    assert!(
        !ct_parsed["result"]["issues"]
            .as_array()
            .expect("ct issues")
            .is_empty()
    );
    assert!(
        !ct_parsed["result"]["tone"]["dominant"]
            .as_array()
            .expect("ct tones")
            .is_empty()
    );

    // Wrong token on HTTP returns 401 Unauthorized.
    let mut unauth_http = TcpStream::connect(addr).expect("connect unauth http");
    let bad_req = format!(
        "POST /v1/check HTTP/1.1\r\nHost: {addr}\r\nX-GrammarCraft-Token: wrong\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    unauth_http.write_all(bad_req.as_bytes()).expect("write");
    unauth_http.flush().expect("flush");
    let mut unauth_resp = String::new();
    std::io::Read::read_to_string(&mut unauth_http, &mut unauth_resp).expect("read");
    assert!(
        unauth_resp.starts_with("HTTP/1.1 401 Unauthorized"),
        "{unauth_resp}"
    );

    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn dataset_subcommands_generate_tag_eval_and_enforce_corpus_license() {
    let tag_out = cli(&[
        "dataset",
        "tag",
        "--src",
        "brasil nao tem errro",
        "--tgt",
        "O Brasil não tem erro.",
    ]);
    assert!(
        tag_out.status.success(),
        "{}",
        String::from_utf8_lossy(&tag_out.stderr)
    );
    let tag_json: serde_json::Value =
        serde_json::from_slice(&tag_out.stdout).expect("valid dataset tag JSON");
    assert_eq!(tag_json["exact_match"], true);

    let gen_out = cli(&[
        "dataset",
        "generate",
        "--lang",
        "pt-BR",
        "--variants",
        "2",
        "--format",
        "jsonl",
    ]);
    assert!(
        gen_out.status.success(),
        "{}",
        String::from_utf8_lossy(&gen_out.stderr)
    );
    let jsonl = String::from_utf8_lossy(&gen_out.stdout);
    let first_line = jsonl.lines().next().expect("at least one JSONL sample");
    let sample: serde_json::Value = serde_json::from_str(first_line).expect("valid JSONL row");
    assert_eq!(sample["exact_round_trip"], true);
    assert_eq!(sample["lang"], "pt-BR");

    let eval_out = cli(&["dataset", "eval-frozen", "--lang", "all"]);
    assert!(
        eval_out.status.success(),
        "{}",
        String::from_utf8_lossy(&eval_out.stderr)
    );
    let eval_json: serde_json::Value =
        serde_json::from_slice(&eval_out.stdout).expect("valid eval JSON");
    assert!(eval_json["evaluated_samples"].as_u64().unwrap_or(0) > 0);
    assert!(eval_json["overall"]["f05"].as_f64().is_some());

    // Corpus ingestion must reject NC / GPL licenses.
    let dir = std::env::temp_dir().join(format!("grammarcraft-dataset-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let corpus_file = dir.join("corpus.txt");
    std::fs::write(&corpus_file, "Texto limpo para validação.\n").expect("write corpus");
    let rejected = cli(&[
        "dataset",
        "generate",
        "--corpus",
        &corpus_file.to_string_lossy(),
        "--corpus-lang",
        "pt-BR",
        "--license",
        "CC-BY-NC-4.0",
    ]);
    assert_eq!(rejected.status.code(), Some(2));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn model_subcommands_train_save_artifact_and_run_inference() {
    let dir = std::env::temp_dir().join(format!("grammarcraft-model-cli-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let model_file = dir.join("gector-calibrated.json");

    let train_out = cli(&[
        "model",
        "train",
        "--lang",
        "all",
        "--variants",
        "2",
        "--out",
        &model_file.to_string_lossy(),
        "--format",
        "json",
    ]);
    assert!(
        train_out.status.success(),
        "{}",
        String::from_utf8_lossy(&train_out.stderr)
    );
    let train_json: serde_json::Value =
        serde_json::from_slice(&train_out.stdout).expect("valid model train JSON");
    assert_eq!(train_json["calibration"]["tuned_on"], "dev");
    assert!(model_file.is_file());

    let infer_out = cli(&[
        "model",
        "infer",
        "--model",
        &model_file.to_string_lossy(),
        "--lang",
        "pt-BR",
        "--text",
        "Voce nao pode revisar o relatorio?",
    ]);
    assert!(
        infer_out.status.success(),
        "{}",
        String::from_utf8_lossy(&infer_out.stderr)
    );
    let infer_json: serde_json::Value =
        serde_json::from_slice(&infer_out.stdout).expect("valid model infer JSON");
    assert!(infer_json["iterations_run"].as_u64().unwrap_or(0) >= 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn model_phase4_quantize_infer_and_benchmark_cli_succeed() {
    let dir = std::env::temp_dir().join(format!("grammarcraft-model-p4-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let q_file = dir.join("gector-int8.json");

    let q_out = cli(&[
        "model",
        "quantize",
        "--lang",
        "all",
        "--variants",
        "2",
        "--max-features",
        "400",
        "--out",
        &q_file.to_string_lossy(),
        "--format",
        "json",
    ]);
    assert!(
        q_out.status.success(),
        "{}",
        String::from_utf8_lossy(&q_out.stderr)
    );
    let q_json: serde_json::Value =
        serde_json::from_slice(&q_out.stdout).expect("valid quantize JSON");
    assert_eq!(q_json["quantization"], "int8_sparse_per_feature");
    assert!(
        q_json["footprint"]["int8_artifact_bytes"]
            .as_u64()
            .unwrap_or(u64::MAX)
            < q_json["footprint"]["fp32_artifact_bytes"]
                .as_u64()
                .unwrap_or(0)
    );
    assert!(q_file.is_file());

    let infer_out = cli(&[
        "model",
        "infer",
        "--model",
        &q_file.to_string_lossy(),
        "--lang",
        "pt-BR",
        "--text",
        "Voce nao pode revisar o relatorio?",
    ]);
    assert!(
        infer_out.status.success(),
        "{}",
        String::from_utf8_lossy(&infer_out.stderr)
    );
    let infer_json: serde_json::Value =
        serde_json::from_slice(&infer_out.stdout).expect("valid infer JSON");
    assert_eq!(infer_json["precision_mode"], "int8_sparse_per_feature");

    let bench_out = cli(&[
        "model",
        "benchmark",
        "--lang",
        "all",
        "--iterations",
        "10",
        "--budget-ms",
        "300",
        "--format",
        "json",
    ]);
    assert!(
        bench_out.status.success(),
        "{}",
        String::from_utf8_lossy(&bench_out.stderr)
    );
    let bench_json: serde_json::Value =
        serde_json::from_slice(&bench_out.stdout).expect("valid benchmark JSON");
    assert_eq!(bench_json["all_within_budget"], true);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn clarity_tone_cli_subcommand_runs_off_hot_path_with_toggles() {
    let out = cli(&[
        "clarity-tone",
        "--lang",
        "en-US",
        "--text",
        "Maybe the report was written by the team in order to make a decision. Please ship immediately, thanks!",
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let parsed: serde_json::Value =
        serde_json::from_slice(&out.stdout).expect("valid clarity-tone JSON");
    assert_eq!(parsed["module"], "clarity_tone");
    assert_eq!(parsed["off_hot_path"], true);
    assert!(!parsed["issues"].as_array().expect("issues").is_empty());
    assert!(
        !parsed["tone"]["dominant"]
            .as_array()
            .expect("dominant")
            .is_empty()
    );

    let text_out = cli(&[
        "clarity-tone",
        "--lang",
        "pt-BR",
        "--no-clarity",
        "--format",
        "text",
        "--text",
        "Talvez possamos revisar o relatório urgentemente, obrigado!",
    ]);
    assert!(
        text_out.status.success(),
        "{}",
        String::from_utf8_lossy(&text_out.stderr)
    );
    let stdout = String::from_utf8_lossy(&text_out.stdout);
    assert!(stdout.contains("clarity_issues=0"), "{stdout}");
}

#[test]
fn translate_reports_partial_phrasebook_results() {
    let json_out = cli(&[
        "translate",
        "--target",
        "en",
        "--text",
        "Por favor revisar o zorblax quantico hoje.",
        "--format",
        "json",
    ]);
    assert!(json_out.status.success());
    let parsed: serde_json::Value =
        serde_json::from_slice(&json_out.stdout).expect("translate stdout is JSON");
    assert_eq!(parsed["provider"], "phrasebook");
    assert_eq!(parsed["partial"], true);
    assert!(parsed["coverage"].as_f64().is_some_and(|c| c < 1.0));

    let text_out = cli(&[
        "translate",
        "--target",
        "en",
        "--text",
        "Por favor revisar o zorblax quantico hoje.",
        "--format",
        "text",
    ]);
    assert!(text_out.status.success());
    assert!(String::from_utf8_lossy(&text_out.stderr).contains("partial phrasebook"));
}
