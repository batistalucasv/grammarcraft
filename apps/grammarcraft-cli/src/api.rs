use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, BufRead, BufReader, BufWriter, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use grammarcraft_engine::{
    IssueCategory, Session, auto_discover_onnx_bundle, onnx_runtime_enabled, registry,
};
use serde_json::{Value, json};

/// Maximum UTF-8 NDJSON request line or HTTP body size (2 MiB).
pub const MAX_API_LINE_BYTES: usize = 2 * 1024 * 1024;
/// Maximum number of concurrent client connections served by `grammarcraft-cli api --listen`.
pub(crate) const MAX_CONCURRENT_HTTP_CLIENTS: usize = 32;
const MAX_HTTP_HEADER_BYTES: usize = 8 * 1024;
/// Total time a client may take to deliver a complete HTTP request head.
const HTTP_HEAD_DEADLINE: Duration = Duration::from_secs(10);
/// Total time a client may take to deliver a complete HTTP request (head + body).
const HTTP_TOTAL_DEADLINE: Duration = Duration::from_secs(30);
/// Time allowed to receive enough bytes to tell HTTP from NDJSON.
const SNIFF_DEADLINE: Duration = Duration::from_secs(10);
const MIN_CLI_TOKEN_CHARS: usize = 16;
const MAX_TOKEN_FILE_BYTES: u64 = 4_096;
const MAX_DICT_ADD_WORD_CHARS: usize = 128;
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
    "review.rewrite",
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
];

struct ApiConfig {
    mode: ApiMode,
    model_profile: Option<String>,
    model_file: Option<String>,
    onnx_pt_dir: Option<String>,
    onnx_en_dir: Option<String>,
    dict_file: Option<PathBuf>,
}

#[derive(Clone)]
struct ApiState {
    session: Arc<Mutex<Session>>,
    dict_path: Option<Arc<PathBuf>>,
}

impl ApiState {
    fn new(session: Session, dict_path: Option<PathBuf>) -> Self {
        Self {
            session: Arc::new(Mutex::new(session)),
            dict_path: dict_path.map(Arc::new),
        }
    }

    fn dict_path(&self) -> Option<&Path> {
        self.dict_path.as_deref().map(PathBuf::as_path)
    }
}

struct ActiveConnGuard {
    active: Arc<AtomicUsize>,
}

impl ActiveConnGuard {
    fn try_acquire(active: &Arc<AtomicUsize>, max: usize) -> Option<Self> {
        active
            .try_update(Ordering::AcqRel, Ordering::Acquire, |current| {
                (current < max).then_some(current + 1)
            })
            .ok()
            .map(|_| Self {
                active: Arc::clone(active),
            })
    }
}

impl Drop for ActiveConnGuard {
    fn drop(&mut self) {
        self.active.fetch_sub(1, Ordering::AcqRel);
    }
}

enum ApiMode {
    Stdio,
    Listen { addr: SocketAddr, token: String },
}

fn resolve_xdg_dict_path(xdg_data_home: Option<&OsStr>, home: Option<&OsStr>) -> Option<PathBuf> {
    let base = xdg_data_home
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            home.filter(|v| !v.is_empty())
                .map(|h| PathBuf::from(h).join(".local/share"))
        })?;
    Some(base.join("grammarcraft").join("CUSTOM.DIC"))
}

fn default_xdg_dict_path() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    resolve_xdg_dict_path(
        std::env::var_os("XDG_DATA_HOME").as_deref(),
        std::env::var_os("HOME").as_deref(),
    )
}

fn load_persisted_dictionary(session: &mut Session, path: &Path) -> Result<(), String> {
    let metadata = match std::fs::metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => {
            return Err(format!(
                "failed to inspect personal dictionary `{}`: {err}",
                path.display()
            ));
        }
    };
    if metadata.len() == 0 {
        return Ok(());
    }
    let path_str = path.to_str().ok_or_else(|| {
        format!(
            "personal dictionary path `{}` is not valid UTF-8",
            path.display()
        )
    })?;
    // Not the `dict.import` command: that would be an undo step, and undoing it empties the
    // dictionary that the next `dict.add` writes back to this file.
    grammarcraft_engine::file_access::unconfined(|| session.load_personal_dictionary(path_str))
        .map_err(|e| {
            format!(
                "failed to load personal dictionary `{}`: {e}",
                path.display()
            )
        })?;
    Ok(())
}

fn persist_dictionary(session: &mut Session, path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| {
            format!(
                "failed to create personal dictionary directory `{}`: {e}",
                parent.display()
            )
        })?;
    }
    let path_str = path.to_str().ok_or_else(|| {
        format!(
            "personal dictionary path `{}` is not valid UTF-8",
            path.display()
        )
    })?;
    grammarcraft_engine::file_access::unconfined(|| {
        session.run(
            "dict.export",
            &json!({ "path": path_str, "encoding": "utf8" }),
        )
    })
    .map_err(|e| {
        format!(
            "failed to persist personal dictionary `{}`: {e}",
            path.display()
        )
    })?;
    Ok(())
}

fn load_configured_onnx_specialists(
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
    } else if onnx_runtime_enabled()
        && !cfg!(test)
        && let Some(dir) = auto_discover_onnx_bundle("active-pt-br")
    {
        let _ = session.load_onnx_specialist_bundle(&dir);
    }

    if let Some(dir) = explicit_en.or(env_en.as_deref()) {
        session
            .load_onnx_specialist_bundle(Path::new(dir))
            .map_err(|e| format!("failed loading EN ONNX specialist bundle `{dir}`: {e}"))?;
    } else if onnx_runtime_enabled()
        && !cfg!(test)
        && let Some(dir) = auto_discover_onnx_bundle("active-en-us")
    {
        let _ = session.load_onnx_specialist_bundle(&dir);
    }
    Ok(())
}

fn build_session(cfg: &ApiConfig) -> Result<Session, String> {
    let mut session = Session::new();
    if let Some(path) = cfg.dict_file.as_deref() {
        load_persisted_dictionary(&mut session, path)?;
    }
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
    let dict_file = cfg.dict_file;
    match cfg.mode {
        ApiMode::Stdio => {
            let stdin = io::stdin();
            let stdout = io::stdout();
            let mut reader = BufReader::new(stdin.lock());
            let mut writer = BufWriter::new(stdout.lock());
            serve_ndjson_with_session(session, &mut reader, &mut writer, None, dict_file)?;
            Ok(ExitCode::SUCCESS)
        }
        ApiMode::Listen { addr, token } => {
            serve_tcp_listener(session, addr, token, dict_file)?;
            Ok(ExitCode::SUCCESS)
        }
    }
}

#[derive(Default)]
struct ParsedApiArgs {
    listen: Option<SocketAddr>,
    token: Option<String>,
    token_file: Option<String>,
    model_profile: Option<String>,
    model_file: Option<String>,
    onnx_pt_dir: Option<String>,
    onnx_en_dir: Option<String>,
    dict_file: Option<PathBuf>,
    no_persist_dict: bool,
    saw_stdio: bool,
}

impl ParsedApiArgs {
    fn apply_flag(&mut self, args: &[String], i: usize) -> Result<usize, String> {
        let Some(arg) = args.get(i).map(String::as_str) else {
            return Ok(i);
        };
        match arg {
            "--stdio" => {
                self.saw_stdio = true;
                Ok(i + 1)
            }
            "--no-persist-dict" => {
                self.no_persist_dict = true;
                Ok(i + 1)
            }
            "--listen" => {
                self.listen = Some(parse_loopback_listen_addr(args.get(i + 1))?);
                Ok(i + 2)
            }
            "--token" => {
                let raw = require_flag_value(args.get(i + 1), "missing value after `--token`")?;
                self.token = Some(raw.trim().to_owned());
                Ok(i + 2)
            }
            "--token-file" => {
                self.token_file = Some(
                    require_flag_value(args.get(i + 1), "missing path after `--token-file`")?
                        .to_owned(),
                );
                Ok(i + 2)
            }
            "--model" => {
                let raw = require_flag_value(args.get(i + 1), "missing profile after `--model`")?;
                self.model_profile = Some(raw.trim().to_owned());
                Ok(i + 2)
            }
            "--model-file" => {
                self.model_file = Some(
                    require_flag_value(args.get(i + 1), "missing path after `--model-file`")?
                        .to_owned(),
                );
                Ok(i + 2)
            }
            "--onnx-pt-dir" => {
                self.onnx_pt_dir = Some(
                    require_flag_value(args.get(i + 1), "missing directory after `--onnx-pt-dir`")?
                        .to_owned(),
                );
                Ok(i + 2)
            }
            "--onnx-en-dir" => {
                self.onnx_en_dir = Some(
                    require_flag_value(args.get(i + 1), "missing directory after `--onnx-en-dir`")?
                        .to_owned(),
                );
                Ok(i + 2)
            }
            "--dict-file" => {
                let raw = require_flag_value(args.get(i + 1), "missing path after `--dict-file`")?;
                if raw.trim().is_empty() {
                    return Err("`--dict-file` path cannot be empty".to_owned());
                }
                self.dict_file = Some(PathBuf::from(raw));
                Ok(i + 2)
            }
            other => Err(format!(
                "unknown api option `{other}` (expected `--stdio` or `--listen <127.0.0.1:PORT> (--token-file <PATH> | --token <TOKEN, min 16 chars>) [--model <PROFILE>] [--model-file <PATH>] [--dict-file <PATH> | --no-persist-dict]`)"
            )),
        }
    }

    fn finalize(self) -> Result<ApiConfig, String> {
        if self.saw_stdio && self.listen.is_some() {
            return Err("cannot combine `--stdio` and `--listen`".to_owned());
        }
        if self.no_persist_dict && self.dict_file.is_some() {
            return Err("cannot combine `--dict-file` and `--no-persist-dict`".to_owned());
        }
        let dict_file = if self.no_persist_dict {
            None
        } else if let Some(explicit) = self.dict_file {
            Some(explicit)
        } else {
            default_xdg_dict_path()
        };
        let mode = resolve_api_mode(self.listen, self.token, self.token_file)?;
        Ok(ApiConfig {
            mode,
            model_profile: self.model_profile,
            model_file: self.model_file,
            onnx_pt_dir: self.onnx_pt_dir,
            onnx_en_dir: self.onnx_en_dir,
            dict_file,
        })
    }
}

fn require_flag_value<'a>(arg: Option<&'a String>, msg: &str) -> Result<&'a str, String> {
    arg.map(String::as_str).ok_or_else(|| msg.to_owned())
}

fn parse_loopback_listen_addr(arg: Option<&String>) -> Result<SocketAddr, String> {
    let raw = require_flag_value(arg, "missing address after `--listen`")?;
    let parsed: SocketAddr = raw
        .parse()
        .map_err(|e| format!("invalid `--listen` socket address `{raw}`: {e}"))?;
    if !parsed.ip().is_loopback() {
        return Err(format!(
            "`--listen` only allows loopback addresses (got `{}`)",
            parsed.ip()
        ));
    }
    Ok(parsed)
}

fn resolve_api_mode(
    listen: Option<SocketAddr>,
    token: Option<String>,
    token_file: Option<String>,
) -> Result<ApiMode, String> {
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
        (Some(t), None) => {
            if t.chars().count() < MIN_CLI_TOKEN_CHARS {
                return Err(format!(
                    "`--token` must be at least {MIN_CLI_TOKEN_CHARS} characters; prefer `--token-file <PATH>`"
                ));
            }
            eprintln!(
                "warning: `--token` is visible to other local users in the process list; prefer `--token-file <PATH>`"
            );
            t
        }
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

fn parse_args(args: &[String]) -> Result<ApiConfig, String> {
    let mut parsed = ParsedApiArgs::default();
    let mut i = 0usize;
    while i < args.len() {
        i = parsed.apply_flag(args, i)?;
    }
    parsed.finalize()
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

fn serve_tcp_listener(
    session: Session,
    addr: SocketAddr,
    token: String,
    dict_path: Option<PathBuf>,
) -> Result<(), String> {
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
    let state = ApiState::new(session, dict_path);
    let expected_token = Arc::new(token);
    let active_clients = Arc::new(AtomicUsize::new(0));
    for incoming in listener.incoming() {
        let Ok(stream) = incoming else {
            continue;
        };
        dispatch_incoming_tcp(
            stream,
            &state,
            &expected_token,
            &active_clients,
            MAX_CONCURRENT_HTTP_CLIENTS,
        );
    }
    Ok(())
}

fn dispatch_incoming_tcp(
    stream: TcpStream,
    state: &ApiState,
    expected_token: &Arc<String>,
    active_clients: &Arc<AtomicUsize>,
    max_clients: usize,
) {
    let Some(guard) = ActiveConnGuard::try_acquire(active_clients, max_clients) else {
        reject_busy_client(stream);
        return;
    };
    let state = state.clone();
    let expected_token = Arc::clone(expected_token);
    let _ = std::thread::Builder::new().spawn(move || {
        let _guard = guard;
        let _ = handle_tcp_client(stream, &state, &expected_token);
    });
}

fn reject_busy_client(mut stream: TcpStream) {
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let _ = write_http_response(
        &mut stream,
        "503 Service Unavailable",
        &json!({
            "ok": false,
            "error": "server busy: too many concurrent connections",
        }),
        None,
    );
    let _ = stream.shutdown(Shutdown::Write);
    let _ = stream.set_nonblocking(true);
    let mut drain = [0u8; 4096];
    let _ = stream.read(&mut drain);
}

fn handle_tcp_client(
    stream: TcpStream,
    state: &ApiState,
    expected_token: &str,
) -> Result<(), String> {
    let started = Instant::now();
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
    match sniff_protocol(&stream, started + SNIFF_DEADLINE)? {
        Sniffed::Closed => return Ok(()),
        Sniffed::Http => return handle_http_request(stream, state, expected_token, started),
        Sniffed::Ndjson => {}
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
        let reply = process_line(state, &line, Some(expected_token));
        write_reply_line(&mut writer, &reply)?;
    }
    Ok(())
}

const HTTP_METHOD_PREFIXES: [&[u8]; 3] = [b"POST ", b"GET ", b"OPTIONS "];

fn is_http_request_prefix(bytes: &[u8]) -> bool {
    HTTP_METHOD_PREFIXES.iter().any(|p| bytes.starts_with(p))
}

/// True while `bytes` could still grow into one of the HTTP method prefixes.
fn could_become_http_prefix(bytes: &[u8]) -> bool {
    HTTP_METHOD_PREFIXES
        .iter()
        .any(|p| p.starts_with(bytes) || bytes.starts_with(p))
}

enum Sniffed {
    Http,
    Ndjson,
    Closed,
}

/// Peek until the first bytes identify the protocol. A single `peek` may return fewer bytes than
/// requested, so loop until the prefix is decided, the peer closes, or the deadline passes.
///
/// The caller's read timeout is restored afterwards: it is a property of the socket, so leaving the
/// shortened one in place would drop idle NDJSON clients early.
fn sniff_protocol(stream: &TcpStream, deadline: Instant) -> Result<Sniffed, String> {
    let read_timeout = stream
        .read_timeout()
        .map_err(|e| format!("failed to read api tcp timeout: {e}"))?;
    let sniffed = peek_protocol(stream, deadline);
    stream
        .set_read_timeout(read_timeout)
        .map_err(|e| format!("failed to restore api tcp timeout: {e}"))?;
    sniffed
}

fn peek_protocol(stream: &TcpStream, deadline: Instant) -> Result<Sniffed, String> {
    let mut peek = [0u8; 8];
    let mut last_len = 0usize;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err("timed out waiting for the first request bytes".to_owned());
        }
        let _ = stream.set_read_timeout(Some(remaining));
        let peeked = stream
            .peek(&mut peek)
            .map_err(|e| format!("failed to peek api tcp stream: {e}"))?;
        let seen = peek.get(..peeked).unwrap_or(&[]);
        if peeked == 0 {
            return Ok(Sniffed::Closed);
        }
        if is_http_request_prefix(seen) {
            return Ok(Sniffed::Http);
        }
        if !could_become_http_prefix(seen) {
            return Ok(Sniffed::Ndjson);
        }
        if peeked == last_len {
            // No new bytes yet: `peek` returns immediately while data is buffered.
            std::thread::sleep(Duration::from_millis(5));
        }
        last_len = peeked;
    }
}

/// A reader that enforces an absolute deadline across every `read`, so a slow client cannot
/// reset the timeout by trickling one byte at a time.
struct DeadlineReader {
    stream: TcpStream,
    deadline: Instant,
}

impl Read for DeadlineReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let remaining = self.deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "request deadline exceeded",
            ));
        }
        self.stream.set_read_timeout(Some(remaining))?;
        self.stream.read(buf)
    }
}

fn is_timeout(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
    )
}

/// An HTTP request that cannot be served; reported to the client with `status`.
struct HttpError {
    status: &'static str,
    message: String,
}

impl HttpError {
    fn new(status: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }

    fn from_io(context: &str, err: &io::Error) -> Self {
        if is_timeout(err) {
            Self::new("408 Request Timeout", format!("{context}: timed out"))
        } else {
            Self::new("400 Bad Request", format!("{context}: {err}"))
        }
    }
}

fn allowed_cors_origin(origin: Option<&str>) -> Option<&str> {
    let raw = origin?.trim();
    if raw.is_empty()
        || raw
            .bytes()
            .any(|b| b == b'\r' || b == b'\n' || b.is_ascii_whitespace())
    {
        return None;
    }
    if let Some(rest) = raw
        .strip_prefix("moz-extension://")
        .or_else(|| raw.strip_prefix("chrome-extension://"))
    {
        let valid_host = !rest.is_empty()
            && rest
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.');
        return valid_host.then_some(raw);
    }
    if let Some(rest) = raw
        .strip_prefix("http://127.0.0.1")
        .or_else(|| raw.strip_prefix("http://localhost"))
        .or_else(|| raw.strip_prefix("http://[::1]"))
    {
        if rest.is_empty() {
            return Some(raw);
        }
        if let Some(port) = rest.strip_prefix(':')
            && !port.is_empty()
            && port.parse::<u16>().is_ok()
        {
            return Some(raw);
        }
    }
    None
}

fn is_known_http_path(path: &str) -> bool {
    matches!(
        path,
        "/v1/health" | "/v1/check" | "/v1/clarity-tone" | "/v1/rewrite" | "/v1/dict/add"
    )
}

fn handle_http_request(
    mut stream: TcpStream,
    state: &ApiState,
    expected_token: &str,
    started: Instant,
) -> Result<(), String> {
    if let Ok(peer) = stream.peer_addr()
        && !peer.ip().is_loopback()
    {
        return write_http_response(
            &mut stream,
            "403 Forbidden",
            &json!({ "ok": false, "error": "loopback connections only" }),
            None,
        );
    }
    let mut reader = BufReader::new(DeadlineReader {
        stream: stream
            .try_clone()
            .map_err(|e| format!("failed to clone http stream: {e}"))?,
        deadline: started + HTTP_HEAD_DEADLINE,
    });
    let head = match read_http_head(&mut reader) {
        Ok(head) => head,
        Err(err) => {
            return write_http_response(
                &mut stream,
                err.status,
                &json!({ "ok": false, "error": err.message }),
                None,
            );
        }
    };
    reader.get_mut().deadline = started + HTTP_TOTAL_DEADLINE;
    let allowed_origin = allowed_cors_origin(head.origin.as_deref());

    if !is_known_http_path(&head.path) {
        return write_http_response(
            &mut stream,
            "404 Not Found",
            &json!({ "ok": false, "error": "unknown endpoint" }),
            allowed_origin,
        );
    }

    if head.method == "OPTIONS" {
        if head.origin.is_some() && allowed_origin.is_none() {
            return write_http_response(
                &mut stream,
                "403 Forbidden",
                &json!({ "ok": false, "error": "origin not allowed" }),
                None,
            );
        }
        return write_http_no_content(&mut stream, allowed_origin);
    }

    let provided = head.token.as_deref().unwrap_or("");
    if !constant_time_eq(provided.as_bytes(), expected_token.as_bytes()) {
        return write_http_response(
            &mut stream,
            "401 Unauthorized",
            &json!({ "ok": false, "error": "unauthorized" }),
            allowed_origin,
        );
    }

    if head.path == "/v1/health" {
        if head.method != "GET" {
            return write_http_response(
                &mut stream,
                "405 Method Not Allowed",
                &json!({ "ok": false, "error": "method not allowed" }),
                allowed_origin,
            );
        }
        let Ok(guard) = state.session.lock() else {
            return write_http_response(
                &mut stream,
                "500 Internal Server Error",
                &json!({ "ok": false, "error": "session lock poisoned" }),
                allowed_origin,
            );
        };
        let reply = ok_reply(Value::Null, build_health_result(&guard));
        return write_http_response(&mut stream, "200 OK", &reply, allowed_origin);
    }

    if head.method != "POST" {
        return write_http_response(
            &mut stream,
            "405 Method Not Allowed",
            &json!({ "ok": false, "error": "method not allowed" }),
            allowed_origin,
        );
    }

    if head.content_length > MAX_API_LINE_BYTES {
        return write_http_response(
            &mut stream,
            "413 Payload Too Large",
            &json!({ "ok": false, "error": "payload too large" }),
            allowed_origin,
        );
    }
    let mut body = vec![0u8; head.content_length];
    if let Err(e) = reader.read_exact(&mut body) {
        let err = HttpError::from_io("failed reading http body", &e);
        return write_http_response(
            &mut stream,
            err.status,
            &json!({ "ok": false, "error": err.message }),
            allowed_origin,
        );
    }
    let Ok(params) = serde_json::from_slice::<Value>(&body) else {
        return write_http_response(
            &mut stream,
            "400 Bad Request",
            &json!({ "ok": false, "error": "invalid JSON body" }),
            allowed_origin,
        );
    };
    let Ok(mut guard) = state.session.lock() else {
        return write_http_response(
            &mut stream,
            "500 Internal Server Error",
            &json!({ "ok": false, "error": "session lock poisoned" }),
            allowed_origin,
        );
    };
    let reply = match head.path.as_str() {
        "/v1/clarity-tone" => run_v1_clarity_tone(&mut guard, Value::Null, &params),
        "/v1/rewrite" => run_http_v1_rewrite(&mut guard, &params),
        "/v1/dict/add" => run_http_v1_dict_add(&mut guard, &params, state.dict_path()),
        _ => run_v1_check(&mut guard, Value::Null, &params),
    };
    let status = if reply.get("ok") == Some(&Value::Bool(true)) {
        "200 OK"
    } else {
        "400 Bad Request"
    };
    write_http_response(&mut stream, status, &reply, allowed_origin)
}

struct HttpHead {
    method: String,
    path: String,
    content_length: usize,
    token: Option<String>,
    origin: Option<String>,
}

fn read_http_head<R: BufRead>(reader: &mut R) -> Result<HttpHead, HttpError> {
    let mut raw = Vec::new();
    loop {
        if raw.len() >= MAX_HTTP_HEADER_BYTES {
            return Err(HttpError::new(
                "431 Request Header Fields Too Large",
                "HTTP headers exceed maximum size",
            ));
        }
        let mut line = Vec::new();
        let n = reader
            .take((MAX_HTTP_HEADER_BYTES - raw.len()) as u64)
            .read_until(b'\n', &mut line)
            .map_err(|e| HttpError::from_io("failed reading HTTP headers", &e))?;
        if n == 0 || line == b"\r\n" || line == b"\n" {
            break;
        }
        raw.extend_from_slice(&line);
    }
    let text = String::from_utf8(raw)
        .map_err(|_| HttpError::new("400 Bad Request", "HTTP headers are not UTF-8"))?;
    let mut lines = text.lines();
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_owned();
    let raw_path = parts.next().unwrap_or("");
    let path = raw_path.split('?').next().unwrap_or(raw_path).to_owned();
    let mut content_length = 0usize;
    let mut saw_content_length = false;
    let mut token = None;
    let mut origin = None;
    for line in lines {
        if let Some((name, val)) = line.split_once(':') {
            let key = name.trim().to_ascii_lowercase();
            let v = val.trim();
            if key == "content-length" {
                if saw_content_length {
                    return Err(HttpError::new(
                        "400 Bad Request",
                        "duplicate Content-Length header",
                    ));
                }
                saw_content_length = true;
                content_length = v.parse::<usize>().unwrap_or(usize::MAX);
            } else if key == "transfer-encoding" {
                return Err(HttpError::new(
                    "501 Not Implemented",
                    "Transfer-Encoding is not supported; send Content-Length",
                ));
            } else if key == "x-grammarcraft-token" {
                token = Some(v.to_owned());
            } else if key == "authorization"
                && let Some(bearer) = v
                    .strip_prefix("Bearer ")
                    .or_else(|| v.strip_prefix("bearer "))
            {
                token = Some(bearer.trim().to_owned());
            } else if key == "origin" {
                origin = Some(v.to_owned());
            }
        }
    }
    Ok(HttpHead {
        method,
        path,
        content_length,
        token,
        origin,
    })
}

fn format_cors_headers(allowed_origin: Option<&str>) -> String {
    match allowed_origin {
        Some(origin) => format!(
            "Access-Control-Allow-Origin: {origin}\r\n\
             Vary: Origin\r\n\
             Access-Control-Allow-Headers: Content-Type, Authorization\r\n\
             Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n"
        ),
        None => "Vary: Origin\r\n".to_owned(),
    }
}

fn write_http_response(
    stream: &mut TcpStream,
    status: &str,
    body: &Value,
    allowed_origin: Option<&str>,
) -> Result<(), String> {
    let json_bytes =
        serde_json::to_vec(body).map_err(|e| format!("failed serializing HTTP response: {e}"))?;
    let cors = format_cors_headers(allowed_origin);
    let header = format!(
        "HTTP/1.1 {status}\r\n{cors}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        json_bytes.len()
    );
    stream
        .write_all(header.as_bytes())
        .and_then(|()| stream.write_all(&json_bytes))
        .and_then(|()| stream.flush())
        .map_err(|e| format!("failed writing HTTP response: {e}"))
}

fn write_http_no_content(
    stream: &mut TcpStream,
    allowed_origin: Option<&str>,
) -> Result<(), String> {
    let cors = match allowed_origin {
        Some(_) => format_cors_headers(allowed_origin),
        None => "Vary: Origin\r\n\
                 Access-Control-Allow-Headers: Content-Type, Authorization\r\n\
                 Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n"
            .to_owned(),
    };
    let header =
        format!("HTTP/1.1 204 No Content\r\n{cors}Content-Length: 0\r\nConnection: close\r\n\r\n");
    stream
        .write_all(header.as_bytes())
        .and_then(|()| stream.flush())
        .map_err(|e| format!("failed writing HTTP 204 response: {e}"))
}

fn serve_ndjson_with_session<R: BufRead, W: Write>(
    session: Session,
    reader: &mut R,
    writer: &mut W,
    expected_token: Option<&str>,
    dict_path: Option<PathBuf>,
) -> Result<(), String> {
    let state = ApiState::new(session, dict_path);
    while let Some(line) = read_bounded_line(reader)? {
        if line.trim().is_empty() {
            continue;
        }
        let reply = process_line(&state, &line, expected_token);
        write_reply_line(writer, &reply)?;
    }
    Ok(())
}

fn process_line(state: &ApiState, line: &str, expected_token: Option<&str>) -> Value {
    let Ok(msg) = serde_json::from_str::<Value>(line) else {
        return err_reply(Value::Null, "invalid JSON request".to_owned());
    };
    let Ok(mut guard) = state.session.lock() else {
        return err_reply(Value::Null, "internal session lock poisoned".to_owned());
    };
    dispatch_request(&mut guard, &msg, expected_token, state.dict_path())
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

fn dispatch_request(
    session: &mut Session,
    msg: &Value,
    expected_token: Option<&str>,
    dict_path: Option<&Path>,
) -> Value {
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
        return ok_reply(id, build_health_result(session));
    }
    if method == "check" {
        let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));
        return run_v1_check(session, id, &params);
    }
    if method == "clarity_tone" {
        let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));
        return run_v1_clarity_tone(session, id, &params);
    }
    if method == "rewrite" {
        let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));
        return run_v1_rewrite(session, id, &params);
    }
    if !ALLOWED_METHODS.contains(&method) {
        return err_reply(id, format!("method `{raw_method}` is not allowed in api"));
    }
    let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));
    if let Err(error) = crate::host_guard::reject_filesystem_params(method, &params) {
        return err_reply(id, error);
    }
    match session.run(method, &params) {
        Ok(result) => {
            if matches!(method, "dict.add" | "dict.remove")
                && let Some(path) = dict_path
                && let Err(err) = persist_dictionary(session, path)
            {
                return err_reply(id, err);
            }
            ok_reply(id, result)
        }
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

fn run_v1_rewrite(session: &mut Session, id: Value, params: &Value) -> Value {
    let started = Instant::now();
    match session.run("review.rewrite", params) {
        Ok(mut result) => {
            let language = result.get("language").cloned().unwrap_or(Value::Null);
            let proposals = result
                .get("proposals")
                .cloned()
                .unwrap_or_else(|| json!([]));
            if let Some(obj) = result.as_object_mut() {
                obj.insert(
                    "latency_ms".to_owned(),
                    json!(started.elapsed().as_secs_f64() * 1000.0),
                );
            }
            json!({
                "api_version": API_VERSION,
                "id": id,
                "ok": true,
                "language": language,
                "proposals": proposals,
                "result": result,
            })
        }
        Err(err) => err_reply(id, err.to_string()),
    }
}

fn run_http_v1_rewrite(session: &mut Session, params: &Value) -> Value {
    if !params.is_object() {
        return err_reply(Value::Null, "request body must be a JSON object".to_owned());
    }
    if params.get("text").and_then(Value::as_str).is_none() {
        return err_reply(Value::Null, "missing string `text` field".to_owned());
    }
    run_v1_rewrite(session, Value::Null, params)
}

fn run_http_v1_dict_add(session: &mut Session, params: &Value, dict_path: Option<&Path>) -> Value {
    let Some(raw_word) = params.get("word").and_then(Value::as_str) else {
        return err_reply(Value::Null, "missing string `word` field".to_owned());
    };
    let word = raw_word.trim();
    if word.is_empty() {
        return err_reply(Value::Null, "`word` must not be empty".to_owned());
    }
    if word.chars().count() > MAX_DICT_ADD_WORD_CHARS {
        return err_reply(
            Value::Null,
            format!("`word` exceeds maximum length of {MAX_DICT_ADD_WORD_CHARS} characters"),
        );
    }
    match session.run("dict.add", &json!({ "word": word })) {
        Ok(result) => {
            if let Some(path) = dict_path
                && let Err(err) = persist_dictionary(session, path)
            {
                return err_reply(Value::Null, err);
            }
            json!({
                "api_version": API_VERSION,
                "id": Value::Null,
                "ok": true,
                "word": word,
                "result": result,
            })
        }
        Err(err) => err_reply(Value::Null, err.to_string()),
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    let mut diff = a.len() ^ b.len();
    for i in 0..a.len().min(b.len()) {
        diff |= usize::from(a[i] ^ b[i]);
    }
    diff == 0
}

fn build_health_result(session: &Session) -> Value {
    json!({
        "status": "ok",
        "version": env!("CARGO_PKG_VERSION"),
        "commands": registry().all().len(),
        "model_profile": session.selected_model_profile().as_str(),
        "onnx_enabled": onnx_runtime_enabled(),
        "gector_active": session.has_gector_tagger(),
        "gector_quantized": session.gector_is_quantized(),
        "onnx_specialists": session.loaded_onnx_specialists(),
    })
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

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use std::ffi::OsStr;
    use std::io::{Cursor, Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    use grammarcraft_engine::Session;
    use serde_json::{Value, json};

    use super::{
        ActiveConnGuard, ApiState, MAX_CONCURRENT_HTTP_CLIENTS, Sniffed, allowed_cors_origin,
        build_session, dispatch_incoming_tcp, handle_tcp_client, parse_args, resolve_xdg_dict_path,
        serve_ndjson_with_session, sniff_protocol,
    };

    fn send_raw_http_with_state(state: ApiState, raw_request: &str, token: &str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().expect("local addr");
        let expected = token.to_owned();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().expect("accept loopback client");
            handle_tcp_client(stream, &state, &expected).expect("handle http request");
        });
        let mut client = TcpStream::connect(addr).expect("connect loopback");
        client
            .write_all(raw_request.as_bytes())
            .expect("write raw request");
        client.flush().expect("flush raw request");
        let mut response = String::new();
        client
            .read_to_string(&mut response)
            .expect("read raw response");
        server.join().expect("server thread join");
        response
    }

    fn send_raw_http(raw_request: &str, token: &str) -> String {
        send_raw_http_with_state(ApiState::new(Session::new(), None), raw_request, token)
    }

    #[test]
    fn allowed_cors_origin_accepts_only_extension_and_loopback_origins() {
        assert_eq!(
            allowed_cors_origin(Some("moz-extension://1234abcd-5678-90ef-1234-567890abcdef")),
            Some("moz-extension://1234abcd-5678-90ef-1234-567890abcdef")
        );
        assert_eq!(
            allowed_cors_origin(Some("chrome-extension://abcdefghijklmnopabcdefghijklmnop")),
            Some("chrome-extension://abcdefghijklmnopabcdefghijklmnop")
        );
        assert_eq!(
            allowed_cors_origin(Some("http://127.0.0.1")),
            Some("http://127.0.0.1")
        );
        assert_eq!(
            allowed_cors_origin(Some("http://127.0.0.1:47891")),
            Some("http://127.0.0.1:47891")
        );
        assert_eq!(
            allowed_cors_origin(Some("http://localhost:3000")),
            Some("http://localhost:3000")
        );
        assert_eq!(allowed_cors_origin(Some("https://evil.example")), None);
        assert_eq!(
            allowed_cors_origin(Some("http://localhost.evil.example")),
            None
        );
        assert_eq!(
            allowed_cors_origin(Some("http://127.0.0.1.evil.example")),
            None
        );
        assert_eq!(allowed_cors_origin(Some("*")), None);
        assert_eq!(allowed_cors_origin(Some("moz-extension://")), None);
        assert_eq!(
            allowed_cors_origin(Some("moz-extension://abc\r\nX-Injected: 1")),
            None
        );
    }

    #[test]
    fn http_options_preflight_and_health_enforce_cors_and_bearer_auth() {
        let token = "secret-loopback-token";
        let ext_origin = "moz-extension://1234abcd-5678-90ef-1234-567890abcdef";

        // 1. Trusted extension preflight succeeds with 204 and echoed Origin (no wildcard).
        let preflight_ok = send_raw_http(
            &format!(
                "OPTIONS /v1/check HTTP/1.1\r\n\
                 Host: 127.0.0.1\r\n\
                 Origin: {ext_origin}\r\n\
                 Access-Control-Request-Method: POST\r\n\r\n"
            ),
            token,
        );
        assert!(preflight_ok.starts_with("HTTP/1.1 204 No Content\r\n"));
        assert!(preflight_ok.contains(&format!("Access-Control-Allow-Origin: {ext_origin}\r\n")));
        assert!(
            preflight_ok.contains("Access-Control-Allow-Headers: Content-Type, Authorization\r\n")
        );
        assert!(preflight_ok.contains("Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n"));
        assert!(!preflight_ok.contains("Access-Control-Allow-Origin: *"));

        // 2. Untrusted website origin is rejected on preflight with no ACAO header.
        let preflight_evil = send_raw_http(
            "OPTIONS /v1/check HTTP/1.1\r\n\
             Host: 127.0.0.1\r\n\
             Origin: https://evil.example\r\n\
             Access-Control-Request-Method: POST\r\n\r\n",
            token,
        );
        assert!(preflight_evil.starts_with("HTTP/1.1 403 Forbidden\r\n"));
        assert!(!preflight_evil.contains("Access-Control-Allow-Origin"));

        // 3. GET /v1/health without Bearer token is rejected with 401.
        let health_unauth = send_raw_http(
            &format!(
                "GET /v1/health HTTP/1.1\r\n\
                 Host: 127.0.0.1\r\n\
                 Origin: {ext_origin}\r\n\r\n"
            ),
            token,
        );
        assert!(health_unauth.starts_with("HTTP/1.1 401 Unauthorized\r\n"));
        assert!(health_unauth.contains(&format!("Access-Control-Allow-Origin: {ext_origin}\r\n")));

        // 4. GET /v1/health with valid Bearer token returns health JSON including onnx_specialists.
        let health_ok = send_raw_http(
            &format!(
                "GET /v1/health HTTP/1.1\r\n\
                 Host: 127.0.0.1\r\n\
                 Origin: {ext_origin}\r\n\
                 Authorization: Bearer {token}\r\n\r\n"
            ),
            token,
        );
        assert!(health_ok.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(health_ok.contains(&format!("Access-Control-Allow-Origin: {ext_origin}\r\n")));
        let (_, body) = health_ok
            .split_once("\r\n\r\n")
            .expect("http response separator");
        let parsed: Value = serde_json::from_str(body).expect("valid health json");
        assert_eq!(parsed.get("ok"), Some(&Value::Bool(true)));
        let result = parsed.get("result").expect("health result");
        assert_eq!(result.get("status").and_then(Value::as_str), Some("ok"));
        assert!(result.get("version").and_then(Value::as_str).is_some());
        assert!(
            result
                .get("onnx_specialists")
                .and_then(Value::as_array)
                .is_some()
        );

        // 5. GET /v1/health from untrusted origin never echoes Access-Control-Allow-Origin.
        let health_evil_origin = send_raw_http(
            &format!(
                "GET /v1/health HTTP/1.1\r\n\
                 Host: 127.0.0.1\r\n\
                 Origin: https://evil.example\r\n\
                 Authorization: Bearer {token}\r\n\r\n"
            ),
            token,
        );
        assert!(health_evil_origin.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(!health_evil_origin.contains("Access-Control-Allow-Origin"));
    }

    fn post_json_http(path: &str, body: &str, token: Option<&str>, origin: &str) -> String {
        let auth = token
            .map(|t| format!("Authorization: Bearer {t}\r\n"))
            .unwrap_or_default();
        let raw = format!(
            "POST {path} HTTP/1.1\r\n\
             Host: 127.0.0.1\r\n\
             Origin: {origin}\r\n\
             Content-Type: application/json\r\n\
             {auth}\
             Content-Length: {}\r\n\r\n\
             {body}",
            body.len()
        );
        send_raw_http(&raw, "secret-loopback-token")
    }

    #[test]
    fn http_rewrite_endpoint_returns_proposals_and_enforces_auth() {
        let token = "secret-loopback-token";
        let ext_origin = "moz-extension://1234abcd-5678-90ef-1234-567890abcdef";

        let unauth = post_json_http(
            "/v1/rewrite",
            r#"{"text":"Tendo em vista que o prazo acabou, precisamos reagendar."}"#,
            None,
            ext_origin,
        );
        assert!(unauth.starts_with("HTTP/1.1 401 Unauthorized\r\n"));

        let pt_resp = post_json_http(
            "/v1/rewrite",
            r#"{"text":"Tendo em vista que o prazo acabou, precisamos reagendar.","lang":"auto"}"#,
            Some(token),
            ext_origin,
        );
        assert!(pt_resp.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(pt_resp.contains(&format!("Access-Control-Allow-Origin: {ext_origin}\r\n")));
        let (_, pt_body) = pt_resp.split_once("\r\n\r\n").expect("http separator");
        let parsed: Value = serde_json::from_str(pt_body).expect("valid rewrite json");
        assert_eq!(parsed["ok"], true);
        assert_eq!(parsed["language"], "pt-BR");
        assert_eq!(parsed["result"]["language"], "pt-BR");
        let proposals = parsed["proposals"].as_array().expect("proposals array");
        assert_eq!(proposals.len(), 1);
        assert_eq!(
            proposals[0]["rewritten"],
            "Porque o prazo acabou, precisamos reagendar."
        );
        assert_eq!(parsed["result"]["proposals"], parsed["proposals"]);

        let en_resp = post_json_http(
            "/v1/rewrite",
            r#"{"text":"In order to ship faster, we simplified the flow.","language":"en-US"}"#,
            Some(token),
            ext_origin,
        );
        assert!(en_resp.starts_with("HTTP/1.1 200 OK\r\n"));
        let (_, en_body) = en_resp.split_once("\r\n\r\n").expect("http separator");
        let en_parsed: Value = serde_json::from_str(en_body).expect("valid en rewrite json");
        assert_eq!(en_parsed["ok"], true);
        assert_eq!(en_parsed["language"], "en-US");
        assert_eq!(
            en_parsed["proposals"][0]["rewritten"],
            "To ship faster, we simplified the flow."
        );
    }

    #[test]
    fn http_dict_add_endpoint_validates_adds_word_and_enforces_auth() {
        let token = "secret-loopback-token";
        let ext_origin = "chrome-extension://abcdefghijklmnopabcdefghijklmnop";

        let unauth = post_json_http(
            "/v1/dict/add",
            r#"{"word":"GrammarCraft"}"#,
            None,
            ext_origin,
        );
        assert!(unauth.starts_with("HTTP/1.1 401 Unauthorized\r\n"));

        let ok_resp = post_json_http(
            "/v1/dict/add",
            r#"{"word":"  GrammarCraft  "}"#,
            Some(token),
            ext_origin,
        );
        assert!(ok_resp.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(ok_resp.contains(&format!("Access-Control-Allow-Origin: {ext_origin}\r\n")));
        let (_, body) = ok_resp.split_once("\r\n\r\n").expect("http separator");
        let parsed: Value = serde_json::from_str(body).expect("valid dict add json");
        assert_eq!(parsed["ok"], true);
        assert_eq!(parsed["word"], "GrammarCraft");
        assert_eq!(parsed["result"]["added"], true);
        assert_eq!(parsed["result"]["count"], 1);

        let empty_resp =
            post_json_http("/v1/dict/add", r#"{"word":"   "}"#, Some(token), ext_origin);
        assert!(empty_resp.starts_with("HTTP/1.1 400 Bad Request\r\n"));

        let long_word = "a".repeat(129);
        let long_body = format!(r#"{{"word":"{long_word}"}}"#);
        let too_long_resp = post_json_http("/v1/dict/add", &long_body, Some(token), ext_origin);
        assert!(too_long_resp.starts_with("HTTP/1.1 400 Bad Request\r\n"));
    }

    #[test]
    fn tcp_concurrency_cap_returns_503_and_raii_guard_recovers() {
        let token = "secret-loopback-token";
        let state = ApiState::new(Session::new(), None);
        let active = Arc::new(AtomicUsize::new(MAX_CONCURRENT_HTTP_CLIENTS));

        // 1. Saturated counter rejects immediately with 503 Service Unavailable JSON.
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().expect("local addr");
        let state_busy = state.clone();
        let active_busy = Arc::clone(&active);
        let expected = Arc::new(token.to_owned());
        let expected_busy = Arc::clone(&expected);
        let server_busy = std::thread::spawn(move || {
            let (stream, _) = listener.accept().expect("accept busy client");
            dispatch_incoming_tcp(
                stream,
                &state_busy,
                &expected_busy,
                &active_busy,
                MAX_CONCURRENT_HTTP_CLIENTS,
            );
        });

        let mut busy_client = TcpStream::connect(addr).expect("connect busy client");
        busy_client
            .write_all(
                format!(
                    "GET /v1/health HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {token}\r\n\r\n"
                )
                .as_bytes(),
            )
            .expect("write busy request");
        busy_client.flush().expect("flush busy request");
        let mut busy_resp = String::new();
        busy_client
            .read_to_string(&mut busy_resp)
            .expect("read busy response");
        server_busy.join().expect("busy accept thread join");

        assert!(busy_resp.starts_with("HTTP/1.1 503 Service Unavailable\r\n"));
        let (_, busy_body) = busy_resp.split_once("\r\n\r\n").expect("http separator");
        let parsed_busy: Value = serde_json::from_str(busy_body).expect("valid 503 json");
        assert_eq!(parsed_busy["ok"], false);
        assert_eq!(
            parsed_busy["error"],
            "server busy: too many concurrent connections"
        );
        assert_eq!(active.load(Ordering::Acquire), MAX_CONCURRENT_HTTP_CLIENTS);

        // 2. RAII ActiveConnGuard acquires up to cap and always decrements on drop.
        active.store(0, Ordering::Release);
        {
            let g1 = ActiveConnGuard::try_acquire(&active, 1).expect("slot 0 acquired");
            assert_eq!(active.load(Ordering::Acquire), 1);
            assert!(ActiveConnGuard::try_acquire(&active, 1).is_none());
            drop(g1);
        }
        assert_eq!(active.load(Ordering::Acquire), 0);

        // 3. When below cap, dispatch_incoming_tcp serves 200 OK and returns active count to 0.
        let listener2 = TcpListener::bind("127.0.0.1:0").expect("bind loopback 2");
        let addr2 = listener2.local_addr().expect("local addr 2");
        let active_ok = Arc::clone(&active);
        let state_ok = state.clone();
        let expected_ok = Arc::clone(&expected);
        let server_ok = std::thread::spawn(move || {
            let (stream, _) = listener2.accept().expect("accept ok client");
            dispatch_incoming_tcp(
                stream,
                &state_ok,
                &expected_ok,
                &active_ok,
                MAX_CONCURRENT_HTTP_CLIENTS,
            );
        });

        let mut ok_client = TcpStream::connect(addr2).expect("connect ok client");
        ok_client
            .write_all(
                format!(
                    "GET /v1/health HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {token}\r\n\r\n"
                )
                .as_bytes(),
            )
            .expect("write ok request");
        ok_client.flush().expect("flush ok request");
        let mut ok_resp = String::new();
        ok_client
            .read_to_string(&mut ok_resp)
            .expect("read ok response");
        server_ok.join().expect("ok accept thread join");
        assert!(ok_resp.starts_with("HTTP/1.1 200 OK\r\n"));

        for _ in 0..50 {
            if active.load(Ordering::Acquire) == 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(active.load(Ordering::Acquire), 0);
    }

    #[test]
    fn undo_after_start_does_not_erase_the_stored_dictionary() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock after epoch")
            .as_nanos();
        let dict_path = std::env::temp_dir().join(format!(
            "grammarcraft-api-dict-undo-{}-{nanos}.dic",
            std::process::id()
        ));
        std::fs::write(&dict_path, "xylophonia\n").expect("write stored dictionary");
        let args = [
            "--stdio".to_owned(),
            "--dict-file".to_owned(),
            dict_path.to_string_lossy().into_owned(),
        ];
        let cfg = parse_args(&args).expect("parse --dict-file");
        let session = build_session(&cfg).expect("build session");
        assert!(session.personal_dict().contains("xylophonia"));

        let input = format!(
            "{}\n{}\n",
            json!({ "id": 1, "method": "v1.history.undo" }),
            json!({ "id": 2, "method": "v1.dict.add", "params": { "word": "Quuxorama" } }),
        );
        let mut out = Vec::new();
        serve_ndjson_with_session(
            session,
            &mut Cursor::new(input.into_bytes()),
            &mut out,
            None,
            cfg.dict_file.clone(),
        )
        .expect("serve");
        let stored = std::fs::read_to_string(&dict_path).expect("read stored dictionary");
        let _ = std::fs::remove_file(&dict_path);
        assert!(stored.contains("xylophonia"), "stored words lost: {stored}");
        assert!(stored.to_lowercase().contains("quuxorama"));
    }

    #[test]
    fn persistent_custom_dic_roundtrips_across_daemon_restart() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock after epoch")
            .as_nanos();
        let root_dir = std::env::temp_dir().join(format!(
            "grammarcraft-api-dict-test-{}-{nanos}",
            std::process::id()
        ));
        let dict_path = root_dir.join("nested").join("CUSTOM.DIC");
        let dict_str = dict_path.to_string_lossy().into_owned();
        let args = vec![
            "--stdio".to_owned(),
            "--dict-file".to_owned(),
            dict_str.clone(),
        ];

        // Daemon instance 1: missing CUSTOM.DIC on startup is allowed.
        let cfg1 = parse_args(&args).expect("parse --dict-file");
        assert_eq!(cfg1.dict_file.as_deref(), Some(dict_path.as_path()));
        let session1 = build_session(&cfg1).expect("build initial session");
        let state1 = ApiState::new(session1, cfg1.dict_file.clone());

        // Add via HTTP POST /v1/dict/add (simulates browser extension `+ Dicionário`).
        let token = "secret-loopback-token";
        let body = r#"{"word":"Xylophonia"}"#;
        let raw_req = format!(
            "POST /v1/dict/add HTTP/1.1\r\n\
             Host: 127.0.0.1\r\n\
             Content-Type: application/json\r\n\
             Authorization: Bearer {token}\r\n\
             Content-Length: {}\r\n\r\n\
             {body}",
            body.len()
        );
        let add_resp = send_raw_http_with_state(state1, &raw_req, token);
        assert!(add_resp.starts_with("HTTP/1.1 200 OK\r\n"));
        let persisted_after_http =
            std::fs::read_to_string(&dict_path).expect("CUSTOM.DIC created atomically");
        assert!(persisted_after_http.contains("xylophonia"));

        // Daemon instance 2: restart loads Xylophonia, then NDJSON dict.add & dict.remove persist.
        let cfg2 = parse_args(&args).expect("parse args on restart 2");
        let session2 = build_session(&cfg2).expect("build restarted session 2");
        assert!(session2.personal_dict().contains("Xylophonia"));

        let ndjson_input = format!(
            "{}\n{}\n{}\n",
            json!({ "api_version": "1", "id": 1, "method": "v1.dict.add", "params": { "word": "Quuxorama" } }),
            json!({ "api_version": "1", "id": 2, "method": "v1.dict.add", "params": { "word": "TransientTerm" } }),
            json!({ "api_version": "1", "id": 3, "method": "v1.dict.remove", "params": { "word": "TransientTerm" } }),
        );
        let mut reader = Cursor::new(ndjson_input.into_bytes());
        let mut out = Vec::new();
        serve_ndjson_with_session(
            session2,
            &mut reader,
            &mut out,
            None,
            cfg2.dict_file.clone(),
        )
        .expect("ndjson dict persistence succeeds");
        let replies: Vec<Value> = String::from_utf8(out)
            .expect("utf8 ndjson replies")
            .lines()
            .map(|l| serde_json::from_str(l).expect("valid json line"))
            .collect();
        assert_eq!(replies.len(), 3);
        assert_eq!(replies[0]["ok"], true);
        assert_eq!(replies[1]["ok"], true);
        assert_eq!(replies[2]["ok"], true);
        assert_eq!(replies[2]["result"]["removed"], true);

        // Daemon instance 3: fresh restart verifies Xylophonia + Quuxorama survive and TransientTerm stays gone.
        let cfg3 = parse_args(&args).expect("parse args on restart 3");
        let session3 = build_session(&cfg3).expect("build restarted session 3");
        assert!(session3.personal_dict().contains("Xylophonia"));
        assert!(session3.personal_dict().contains("Quuxorama"));
        assert!(!session3.personal_dict().contains("TransientTerm"));

        let state3 = ApiState::new(session3, cfg3.dict_file.clone());
        let dup_resp = send_raw_http_with_state(state3, &raw_req, token);
        assert!(dup_resp.starts_with("HTTP/1.1 200 OK\r\n"));
        let (_, dup_body) = dup_resp.split_once("\r\n\r\n").expect("http separator");
        let dup_parsed: Value = serde_json::from_str(dup_body).expect("valid json");
        assert_eq!(dup_parsed["result"]["added"], false);
        assert_eq!(dup_parsed["result"]["count"], 2);

        let _ = std::fs::remove_dir_all(&root_dir);
    }

    #[test]
    fn parse_args_and_xdg_dict_path_handle_flags_and_defaults() {
        assert_eq!(
            resolve_xdg_dict_path(Some(OsStr::new("/tmp/xdg")), Some(OsStr::new("/home/u"))),
            Some(PathBuf::from("/tmp/xdg/grammarcraft/CUSTOM.DIC"))
        );
        assert_eq!(
            resolve_xdg_dict_path(Some(OsStr::new("")), Some(OsStr::new("/home/u"))),
            Some(PathBuf::from(
                "/home/u/.local/share/grammarcraft/CUSTOM.DIC"
            ))
        );
        assert_eq!(
            resolve_xdg_dict_path(None, Some(OsStr::new("/home/u"))),
            Some(PathBuf::from(
                "/home/u/.local/share/grammarcraft/CUSTOM.DIC"
            ))
        );
        assert_eq!(resolve_xdg_dict_path(None, None), None);

        let no_persist =
            parse_args(&["--stdio".to_owned(), "--no-persist-dict".to_owned()]).expect("valid");
        assert!(no_persist.dict_file.is_none());

        let conflict = parse_args(&[
            "--stdio".to_owned(),
            "--dict-file".to_owned(),
            "/tmp/custom.dic".to_owned(),
            "--no-persist-dict".to_owned(),
        ]);
        assert!(conflict.is_err());

        let empty = parse_args(&[
            "--stdio".to_owned(),
            "--dict-file".to_owned(),
            "  ".to_owned(),
        ]);
        assert!(empty.is_err());
    }

    fn scratch_path(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        std::env::temp_dir().join(format!("gc-api-{tag}-{}-{nanos}", std::process::id()))
    }

    #[test]
    fn style_export_and_import_with_path_are_refused_and_create_no_file() {
        let export_target = scratch_path("export");
        let import_target = scratch_path("import");
        std::fs::write(&import_target, "{}").unwrap();
        let input = format!(
            "{}\n{}\n",
            json!({ "id": 1, "method": "style.export", "params": { "path": export_target } }),
            json!({ "id": 2, "method": "v1.style.import", "params": { "path": import_target } }),
        );
        let mut reader = Cursor::new(input.into_bytes());
        let mut out = Vec::new();
        serve_ndjson_with_session(Session::new(), &mut reader, &mut out, None, None).unwrap();
        let replies: Vec<Value> = String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(replies.len(), 2);
        for reply in &replies {
            assert_eq!(reply["ok"], false);
            assert!(reply["error"].as_str().unwrap().contains("path"));
        }
        assert!(!export_target.exists());
        let _ = std::fs::remove_file(&import_target);
    }

    #[test]
    fn model_quantize_is_not_reachable_over_api() {
        let input = format!("{}\n", json!({ "id": 1, "method": "model.quantize" }));
        let mut reader = Cursor::new(input.into_bytes());
        let mut out = Vec::new();
        serve_ndjson_with_session(Session::new(), &mut reader, &mut out, None, None).unwrap();
        let reply: Value = serde_json::from_str(String::from_utf8(out).unwrap().trim()).unwrap();
        assert_eq!(reply["ok"], false);
        assert!(reply["error"].as_str().unwrap().contains("not allowed"));
    }

    #[test]
    fn http_rejects_duplicate_content_length_and_transfer_encoding_and_bad_utf8() {
        let dup = send_raw_http(
            "POST /v1/check HTTP/1.1\r\nAuthorization: Bearer t\r\nContent-Length: 2\r\nContent-Length: 2\r\n\r\n{}",
            "t",
        );
        assert!(dup.starts_with("HTTP/1.1 400"), "{dup}");
        let te = send_raw_http(
            "POST /v1/check HTTP/1.1\r\nAuthorization: Bearer t\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n",
            "t",
        );
        assert!(te.starts_with("HTTP/1.1 501"), "{te}");

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let state = ApiState::new(Session::new(), None);
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            handle_tcp_client(stream, &state, "t").unwrap();
        });
        let mut client = TcpStream::connect(addr).unwrap();
        client
            .write_all(b"POST /v1/check HTTP/1.1\r\nX-Bad: \xff\xfe\r\n\r\n")
            .unwrap();
        let mut response = String::new();
        client.read_to_string(&mut response).unwrap();
        server.join().unwrap();
        assert!(response.starts_with("HTTP/1.1 400"), "{response}");
    }

    #[test]
    fn http_method_split_across_packets_is_still_sniffed_as_http() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let state = ApiState::new(Session::new(), None);
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            handle_tcp_client(stream, &state, "t").unwrap();
        });
        let mut client = TcpStream::connect(addr).unwrap();
        client.set_nodelay(true).unwrap();
        client.write_all(b"GE").unwrap();
        client.flush().unwrap();
        std::thread::sleep(Duration::from_millis(100));
        client
            .write_all(b"T /v1/health HTTP/1.1\r\nAuthorization: Bearer t\r\n\r\n")
            .unwrap();
        let mut response = String::new();
        client.read_to_string(&mut response).unwrap();
        server.join().unwrap();
        assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    }

    #[test]
    fn sniffing_ndjson_keeps_the_connection_read_timeout() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (stream, _) = listener.accept().unwrap();
        let idle_timeout = Some(Duration::from_secs(30));
        stream.set_read_timeout(idle_timeout).unwrap();
        client.write_all(b"{\"id\":1}\n").unwrap();
        let sniffed = sniff_protocol(&stream, Instant::now() + Duration::from_secs(5)).unwrap();
        assert!(matches!(sniffed, Sniffed::Ndjson));
        assert_eq!(stream.read_timeout().unwrap(), idle_timeout);
    }

    #[test]
    fn short_cli_token_is_rejected() {
        let args: Vec<String> = ["--listen", "127.0.0.1:0", "--token", "short"]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        assert!(parse_args(&args).is_err());
    }
}
