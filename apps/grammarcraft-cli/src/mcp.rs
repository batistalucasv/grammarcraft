use std::io::{self, BufRead, Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use grammarcraft_engine::file_access::{self, AutomationRoots};
use grammarcraft_engine::{CmdError, Session, registry};
use serde_json::{Value, json};

const MAX_LINE_BYTES: u64 = 2 * 1024 * 1024;
const PROTOCOL_VERSION: &str = "2024-11-05";

// Default deny: the automation roots confine file paths only, so commands that reach the OS
// selection, AI consent or model downloads stay off this list.
const ALLOWED_COMMANDS: &[&str] = &[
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

pub(crate) fn run(args: &[String]) -> Result<ExitCode, String> {
    let (read_root, write_root) = parse_roots(args)?;
    let roots = match AutomationRoots::new(Some(&read_root), Some(&write_root)) {
        Ok(Some(roots)) => roots,
        Ok(None) => return Err("both automation roots are required".to_owned()),
        Err(message) => {
            eprintln!("error: {message}");
            return Ok(ExitCode::FAILURE);
        }
    };
    if !file_access::confine_process(roots) {
        eprintln!("error: file-access confinement could not be installed; refusing to start");
        return Ok(ExitCode::FAILURE);
    }
    serve_stdio()
}

fn parse_roots(args: &[String]) -> Result<(PathBuf, PathBuf), String> {
    let mut read_root: Option<PathBuf> = None;
    let mut write_root: Option<PathBuf> = None;
    let mut idx = 0usize;
    while let Some(arg) = args.get(idx) {
        if let Some(val) = arg.strip_prefix("--automation-read-root=") {
            read_root = Some(non_empty_path("--automation-read-root", val)?);
        } else if arg == "--automation-read-root" {
            idx += 1;
            let val = args
                .get(idx)
                .ok_or_else(|| "`--automation-read-root` requires a directory".to_owned())?;
            read_root = Some(non_empty_path("--automation-read-root", val)?);
        } else if let Some(val) = arg.strip_prefix("--automation-write-root=") {
            write_root = Some(non_empty_path("--automation-write-root", val)?);
        } else if arg == "--automation-write-root" {
            idx += 1;
            let val = args
                .get(idx)
                .ok_or_else(|| "`--automation-write-root` requires a directory".to_owned())?;
            write_root = Some(non_empty_path("--automation-write-root", val)?);
        } else {
            return Err(format!("unknown mcp option `{arg}`"));
        }
        idx += 1;
    }

    let read =
        read_root.ok_or_else(|| "`mcp` requires `--automation-read-root <dir>`".to_owned())?;
    let write =
        write_root.ok_or_else(|| "`mcp` requires `--automation-write-root <dir>`".to_owned())?;
    Ok((read, write))
}

fn non_empty_path(flag: &str, value: &str) -> Result<PathBuf, String> {
    if value.trim().is_empty() {
        return Err(format!("`{flag}` must not be empty"));
    }
    Ok(PathBuf::from(value))
}

fn serve_stdio() -> Result<ExitCode, String> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = io::BufReader::new(stdin.lock());
    let mut writer = io::BufWriter::new(stdout.lock());
    let mut session = Session::new();

    while let Some(line) = read_bounded_line(&mut reader)? {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let response = match serde_json::from_str::<Value>(trimmed) {
            Ok(msg) => handle_message(&mut session, &msg),
            Err(err) => Some(json_rpc_error(
                Value::Null,
                -32700,
                &format!("parse error: {err}"),
            )),
        };
        if let Some(reply) = response {
            let encoded = serde_json::to_string(&reply)
                .map_err(|e| format!("failed to serialize response: {e}"))?;
            writeln!(writer, "{encoded}").map_err(|e| format!("stdout write error: {e}"))?;
            writer
                .flush()
                .map_err(|e| format!("stdout flush error: {e}"))?;
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn read_bounded_line<R: BufRead>(reader: &mut R) -> Result<Option<String>, String> {
    let mut buf = Vec::new();
    let read = reader
        .take(MAX_LINE_BYTES + 1)
        .read_until(b'\n', &mut buf)
        .map_err(|e| format!("stdin read error: {e}"))?;
    if read == 0 {
        return Ok(None);
    }
    if (read as u64) > MAX_LINE_BYTES {
        return Err(format!("stdin message exceeded {MAX_LINE_BYTES} bytes"));
    }
    let line = String::from_utf8(buf).map_err(|e| format!("stdin is not valid UTF-8: {e}"))?;
    Ok(Some(line))
}

fn handle_message(session: &mut Session, msg: &Value) -> Option<Value> {
    let id = msg.get("id").cloned();
    let Some(method) = msg.get("method").and_then(Value::as_str) else {
        return id.map(|req_id| json_rpc_error(req_id, -32600, "invalid request: missing method"));
    };

    if method == "notifications/initialized" && id.is_none() {
        return None;
    }

    let req_id = id?;
    let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));
    match method {
        "initialize" => Some(json_rpc_ok(
            req_id,
            json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": { "tools": {} },
                "serverInfo": {
                    "name": "grammarcraft-cli",
                    "version": env!("CARGO_PKG_VERSION"),
                }
            }),
        )),
        "ping" => Some(json_rpc_ok(req_id, json!({}))),
        "tools/list" => Some(json_rpc_ok(req_id, tools_list())),
        "tools/call" => Some(json_rpc_ok(req_id, handle_tool_call(session, &params))),
        other => Some(json_rpc_error(
            req_id,
            -32601,
            &format!("method not found: {other}"),
        )),
    }
}

fn tools_list() -> Value {
    json!({
        "tools": [
            {
                "name": "engine_commands",
                "description": "List the GrammarCraft engine commands available over MCP and their parameter schemas.",
                "inputSchema": {
                    "type": "object",
                    "properties": {}
                }
            },
            {
                "name": "engine_execute",
                "description": "Execute a GrammarCraft engine command by id under configured automation roots.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "command": { "type": "string" },
                        "params": { "type": "object" }
                    },
                    "required": ["command"]
                }
            }
        ]
    })
}

fn handle_tool_call(session: &mut Session, params: &Value) -> Value {
    let Some(name) = params.get("name").and_then(Value::as_str) else {
        return tool_error("missing tool `name`");
    };
    let args = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    match name {
        "engine_commands" => match serde_json::to_string_pretty(&allowed_commands()) {
            Ok(text) => tool_ok(text),
            Err(err) => tool_error(&format!("failed to format commands: {err}")),
        },
        "engine_execute" => {
            let Some(command) = args.get("command").and_then(Value::as_str) else {
                return tool_error("`command` (string) is required");
            };
            if !ALLOWED_COMMANDS.contains(&command) {
                return refusal(command);
            }
            let cmd_params = args
                .get("params")
                .cloned()
                .filter(|v| !v.is_null())
                .unwrap_or_else(|| json!({}));
            match session.run(command, &cmd_params) {
                Ok(result) => match serde_json::to_string_pretty(&result) {
                    Ok(text) => tool_ok(text),
                    Err(err) => tool_error(&format!("failed to format result: {err}")),
                },
                Err(err) => tool_error(&err.to_string()),
            }
        }
        other => tool_error(&format!("unknown tool `{other}`")),
    }
}

fn allowed_commands() -> Value {
    let mut commands = registry().describe();
    if let Some(list) = commands.as_array_mut() {
        list.retain(|entry| {
            entry
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| ALLOWED_COMMANDS.contains(&id))
        });
    }
    commands
}

fn refusal(command: &str) -> Value {
    if registry().get(command).is_none() {
        return tool_error(&CmdError::UnknownCommand(command.to_owned()).to_string());
    }
    tool_error(&format!("command `{command}` is not permitted over MCP"))
}

fn tool_ok(text: String) -> Value {
    json!({
        "content": [{ "type": "text", "text": text }],
        "isError": false
    })
}

fn tool_error(message: &str) -> Value {
    json!({
        "content": [{ "type": "text", "text": message }],
        "isError": true
    })
}

fn json_rpc_ok(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result
    })
}

fn json_rpc_error(id: Value, code: i32, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message
        }
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use grammarcraft_engine::{MockOsTextBridge, Session, registry};
    use serde_json::{Value, json};

    use super::{ALLOWED_COMMANDS, handle_tool_call};

    const EXCLUDED_COMMANDS: &[&str] = &[
        "overlay.status",
        "overlay.capture",
        "overlay.apply",
        "ai.consent",
        "ai.installModel",
    ];

    // The mock bridge keeps a regression in the allow-list away from the real clipboard.
    fn session() -> Session {
        let mut session = Session::new();
        session.set_os_bridge(Arc::new(MockOsTextBridge::new(None)));
        session
    }

    fn execute(session: &mut Session, command: &str, params: Value) -> Value {
        handle_tool_call(
            session,
            &json!({
                "name": "engine_execute",
                "arguments": { "command": command, "params": params }
            }),
        )
    }

    fn text(reply: &Value) -> &str {
        reply["content"][0]["text"].as_str().unwrap_or_default()
    }

    #[test]
    fn ai_consent_is_refused_and_changes_nothing() {
        let mut session = session();
        let before = execute(&mut session, "ai.status", json!({}));
        let reply = execute(
            &mut session,
            "ai.consent",
            json!({
                "granted": true,
                "locality": "cloud",
                "endpoint": "https://example.invalid/v1"
            }),
        );
        assert_eq!(reply["isError"], true, "{}", text(&reply));
        assert_eq!(execute(&mut session, "ai.status", json!({})), before);
    }

    #[test]
    fn excluded_commands_are_refused() {
        let mut session = session();
        for command in EXCLUDED_COMMANDS {
            // An unknown model id keeps a regression from starting a download.
            let reply = execute(
                &mut session,
                command,
                json!({ "model_id": "no-such-model" }),
            );
            assert_eq!(reply["isError"], true, "{command}");
            assert!(text(&reply).contains("not permitted over MCP"), "{command}");
        }
        let unknown = execute(&mut session, "no.such", json!({}));
        assert_eq!(unknown["isError"], true);
        assert!(text(&unknown).contains("no.such"));
        assert!(!text(&unknown).contains("not permitted"));
    }

    #[test]
    fn only_executable_commands_are_listed() {
        let mut session = session();
        let reply = handle_tool_call(&mut session, &json!({ "name": "engine_commands" }));
        let listed: Value = serde_json::from_str(text(&reply)).unwrap_or_default();
        let ids: Vec<&str> = listed
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|entry| entry["id"].as_str())
            .collect();
        assert!(ids.contains(&"doc.set_text"));
        for command in EXCLUDED_COMMANDS {
            assert!(!ids.contains(command), "{command}");
        }
        let ran = execute(&mut session, "doc.set_text", json!({ "text": "Hello." }));
        assert_eq!(ran["isError"], false, "{}", text(&ran));
    }

    #[test]
    fn every_command_is_either_allowed_or_excluded() {
        for command in ALLOWED_COMMANDS {
            assert!(
                registry().get(command).is_some(),
                "{command} is not registered"
            );
        }
        for spec in registry().all() {
            assert!(
                ALLOWED_COMMANDS.contains(&spec.id) != EXCLUDED_COMMANDS.contains(&spec.id),
                "decide whether `{}` may run over MCP",
                spec.id
            );
        }
    }
}
