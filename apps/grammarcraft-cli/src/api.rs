use std::fs::File;
use std::io::{self, BufRead, BufReader, BufWriter, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use grammarcraft_engine::{Session, registry};
use serde_json::{Value, json};

/// Maximum UTF-8 NDJSON request line size (2 MiB).
pub const MAX_API_LINE_BYTES: usize = 2 * 1024 * 1024;
const MAX_TOKEN_FILE_BYTES: u64 = 4_096;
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

enum ApiMode {
    Stdio,
    Listen { addr: SocketAddr, token: String },
}

pub(crate) fn run(args: &[String]) -> Result<ExitCode, String> {
    match parse_args(args)? {
        ApiMode::Stdio => {
            let stdin = io::stdin();
            let stdout = io::stdout();
            let mut reader = BufReader::new(stdin.lock());
            let mut writer = BufWriter::new(stdout.lock());
            serve_ndjson(&mut reader, &mut writer, None)?;
            Ok(ExitCode::SUCCESS)
        }
        ApiMode::Listen { addr, token } => {
            serve_tcp_listener(addr, token)?;
            Ok(ExitCode::SUCCESS)
        }
    }
}

fn parse_args(args: &[String]) -> Result<ApiMode, String> {
    let mut listen: Option<SocketAddr> = None;
    let mut token: Option<String> = None;
    let mut token_file: Option<String> = None;
    let mut saw_stdio = false;
    let mut i = 0usize;
    while let Some(arg) = args.get(i).map(String::as_str) {
        match arg {
            "--stdio" => {
                saw_stdio = true;
                i += 1;
            }
            "--listen" => {
                let raw = args
                    .get(i + 1)
                    .ok_or_else(|| "missing address after `--listen`".to_owned())?;
                let parsed: SocketAddr = raw
                    .parse()
                    .map_err(|e| format!("invalid `--listen` socket address `{raw}`: {e}"))?;
                if !parsed.ip().is_loopback() {
                    return Err(format!(
                        "`--listen` only allows loopback addresses (got `{}`)",
                        parsed.ip()
                    ));
                }
                listen = Some(parsed);
                i += 2;
            }
            "--token" => {
                let raw = args
                    .get(i + 1)
                    .ok_or_else(|| "missing value after `--token`".to_owned())?;
                token = Some(raw.trim().to_owned());
                i += 2;
            }
            "--token-file" => {
                let raw = args
                    .get(i + 1)
                    .ok_or_else(|| "missing path after `--token-file`".to_owned())?;
                token_file = Some(raw.clone());
                i += 2;
            }
            other => {
                return Err(format!(
                    "unknown api option `{other}` (expected `--stdio` or `--listen <127.0.0.1:PORT> --token <TOKEN>`)"
                ));
            }
        }
    }
    if saw_stdio && listen.is_some() {
        return Err("cannot combine `--stdio` and `--listen`".to_owned());
    }
    let Some(addr) = listen else {
        if token.is_some() || token_file.is_some() {
            return Err("`--token` / `--token-file` require `--listen`".to_owned());
        }
        return Ok(ApiMode::Stdio);
    };
    let resolved_token = match (token, token_file) {
        (Some(_), Some(_)) => {
            return Err("cannot specify both `--token` and `--token-file`".to_owned());
        }
        (Some(t), None) => t,
        (None, Some(path)) => read_token_file(Path::new(&path))?,
        (None, None) => {
            return Err(
                "`--listen` requires `--token <TOKEN>` or `--token-file <PATH>`".to_owned(),
            );
        }
    };
    if resolved_token.is_empty() {
        return Err("api token cannot be empty".to_owned());
    }
    Ok(ApiMode::Listen {
        addr,
        token: resolved_token,
    })
}

fn read_token_file(path: &Path) -> Result<String, String> {
    let file = File::open(path)
        .map_err(|e| format!("failed to open `--token-file` `{}`: {e}", path.display()))?;
    let mut raw = String::new();
    file.take(MAX_TOKEN_FILE_BYTES)
        .read_to_string(&mut raw)
        .map_err(|e| format!("failed to read `--token-file` `{}`: {e}", path.display()))?;
    let trimmed = raw.trim().to_owned();
    if trimmed.is_empty() {
        return Err(format!("`--token-file` `{}` is empty", path.display()));
    }
    Ok(trimmed)
}

fn serve_tcp_listener(addr: SocketAddr, token: String) -> Result<(), String> {
    let listener = TcpListener::bind(addr)
        .map_err(|e| format!("failed to bind api loopback socket `{addr}`: {e}"))?;
    let bound = listener
        .local_addr()
        .map_err(|e| format!("failed to read bound api address: {e}"))?;
    println!(
        "{}",
        json!({
            "api_version": API_VERSION,
            "status": "listening",
            "addr": bound.to_string(),
        })
    );
    let session = Arc::new(Mutex::new(Session::new()));
    let expected_token = Arc::new(token);
    for incoming in listener.incoming() {
        let Ok(stream) = incoming else {
            continue;
        };
        let session = Arc::clone(&session);
        let expected_token = Arc::clone(&expected_token);
        std::thread::spawn(move || {
            let _ = handle_tcp_client(stream, &session, &expected_token);
        });
    }
    Ok(())
}

fn handle_tcp_client(
    stream: TcpStream,
    session: &Arc<Mutex<Session>>,
    expected_token: &str,
) -> Result<(), String> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
    let read_stream = stream
        .try_clone()
        .map_err(|e| format!("failed to clone api tcp stream: {e}"))?;
    let mut reader = BufReader::new(read_stream);
    let mut writer = BufWriter::new(stream);
    while let Some(line) = read_bounded_line(&mut reader)? {
        if line.trim().is_empty() {
            continue;
        }
        let reply = process_line(session, &line, Some(expected_token));
        write_reply_line(&mut writer, &reply)?;
    }
    Ok(())
}

pub fn serve_ndjson<R: BufRead, W: Write>(
    reader: &mut R,
    writer: &mut W,
    expected_token: Option<&str>,
) -> Result<(), String> {
    let session = Arc::new(Mutex::new(Session::new()));
    while let Some(line) = read_bounded_line(reader)? {
        if line.trim().is_empty() {
            continue;
        }
        let reply = process_line(&session, &line, expected_token);
        write_reply_line(writer, &reply)?;
    }
    Ok(())
}

fn process_line(session: &Arc<Mutex<Session>>, line: &str, expected_token: Option<&str>) -> Value {
    let Ok(msg) = serde_json::from_str::<Value>(line) else {
        return err_reply(Value::Null, "invalid JSON request".to_owned());
    };
    let Ok(mut guard) = session.lock() else {
        return err_reply(Value::Null, "internal session lock poisoned".to_owned());
    };
    dispatch_request(&mut guard, &msg, expected_token)
}

fn write_reply_line<W: Write>(writer: &mut W, reply: &Value) -> Result<(), String> {
    let encoded = serde_json::to_string(reply)
        .map_err(|e| format!("failed to serialize API response: {e}"))?;
    writeln!(writer, "{encoded}").map_err(|e| format!("api write error: {e}"))?;
    writer.flush().map_err(|e| format!("api flush error: {e}"))
}

fn read_bounded_line<R: BufRead>(reader: &mut R) -> Result<Option<String>, String> {
    let mut buf = Vec::new();
    let limit = u64::try_from(MAX_API_LINE_BYTES + 1).unwrap_or(u64::MAX);
    let read = reader
        .take(limit)
        .read_until(b'\n', &mut buf)
        .map_err(|e| format!("api read error: {e}"))?;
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

fn dispatch_request(session: &mut Session, msg: &Value, expected_token: Option<&str>) -> Value {
    let id = msg.get("id").cloned().unwrap_or(Value::Null);
    if let Some(expected) = expected_token {
        let provided = msg.get("token").and_then(Value::as_str).unwrap_or("");
        if !constant_time_eq(provided.as_bytes(), expected.as_bytes()) {
            return err_reply(id, "unauthorized: missing or invalid api token".to_owned());
        }
    }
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

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    let mut diff = a.len() ^ b.len();
    for i in 0..a.len().min(b.len()) {
        diff |= usize::from(a[i] ^ b[i]);
    }
    diff == 0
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
