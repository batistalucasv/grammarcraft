//! Pure-Rust loopback TCP client for WordCraft's `--control` JSON-lines channel.
//!
//! Connects exclusively to `127.0.0.1:<port>` using [`OS_COMMAND_TIMEOUT`],
//! authenticates once per connection using a bounded token (`<= 4 KiB`), and
//! queries/replaces the active WordCraft selection without `unsafe` or panics.

use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use grammarcraft_core::MAX_DOCUMENT_BYTES;
use serde_json::{Value, json};

use crate::os_bridge::{
    AnchorRect, OS_COMMAND_TIMEOUT, OsOverlayCapabilities, OsSelection, OsTextBridge,
};

const WORDCRAFT_CONTROL_IP: Ipv4Addr = Ipv4Addr::LOCALHOST;
const MAX_TOKEN_FILE_BYTES: u64 = 4096;
const MAX_REPLY_LINE_BYTES: usize = MAX_DOCUMENT_BYTES.saturating_add(65_536);

#[derive(Debug, Clone)]
struct ControlEndpoint {
    port: u16,
    token: String,
}

/// Pure-Rust bridge to a running WordCraft instance started with `--control`.
#[derive(Debug, Clone, Default)]
pub struct WordCraftControlBridge {
    port: Option<u16>,
    token_override: Option<String>,
}

impl WordCraftControlBridge {
    /// Creates a bridge that discovers WordCraft's port and token from the
    /// environment or WordCraft's settings directory.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a bridge targeting an explicit local WordCraft control port and
    /// optional explicit token.
    pub fn with_port(port: u16, token: Option<String>) -> Self {
        Self {
            port: (port >= 1).then_some(port),
            token_override: token.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty()),
        }
    }

    /// Returns `true` when `WORDCRAFT_CONTROL_PORT` is set or at least one
    /// `control-key.local-<port>` file exists in WordCraft's settings directory.
    pub fn is_active_hint() -> bool {
        if non_empty_env("WORDCRAFT_CONTROL_PORT").is_some() {
            return true;
        }
        wordcraft_settings_dir().is_some_and(|dir| !discover_key_files(&dir).is_empty())
    }

    /// Queries WordCraft's active window (`ui.inspect`) and selection
    /// (`document.inspect`, falling back to `engine.execute` `edit.copy`).
    pub fn capture_from_wordcraft(&self) -> Result<Option<OsSelection>, String> {
        let mut conn = self.connect_first()?;
        capture_on_connection(&mut conn)
    }

    /// Replaces the active selection (or inserts at caret) in WordCraft via
    /// `engine.execute` (`text.insert` with `raw: true`).
    pub fn replace_in_wordcraft(&self, text: &str) -> Result<(), String> {
        if text.len() > MAX_DOCUMENT_BYTES {
            return Err(format!(
                "replacement text exceeds maximum size of {MAX_DOCUMENT_BYTES} bytes"
            ));
        }
        let mut conn = self.connect_first()?;
        let _ = conn.call(
            "engine.execute",
            json!({
                "command": "text.insert",
                "params": {
                    "text": text,
                    "raw": true,
                }
            }),
        )?;
        Ok(())
    }

    fn connect_first(&self) -> Result<ControlConnection, String> {
        let endpoints = self.discover_endpoints()?;
        if endpoints.is_empty() {
            return Err("no active WordCraft --control port or control-key file found".to_owned());
        }
        let mut last_err = None;
        for endpoint in endpoints {
            match ControlConnection::connect_and_auth(endpoint.port, &endpoint.token) {
                Ok(conn) => return Ok(conn),
                Err(err) => last_err = Some(err),
            }
        }
        Err(last_err
            .unwrap_or_else(|| "failed to connect to any WordCraft control endpoint".to_owned()))
    }

    fn discover_endpoints(&self) -> Result<Vec<ControlEndpoint>, String> {
        let settings = wordcraft_settings_dir();
        if let Some(port) = self.port {
            let token = self.resolve_token_for_port(port, settings.as_deref())?;
            return Ok(vec![ControlEndpoint { port, token }]);
        }

        if let Some(raw_port) = non_empty_env("WORDCRAFT_CONTROL_PORT") {
            let port = parse_valid_port(&raw_port).ok_or_else(|| {
                format!("invalid WORDCRAFT_CONTROL_PORT `{raw_port}`: expected 1..=65535")
            })?;
            let token = self.resolve_token_for_port(port, settings.as_deref())?;
            return Ok(vec![ControlEndpoint { port, token }]);
        }

        let Some(dir) = settings else {
            return Ok(Vec::new());
        };
        let key_files = discover_key_files(&dir);
        let env_token = env_control_token()?;
        let mut endpoints = Vec::new();
        let mut last_err = None;
        for (port, path, _) in key_files {
            if let Some(token) = self.token_override.as_ref().or(env_token.as_ref()) {
                endpoints.push(ControlEndpoint {
                    port,
                    token: token.clone(),
                });
                continue;
            }
            match read_token_file(&path) {
                Ok(token) => endpoints.push(ControlEndpoint { port, token }),
                Err(err) => last_err = Some(err),
            }
        }
        if endpoints.is_empty()
            && let Some(err) = last_err
        {
            return Err(err);
        }
        Ok(endpoints)
    }

    fn resolve_token_for_port(&self, port: u16, settings: Option<&Path>) -> Result<String, String> {
        if let Some(token) = &self.token_override {
            validate_token(token, "explicit token")?;
            return Ok(token.clone());
        }
        if let Some(token) = env_control_token()? {
            return Ok(token);
        }
        if let Some(token_path) = non_empty_env_path("WORDCRAFT_CONTROL_TOKEN_FILE") {
            return read_token_file(&token_path);
        }
        let Some(dir) = settings else {
            return Err("cannot locate WordCraft settings directory for control token".to_owned());
        };
        let local_path = dir.join(format!("control-key.local-{port}"));
        if local_path.is_file() {
            return read_token_file(&local_path);
        }
        if let Some(flatpak_path) = flatpak_instance_key_path(dir)
            && flatpak_path.is_file()
        {
            return read_token_file(&flatpak_path);
        }
        Err(format!(
            "no WordCraft control token found (checked WORDCRAFT_CONTROL_TOKEN and {})",
            local_path.display()
        ))
    }
}

impl OsTextBridge for WordCraftControlBridge {
    fn adapter_name(&self) -> &'static str {
        "wordcraft-control"
    }

    fn capabilities(&self) -> OsOverlayCapabilities {
        OsOverlayCapabilities {
            read_selection: true,
            replace_selection: true,
            anchor_rect: true,
        }
    }

    fn capture_selection(&self) -> Result<Option<OsSelection>, String> {
        self.capture_from_wordcraft()
    }

    fn replace_selection(&self, text: &str) -> Result<(), String> {
        self.replace_in_wordcraft(text)
    }
}

struct ControlConnection {
    reader: BufReader<TcpStream>,
    writer: TcpStream,
    next_id: u64,
}

impl ControlConnection {
    fn connect_and_auth(port: u16, token: &str) -> Result<Self, String> {
        let addr = SocketAddr::from((WORDCRAFT_CONTROL_IP, port));
        let stream = TcpStream::connect_timeout(&addr, OS_COMMAND_TIMEOUT)
            .map_err(|err| format!("failed to connect to WordCraft control at {addr}: {err}"))?;
        stream
            .set_read_timeout(Some(OS_COMMAND_TIMEOUT))
            .map_err(|err| format!("failed to set read timeout for {addr}: {err}"))?;
        stream
            .set_write_timeout(Some(OS_COMMAND_TIMEOUT))
            .map_err(|err| format!("failed to set write timeout for {addr}: {err}"))?;
        let reader_stream = stream
            .try_clone()
            .map_err(|err| format!("failed to clone socket for {addr}: {err}"))?;

        let mut conn = Self {
            reader: BufReader::new(reader_stream),
            writer: stream,
            next_id: 1,
        };
        let auth = conn.call("auth", json!({ "token": token }))?;
        if auth.get("authenticated").and_then(Value::as_bool) != Some(true) {
            return Err("WordCraft control authentication was not confirmed".to_owned());
        }
        Ok(conn)
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        let mut payload = serde_json::to_string(&json!({
            "id": id,
            "method": method,
            "params": params,
        }))
        .map_err(|err| format!("failed to serialize WordCraft request `{method}`: {err}"))?;
        payload.push('\n');

        self.writer
            .write_all(payload.as_bytes())
            .and_then(|()| self.writer.flush())
            .map_err(|err| format!("failed writing WordCraft request `{method}`: {err}"))?;

        let raw_line = read_bounded_line(&mut self.reader, MAX_REPLY_LINE_BYTES)?;
        let reply: Value = serde_json::from_slice(&raw_line)
            .map_err(|err| format!("invalid JSON reply for `{method}`: {err}"))?;
        if let Some(reply_id) = reply.get("id").and_then(Value::as_u64)
            && reply_id != id
        {
            return Err(format!(
                "mismatched reply id from WordCraft control: expected {id}, got {reply_id}"
            ));
        }
        if reply.get("ok").and_then(Value::as_bool) == Some(true) {
            Ok(reply.get("result").cloned().unwrap_or(Value::Null))
        } else {
            let msg = reply
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("unknown WordCraft control error");
            Err(format!("WordCraft control `{method}` failed: {msg}"))
        }
    }
}

fn capture_on_connection(conn: &mut ControlConnection) -> Result<Option<OsSelection>, String> {
    let ui = conn.call("ui.inspect", json!({}))?;
    let anchor = parse_caret_anchor(&ui);
    let has_open_docs = ui
        .get("documents")
        .and_then(Value::as_array)
        .is_none_or(|docs| !docs.is_empty());
    if !has_open_docs {
        return Ok(None);
    }

    if let Ok(doc) = conn.call("document.inspect", json!({ "text": false }))
        && let Some(sel_text) = doc
            .get("selection")
            .and_then(|s| s.get("text"))
            .and_then(Value::as_str)
        && !sel_text.trim().is_empty()
    {
        return bounded_selection(sel_text, anchor);
    }

    match conn.call(
        "engine.execute",
        json!({ "command": "edit.copy", "params": {} }),
    ) {
        Ok(copied) => {
            if let Some(text) = copied.get("text").and_then(Value::as_str)
                && !text.trim().is_empty()
            {
                return bounded_selection(text, anchor);
            }
            Ok(None)
        }
        Err(err) if is_empty_selection_error(&err) => Ok(None),
        Err(err) => Err(err),
    }
}

fn bounded_selection(
    text: &str,
    anchor: Option<AnchorRect>,
) -> Result<Option<OsSelection>, String> {
    if text.len() > MAX_DOCUMENT_BYTES {
        return Err(format!(
            "WordCraft selection exceeds maximum size of {MAX_DOCUMENT_BYTES} bytes"
        ));
    }
    Ok(Some(OsSelection {
        text: text.to_owned(),
        anchor,
        app_name: Some("WordCraft".to_owned()),
    }))
}

fn is_empty_selection_error(err: &str) -> bool {
    err.contains("nothing is selected") || err.contains("no document is open")
}

fn parse_caret_anchor(ui: &Value) -> Option<AnchorRect> {
    let caret = ui.get("caret")?.as_object()?;
    let x = caret.get("x").and_then(Value::as_f64)?;
    let y = caret.get("y").and_then(Value::as_f64)?;
    let h = caret.get("h").and_then(Value::as_f64)?;
    if !x.is_finite() || !y.is_finite() || !h.is_finite() || h < 0.0 {
        return None;
    }
    Some(AnchorRect {
        x: x as f32,
        y: y as f32,
        width: 1.0,
        height: (h as f32).max(1.0),
    })
}

fn read_bounded_line(
    reader: &mut BufReader<TcpStream>,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    let limit = u64::try_from(max_bytes)
        .map_err(|_| "reply byte limit exceeds u64".to_owned())?
        .saturating_add(1);
    let mut buf = Vec::new();
    reader
        .take(limit)
        .read_until(b'\n', &mut buf)
        .map_err(|err| format!("failed reading WordCraft control reply: {err}"))?;
    if buf.is_empty() {
        return Err("WordCraft control server closed connection".to_owned());
    }
    if buf.len() > max_bytes {
        return Err(format!(
            "WordCraft control reply exceeded maximum size of {max_bytes} bytes"
        ));
    }
    Ok(buf)
}

fn non_empty_env(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
}

fn non_empty_env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn env_control_token() -> Result<Option<String>, String> {
    let Some(token) = non_empty_env("WORDCRAFT_CONTROL_TOKEN") else {
        return Ok(None);
    };
    validate_token(&token, "WORDCRAFT_CONTROL_TOKEN")?;
    Ok(Some(token))
}

fn validate_token(token: &str, source: &str) -> Result<(), String> {
    if token.len() as u64 > MAX_TOKEN_FILE_BYTES {
        return Err(format!(
            "{source} exceeds maximum length of {MAX_TOKEN_FILE_BYTES} bytes"
        ));
    }
    if token.is_empty() || token.chars().any(char::is_control) {
        return Err(format!("{source} is empty or contains control characters"));
    }
    Ok(())
}

fn read_token_file(path: &Path) -> Result<String, String> {
    let file = File::open(path).map_err(|err| {
        format!(
            "failed to open WordCraft control token file {}: {err}",
            path.display()
        )
    })?;
    let mut buf = Vec::new();
    file.take(MAX_TOKEN_FILE_BYTES.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|err| {
            format!(
                "failed to read WordCraft control token file {}: {err}",
                path.display()
            )
        })?;
    if buf.len() as u64 > MAX_TOKEN_FILE_BYTES {
        return Err(format!(
            "WordCraft control token file {} exceeds {MAX_TOKEN_FILE_BYTES} bytes",
            path.display()
        ));
    }
    let raw = String::from_utf8(buf).map_err(|err| {
        format!(
            "WordCraft control token file {} is not valid UTF-8: {err}",
            path.display()
        )
    })?;
    let token = raw.trim().to_owned();
    validate_token(&token, &path.display().to_string())?;
    Ok(token)
}

fn parse_valid_port(raw: &str) -> Option<u16> {
    raw.trim().parse::<u16>().ok().filter(|&port| port >= 1)
}

fn wordcraft_settings_dir() -> Option<PathBuf> {
    if let Some(dir) = non_empty_env_path("WORDCRAFT_PROFILE_DIR") {
        return Some(dir);
    }
    if cfg!(target_os = "macos") {
        return non_empty_env_path("HOME")
            .map(|home| home.join("Library/Application Support/WordCraft"));
    }
    if cfg!(target_os = "windows") {
        return non_empty_env_path("APPDATA").map(|appdata| appdata.join("WordCraft"));
    }
    non_empty_env_path("XDG_CONFIG_HOME")
        .or_else(|| non_empty_env_path("HOME").map(|home| home.join(".config")))
        .map(|cfg| cfg.join("wordcraft"))
}

fn flatpak_instance_key_path(settings: &Path) -> Option<PathBuf> {
    let file = File::open("/.flatpak-info").ok()?;
    let mut buf = Vec::new();
    file.take(MAX_TOKEN_FILE_BYTES).read_to_end(&mut buf).ok()?;
    let info = String::from_utf8(buf).ok()?;
    let id = info
        .lines()
        .find_map(|line| line.strip_prefix("instance-id="))?
        .trim();
    if id.is_empty()
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return None;
    }
    Some(settings.join(format!("control-key.{id}")))
}

fn discover_key_files(settings: &Path) -> Vec<(u16, PathBuf, SystemTime)> {
    let Ok(entries) = std::fs::read_dir(settings) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(port_str) = name.strip_prefix("control-key.local-") else {
            continue;
        };
        let Some(port) = parse_valid_port(port_str) else {
            continue;
        };
        let modified = entry
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        found.push((port, path, modified));
    }
    found.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
    found
}
