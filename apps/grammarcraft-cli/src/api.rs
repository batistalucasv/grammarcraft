use std::io::{self, BufRead, BufReader, BufWriter, Read, Write};
use std::process::ExitCode;

use grammarcraft_engine::{Session, registry};
use serde_json::{Value, json};

/// Maximum UTF-8 NDJSON request line size (2 MiB).
pub const MAX_API_LINE_BYTES: usize = 2 * 1024 * 1024;
const API_VERSION: &str = "1";

const ALLOWED_METHODS: &[&str] = &[
    "doc.clear",
    "doc.get",
    "doc.set_text",
    "history.redo",
    "history.undo",
    "goals.set",
    "stats.measure",
    "review.apply",
    "review.apply_all",
    "review.check",
    "review.dismiss",
    "dict.add",
    "dict.remove",
    "style.add_rule",
    "style.export",
    "style.import",
    "style.list",
    "style.preset",
    "style.remove_rule",
    "snippet.add",
    "snippet.expand",
    "snippet.list",
    "snippet.remove",
    "translate.configure",
    "translate.live",
    "translate.status",
];

pub(crate) fn run(args: &[String]) -> Result<ExitCode, String> {
    if args.len() > 1 || (args.len() == 1 && args[0] != "--stdio") {
        let bad = args.first().map(String::as_str).unwrap_or("");
        return Err(format!("unknown api option `{bad}` (expected `--stdio`)"));
    }
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = BufReader::new(stdin.lock());
    let mut writer = BufWriter::new(stdout.lock());
    serve_ndjson(&mut reader, &mut writer)?;
    Ok(ExitCode::SUCCESS)
}

pub fn serve_ndjson<R: BufRead, W: Write>(reader: &mut R, writer: &mut W) -> Result<(), String> {
    let mut session = Session::new();
    while let Some(line) = read_bounded_line(reader)? {
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => dispatch_request(&mut session, &msg),
            Err(err) => err_reply(Value::Null, format!("invalid JSON request: {err}")),
        };
        let encoded = serde_json::to_string(&reply)
            .map_err(|e| format!("failed to serialize API response: {e}"))?;
        writeln!(writer, "{encoded}").map_err(|e| format!("api stdout write error: {e}"))?;
        writer
            .flush()
            .map_err(|e| format!("api stdout flush error: {e}"))?;
    }
    Ok(())
}

fn read_bounded_line<R: BufRead>(reader: &mut R) -> Result<Option<String>, String> {
    let mut buf = Vec::new();
    let limit = u64::try_from(MAX_API_LINE_BYTES + 1).unwrap_or(u64::MAX);
    let read = reader
        .take(limit)
        .read_until(b'\n', &mut buf)
        .map_err(|e| format!("api stdin read error: {e}"))?;
    if read == 0 {
        return Ok(None);
    }
    if buf.len() > MAX_API_LINE_BYTES {
        return Err(format!(
            "api request line exceeds limit of {MAX_API_LINE_BYTES} bytes"
        ));
    }
    let text =
        String::from_utf8(buf).map_err(|_| "api request line is not valid UTF-8".to_owned())?;
    Ok(Some(text))
}

fn dispatch_request(session: &mut Session, msg: &Value) -> Value {
    let id = msg.get("id").cloned().unwrap_or(Value::Null);
    if let Some(version) = msg.get("api_version").and_then(Value::as_str)
        && version != API_VERSION
    {
        return err_reply(
            id,
            format!("unsupported api_version `{version}` (expected `{API_VERSION}`)"),
        );
    }
    let Some(raw_method) = msg.get("method").and_then(Value::as_str) else {
        return err_reply(id, "missing string `method` field".to_owned());
    };
    let method = raw_method.strip_prefix("v1.").unwrap_or(raw_method);
    if method == "health" {
        return ok_reply(
            id,
            json!({
                "status": "ok",
                "version": env!("CARGO_PKG_VERSION"),
                "commands": registry().all().len(),
            }),
        );
    }
    if !ALLOWED_METHODS.contains(&method) {
        return err_reply(id, format!("method `{raw_method}` is not allowed in api"));
    }
    let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));
    match session.run(method, &params) {
        Ok(result) => ok_reply(id, result),
        Err(err) => err_reply(id, err.to_string()),
    }
}

fn ok_reply(id: Value, result: Value) -> Value {
    json!({
        "api_version": API_VERSION,
        "id": id,
        "ok": true,
        "result": result,
    })
}

fn err_reply(id: Value, error: String) -> Value {
    json!({
        "api_version": API_VERSION,
        "id": id,
        "ok": false,
        "error": error,
    })
}
