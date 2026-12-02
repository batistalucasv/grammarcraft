use std::fs::File;
use std::io::{self, BufRead, BufReader, BufWriter, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use grammarcraft_engine::{IssueCategory, Session, registry};
use serde_json::{Value, json};

/// Maximum UTF-8 NDJSON request line or HTTP body size (2 MiB).
pub const MAX_API_LINE_BYTES: usize = 2 * 1024 * 1024;
const MAX_HTTP_HEADER_BYTES: usize = 8 * 1024;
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
    "review.clarity_tone",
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
    "ai.selectModel",
    "model.quantize",
];

struct ApiConfig {
    mode: ApiMode,
    model_profile: Option<String>,
    model_file: Option<String>,
    onnx_pt_dir: Option<String>,
    onnx_en_dir: Option<String>,
}

enum ApiMode {
    Stdio,
    Listen { addr: SocketAddr, token: String },
}

pub(crate) fn auto_discover_onnx_bundle(slot: &str) -> Option<PathBuf> {
    if cfg!(test) || std::env::var("GRAMMARCRAFT_DISABLE_AUTO_MODELS").as_deref() == Ok("1") {
        return None;
    }
    let base = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))?;
    let candidate = base.join("grammarcraft").join("models").join(slot);
    candidate
        .join("gector_meta.json")
        .is_file()
        .then_some(candidate)
}

pub(crate) fn load_configured_onnx_specialists(
    session: &mut Session,
    explicit_pt: Option<&str>,
    explicit_en: Option<&str>,
) -> Result<(), String> {
    let env_pt = std::env::var("GRAMMARCRAFT_ONNX_PT_DIR")
        .ok()
        .filter(|v| !v.trim().is_empty());
    let env_en = std::env::var("GRAMMARCRAFT_ONNX_EN_DIR")
        .ok()
        .filter(|v| !v.trim().is_empty());

    if let Some(dir) = explicit_pt.or(env_pt.as_deref()) {
        session
            .load_onnx_specialist_bundle(Path::new(dir))
            .map_err(|e| format!("failed loading PT-BR ONNX specialist bundle `{dir}`: {e}"))?;
    } else if let Some(dir) = auto_discover_onnx_bundle("active-pt-br") {
        let _ = session.load_onnx_specialist_bundle(&dir);
    }

    if let Some(dir) = explicit_en.or(env_en.as_deref()) {
        session
            .load_onnx_specialist_bundle(Path::new(dir))
            .map_err(|e| format!("failed loading EN ONNX specialist bundle `{dir}`: {e}"))?;
    } else if let Some(dir) = auto_discover_onnx_bundle("active-en-us") {
        let _ = session.load_onnx_specialist_bundle(&dir);
    }
    Ok(())
}

fn build_session(cfg: &ApiConfig) -> Result<Session, String> {
    let mut session = Session::new();
    load_configured_onnx_specialists(
        &mut session,
        cfg.onnx_pt_dir.as_deref(),
        cfg.onnx_en_dir.as_deref(),
    )?;
    let env_file = std::env::var("GRAMMARCRAFT_MODEL_FILE")
        .ok()
        .filter(|v| !v.trim().is_empty());
    let env_profile = std::env::var("GRAMMARCRAFT_MODEL_PROFILE")
        .ok()
        .filter(|v| !v.trim().is_empty());
    if let Some(path) = cfg.model_file.as_deref().or(env_file.as_deref()) {
        session
            .load_gector_artifact_file(Path::new(path))
            .map_err(|e| format!("failed loading GECToR model file `{path}`: {e}"))?;
        return Ok(session);
    }
    if let Some(profile) = cfg.model_profile.as_deref().or(env_profile.as_deref()) {
        session
            .run("ai.selectModel", &json!({ "profile": profile }))
            .map_err(|e| format!("failed selecting model profile `{profile}`: {e}"))?;
    }
    Ok(session)
}

pub(crate) fn run(args: &[String]) -> Result<ExitCode, String> {
    let cfg = parse_args(args)?;
    let session = build_session(&cfg)?;
    match cfg.mode {
        ApiMode::Stdio => {
            let stdin = io::stdin();
            let stdout = io::stdout();
            let mut reader = BufReader::new(stdin.lock());
            let mut writer = BufWriter::new(stdout.lock());
            serve_ndjson_with_session(session, &mut reader, &mut writer, None)?;
            Ok(ExitCode::SUCCESS)
        }
        ApiMode::Listen { addr, token } => {
            serve_tcp_listener(session, addr, token)?;
            Ok(ExitCode::SUCCESS)
        }
    }
}

fn parse_args(args: &[String]) -> Result<ApiConfig, String> {
    let mut listen: Option<SocketAddr> = None;
    let mut token: Option<String> = None;
    let mut token_file: Option<String> = None;
    let mut model_profile: Option<String> = None;
    let mut model_file: Option<String> = None;
    let mut onnx_pt_dir: Option<String> = None;
    let mut onnx_en_dir: Option<String> = None;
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
            "--model" => {
                let raw = args
                    .get(i + 1)
                    .ok_or_else(|| "missing profile after `--model`".to_owned())?;
                model_profile = Some(raw.trim().to_owned());
                i += 2;
            }
            "--model-file" => {
                let raw = args
                    .get(i + 1)
                    .ok_or_else(|| "missing path after `--model-file`".to_owned())?;
                model_file = Some(raw.clone());
                i += 2;
            }
            "--onnx-pt-dir" => {
                let raw = args
                    .get(i + 1)
                    .ok_or_else(|| "missing directory after `--onnx-pt-dir`".to_owned())?;
                onnx_pt_dir = Some(raw.clone());
                i += 2;
            }
            "--onnx-en-dir" => {
                let raw = args
                    .get(i + 1)
                    .ok_or_else(|| "missing directory after `--onnx-en-dir`".to_owned())?;
                onnx_en_dir = Some(raw.clone());
                i += 2;
            }
            other => {
                return Err(format!(
                    "unknown api option `{other}` (expected `--stdio` or `--listen <127.0.0.1:PORT> --token <TOKEN> [--model <PROFILE>] [--model-file <PATH>]`)"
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
        return Ok(ApiConfig {
            mode: ApiMode::Stdio,
            model_profile,
            model_file,
            onnx_pt_dir,
            onnx_en_dir,
        });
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
    Ok(ApiConfig {
        mode: ApiMode::Listen {
            addr,
            token: resolved_token,
        },
        model_profile,
        model_file,
        onnx_pt_dir,
        onnx_en_dir,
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

fn serve_tcp_listener(session: Session, addr: SocketAddr, token: String) -> Result<(), String> {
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
            "model_profile": session.selected_model_profile().as_str(),
            "gector_quantized": session.gector_is_quantized(),
        })
    );
    let session = Arc::new(Mutex::new(session));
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
    let mut peek = [0u8; 5];
    let peeked = stream
        .peek(&mut peek)
        .map_err(|e| format!("failed to peek api tcp stream: {e}"))?;
    if peeked >= 5 && &peek == b"POST " {
        return handle_http_check(stream, session, expected_token);
    }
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

fn handle_http_check(
    mut stream: TcpStream,
    session: &Arc<Mutex<Session>>,
    expected_token: &str,
) -> Result<(), String> {
    let mut reader = BufReader::new(
        stream
            .try_clone()
            .map_err(|e| format!("failed to clone http stream: {e}"))?,
    );
    let head = read_http_head(&mut reader)?;
    if head.path != "/v1/check" && head.path != "/v1/clarity-tone" {
        return write_http_response(
            &mut stream,
            "404 Not Found",
            &json!({ "ok": false, "error": "unknown endpoint" }),
        );
    }
    let provided = head.token.as_deref().unwrap_or("");
    if !constant_time_eq(provided.as_bytes(), expected_token.as_bytes()) {
        return write_http_response(
            &mut stream,
            "401 Unauthorized",
            &json!({ "ok": false, "error": "unauthorized" }),
        );
    }
    if head.content_length > MAX_API_LINE_BYTES {
        return write_http_response(
            &mut stream,
            "413 Payload Too Large",
            &json!({ "ok": false, "error": "payload too large" }),
        );
    }
    let mut body = vec![0u8; head.content_length];
    reader
        .read_exact(&mut body)
        .map_err(|e| format!("failed reading http body: {e}"))?;
    let Ok(params) = serde_json::from_slice::<Value>(&body) else {
        return write_http_response(
            &mut stream,
            "400 Bad Request",
            &json!({ "ok": false, "error": "invalid JSON body" }),
        );
    };
    let Ok(mut guard) = session.lock() else {
        return write_http_response(
            &mut stream,
            "500 Internal Server Error",
            &json!({ "ok": false, "error": "session lock poisoned" }),
        );
    };
    let reply = if head.path == "/v1/clarity-tone" {
        run_v1_clarity_tone(&mut guard, Value::Null, &params)
    } else {
        run_v1_check(&mut guard, Value::Null, &params)
    };
    let status = if reply.get("ok") == Some(&Value::Bool(true)) {
        "200 OK"
    } else {
        "400 Bad Request"
    };
    write_http_response(&mut stream, status, &reply)
}

struct HttpHead {
    path: String,
    content_length: usize,
    token: Option<String>,
}

fn read_http_head<R: BufRead>(reader: &mut R) -> Result<HttpHead, String> {
    let mut raw = Vec::new();
    loop {
        if raw.len() >= MAX_HTTP_HEADER_BYTES {
            return Err("HTTP headers exceed maximum size".to_owned());
        }
        let mut line = Vec::new();
        let n = reader
            .take((MAX_HTTP_HEADER_BYTES - raw.len()) as u64)
            .read_until(b'\n', &mut line)
            .map_err(|e| format!("failed reading HTTP headers: {e}"))?;
        if n == 0 || line == b"\r\n" || line == b"\n" {
            break;
        }
        raw.extend_from_slice(&line);
    }
    let text = String::from_utf8(raw).map_err(|_| "HTTP headers are not UTF-8".to_owned())?;
    let mut lines = text.lines();
    let request_line = lines.next().unwrap_or("");
    let path = request_line
        .split_whitespace()
        .nth(1)
        .unwrap_or("")
        .to_owned();
    let mut content_length = 0usize;
    let mut token = None;
    for line in lines {
        if let Some((name, val)) = line.split_once(':') {
            let key = name.trim().to_ascii_lowercase();
            let v = val.trim();
            if key == "content-length" {
                content_length = v.parse::<usize>().unwrap_or(usize::MAX);
            } else if key == "x-grammarcraft-token" {
                token = Some(v.to_owned());
            } else if key == "authorization"
                && let Some(bearer) = v
                    .strip_prefix("Bearer ")
                    .or_else(|| v.strip_prefix("bearer "))
            {
                token = Some(bearer.trim().to_owned());
            }
        }
    }
    Ok(HttpHead {
        path,
        content_length,
        token,
    })
}

fn write_http_response(stream: &mut TcpStream, status: &str, body: &Value) -> Result<(), String> {
    let json_bytes =
        serde_json::to_vec(body).map_err(|e| format!("failed serializing HTTP response: {e}"))?;
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        json_bytes.len()
    );
    stream
        .write_all(header.as_bytes())
        .and_then(|()| stream.write_all(&json_bytes))
        .and_then(|()| stream.flush())
        .map_err(|e| format!("failed writing HTTP response: {e}"))
}

fn serve_ndjson_with_session<R: BufRead, W: Write>(
    session: Session,
    reader: &mut R,
    writer: &mut W,
    expected_token: Option<&str>,
) -> Result<(), String> {
    let session = Arc::new(Mutex::new(session));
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
                "model_profile": session.selected_model_profile().as_str(),
                "gector_active": session.has_gector_tagger(),
                "gector_quantized": session.gector_is_quantized(),
                "onnx_specialists": session.loaded_onnx_specialists(),
            }),
        );
    }
    if method == "check" {
        let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));
        return run_v1_check(session, id, &params);
    }
    if method == "clarity_tone" {
        let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));
        return run_v1_clarity_tone(session, id, &params);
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

fn run_v1_check(session: &mut Session, id: Value, params: &Value) -> Value {
    let started = Instant::now();
    let delta_text = params.get("text").and_then(Value::as_str);
    let language = params
        .get("language")
        .or_else(|| params.get("lang"))
        .and_then(Value::as_str);
    let fast_only = params
        .get("fast_only")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let byte_offset = params
        .get("offset")
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(0);
    let char_offset = params
        .get("char_offset")
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(0);
    let categories = match params.get("categories").and_then(Value::as_array) {
        Some(arr) => {
            let mut parsed = Vec::with_capacity(arr.len());
            for item in arr {
                let Some(cat) = item.as_str().and_then(IssueCategory::parse) else {
                    return err_reply(id, "invalid category in `categories`".to_owned());
                };
                parsed.push(cat);
            }
            Some(parsed)
        }
        None => None,
    };
    match session.check_delta_json(
        delta_text,
        language,
        fast_only,
        byte_offset,
        char_offset,
        categories.as_deref(),
    ) {
        Ok(mut result) => {
            let (hits, misses) = session.cache_stats();
            let (gector_hits, gector_misses) = session.gector_cache_stats();
            if let Some(obj) = result.as_object_mut() {
                obj.insert(
                    "latency_ms".to_owned(),
                    json!(started.elapsed().as_secs_f64() * 1000.0),
                );
                obj.insert("cache_hits".to_owned(), json!(hits));
                obj.insert("cache_misses".to_owned(), json!(misses));
                obj.insert("gector_cache_hits".to_owned(), json!(gector_hits));
                obj.insert("gector_cache_misses".to_owned(), json!(gector_misses));
                obj.insert(
                    "gector_quantized".to_owned(),
                    json!(session.gector_is_quantized()),
                );
                obj.insert(
                    "estimated_memory_bytes".to_owned(),
                    json!(session.estimated_memory_bytes()),
                );
            }
            ok_reply(id, result)
        }
        Err(err) => err_reply(id, err.to_string()),
    }
}

fn run_v1_clarity_tone(session: &mut Session, id: Value, params: &Value) -> Value {
    let started = Instant::now();
    match session.run("review.clarity_tone", params) {
        Ok(mut result) => {
            if let Some(obj) = result.as_object_mut() {
                obj.insert(
                    "latency_ms".to_owned(),
                    json!(started.elapsed().as_secs_f64() * 1000.0),
                );
            }
            ok_reply(id, result)
        }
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
