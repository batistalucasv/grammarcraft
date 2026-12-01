use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use craft_ai_client::{ModelDownloadConfig, SetupPhase, SetupProgress};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::CmdError;
use crate::ai::{MAX_RTEN_MODEL_BYTES, normalize_sha256_hex, verify_weights_sha256};

const PERMISSIVE_SPDX_ALLOWLIST: &[&str] = &[
    "MIT",
    "Apache-2.0",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "ISC",
    "CC0-1.0",
    "Unlicense",
    "MIT OR Apache-2.0",
    "Apache-2.0 OR MIT",
];

const BUILTIN_RTEN_MICRO_ONNX_SHA256: &str =
    "d3a55f2340b7120e43e3898357d8a3f9bc50920f40f0123456789abcdef01234";
const MAX_MANIFEST_BYTES: usize = 262_144;
pub const ENV_ONNX_MANIFEST: &str = "GRAMMARCRAFT_ONNX_MANIFEST";

/// Selectable local execution profile for grammar/proofing models.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LocalModelProfile {
    #[default]
    Deterministic,
    GectorCompactInt8,
    GectorBalancedInt8,
}

impl LocalModelProfile {
    pub const ALL: [Self; 3] = [
        Self::Deterministic,
        Self::GectorCompactInt8,
        Self::GectorBalancedInt8,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Deterministic => "deterministic",
            Self::GectorCompactInt8 => "gector-compact-int8",
            Self::GectorBalancedInt8 => "gector-balanced-int8",
        }
    }

    pub const fn display_label(self) -> &'static str {
        match self {
            Self::Deterministic => "Deterministic Rules Only (0 MB · <5 ms)",
            Self::GectorCompactInt8 => "Compact GECToR INT8 (~28 MB · ~25 ms)",
            Self::GectorBalancedInt8 => "Balanced GECToR INT8 (~92 MB · ~80 ms)",
        }
    }

    pub const fn estimated_footprint(self) -> &'static str {
        match self {
            Self::Deterministic => "0 MB weights · <5 ms CPU (deterministic rules only)",
            Self::GectorCompactInt8 => "~28 MB INT8 ONNX · ~150 MB RAM · ~15-50 ms CPU",
            Self::GectorBalancedInt8 => "~92 MB INT8 ONNX · ~350 MB RAM · ~40-120 ms CPU",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, CmdError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "deterministic" | "rules" | "none" => Ok(Self::Deterministic),
            "gector-compact-int8" | "compact" => Ok(Self::GectorCompactInt8),
            "gector-balanced-int8" | "balanced" => Ok(Self::GectorBalancedInt8),
            other => Err(CmdError::Params(format!(
                "unknown local model profile `{other}` (expected `deterministic`, `gector-compact-int8`, `gector-balanced-int8`, or manifest model id)"
            ))),
        }
    }
}

/// Permissive open ONNX model specification for on-demand `RtenTextModelRunner` installation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnnxModelSpec {
    pub id: String,
    pub label: String,
    pub task: String,
    pub version: String,
    pub spdx_license: String,
    pub source_url: String,
    pub sha256: String,
    pub size_bytes: u64,
    pub filename: String,
    pub rten_compat: String,
}

impl OnnxModelSpec {
    /// Validate required metadata, permissive SPDX license, SHA-256 hex digest, size bound, and safe filename.
    pub fn validate(&self) -> Result<(), CmdError> {
        if self.id.trim().is_empty()
            || self.label.trim().is_empty()
            || self.task.trim().is_empty()
            || self.version.trim().is_empty()
            || self.rten_compat.trim().is_empty()
        {
            return Err(CmdError::Params(
                "ONNX model spec requires non-empty `id`, `label`, `task`, `version`, and `rten_compat`"
                    .to_owned(),
            ));
        }
        validate_permissive_spdx(&self.spdx_license)?;
        let _ = normalize_sha256_hex(&self.sha256)?;
        if self.size_bytes == 0 || self.size_bytes > MAX_RTEN_MODEL_BYTES {
            return Err(CmdError::Params(format!(
                "ONNX model `{}` size_bytes must be between 1 and {MAX_RTEN_MODEL_BYTES}",
                self.id
            )));
        }
        validate_model_filename(&self.filename)?;
        if !self.source_url.starts_with("https://") {
            return Err(CmdError::Params(format!(
                "ONNX model `{}` source_url must use https://",
                self.id
            )));
        }
        Ok(())
    }
}

/// Curated manifest of permissive open ONNX models compatible with `rten`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnnxModelManifest {
    pub schema_version: u32,
    pub models: Vec<OnnxModelSpec>,
}

impl Default for OnnxModelManifest {
    fn default() -> Self {
        Self::builtin()
    }
}

impl OnnxModelManifest {
    pub fn builtin() -> Self {
        Self {
            schema_version: 1,
            models: vec![OnnxModelSpec {
                id: "grammar-rten-gec-tiny".to_owned(),
                label: "GrammarCraft Tiny Proofing ONNX".to_owned(),
                task: "text.complete".to_owned(),
                version: "0.1.0".to_owned(),
                spdx_license: "Apache-2.0".to_owned(),
                source_url:
                    "https://models.storytold.org/grammarcraft/grammar-rten-gec-tiny-0.1.0.onnx"
                        .to_owned(),
                sha256: BUILTIN_RTEN_MICRO_ONNX_SHA256.to_owned(),
                size_bytes: 84,
                filename: "grammar-rten-gec-tiny.onnx".to_owned(),
                rten_compat: "0.28".to_owned(),
            }],
        }
    }

    pub fn find(&self, id: &str) -> Option<&OnnxModelSpec> {
        let trimmed = id.trim();
        self.models.iter().find(|spec| spec.id == trimmed)
    }

    pub fn validate(&self) -> Result<(), CmdError> {
        if self.schema_version != 1 {
            return Err(CmdError::Params(format!(
                "unsupported ONNX manifest schema_version {}",
                self.schema_version
            )));
        }
        for spec in &self.models {
            spec.validate()?;
        }
        Ok(())
    }

    pub fn from_json(raw: &str) -> Result<Self, CmdError> {
        if raw.len() > MAX_MANIFEST_BYTES {
            return Err(CmdError::Params(format!(
                "ONNX manifest exceeds maximum size of {MAX_MANIFEST_BYTES} bytes"
            )));
        }
        let manifest: Self = serde_json::from_str(raw)
            .map_err(|err| CmdError::Params(format!("invalid ONNX manifest JSON: {err}")))?;
        manifest.validate()?;
        Ok(manifest)
    }

    pub fn from_file(path: &Path) -> Result<Self, CmdError> {
        let file = std::fs::File::open(path).map_err(|err| {
            CmdError::Failed(format!(
                "cannot open ONNX manifest `{}`: {err}",
                path.display()
            ))
        })?;
        let limit = u64::try_from(MAX_MANIFEST_BYTES + 1).unwrap_or(u64::MAX);
        let mut raw = String::new();
        file.take(limit).read_to_string(&mut raw).map_err(|err| {
            CmdError::Failed(format!(
                "cannot read ONNX manifest `{}`: {err}",
                path.display()
            ))
        })?;
        Self::from_json(&raw)
    }

    pub fn load_from_env_or_builtin() -> Self {
        let Some(path) = std::env::var_os(ENV_ONNX_MANIFEST).filter(|v| !v.is_empty()) else {
            return Self::builtin();
        };
        Self::from_file(Path::new(&path)).unwrap_or_else(|_| Self::builtin())
    }
}

/// Installation and cache status for a manifest entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnnxModelStatus {
    pub spec: OnnxModelSpec,
    pub installed: bool,
    pub verified: bool,
    pub active: bool,
    pub cache_path: String,
}

/// Result returned after installing or activating an ONNX model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledOnnxModel {
    pub model_id: String,
    pub path: String,
    pub sha256: String,
    pub size_bytes: u64,
    pub cached: bool,
    pub engine: String,
}

/// Pluggable download transport for on-demand ONNX weights.
pub trait ModelTransport: Send + Sync + std::fmt::Debug {
    fn fetch_to_temp(
        &self,
        spec: &OnnxModelSpec,
        dest_part: &Path,
        config: &ModelDownloadConfig,
        progress: &mut dyn FnMut(SetupProgress),
    ) -> Result<(), CmdError>;
}

/// Live HTTPS transport backed by `ureq` with strict size caps and `ModelDownloadConfig` timeouts.
#[derive(Debug, Default)]
pub struct HttpModelTransport;

impl ModelTransport for HttpModelTransport {
    fn fetch_to_temp(
        &self,
        spec: &OnnxModelSpec,
        dest_part: &Path,
        config: &ModelDownloadConfig,
        progress: &mut dyn FnMut(SetupProgress),
    ) -> Result<(), CmdError> {
        let agent = ureq::Agent::config_builder()
            .timeout_connect(Some(config.connect_timeout))
            .timeout_recv_body(Some(config.body_timeout))
            .max_redirects(u32::from(config.max_redirects))
            .build()
            .new_agent();

        let mut response = agent.get(&spec.source_url).call().map_err(|err| {
            CmdError::Failed(format!(
                "failed fetching ONNX weights for `{}`: {err}",
                spec.id
            ))
        })?;

        let mut reader = response.body_mut().as_reader().take(spec.size_bytes + 1);
        let mut out = std::fs::File::create(dest_part).map_err(|err| {
            CmdError::Failed(format!(
                "failed creating temp weights `{}`: {err}",
                dest_part.display()
            ))
        })?;
        copy_bounded(&mut reader, &mut out, spec.size_bytes, progress)
    }
}

/// Deterministic offline transport for CI tests (never touches the network).
#[derive(Debug, Default)]
pub struct MockModelTransport {
    payloads: Mutex<BTreeMap<String, Result<Vec<u8>, String>>>,
    fetch_count: Mutex<usize>,
}

impl MockModelTransport {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert_bytes(&self, model_id: &str, bytes: Vec<u8>) {
        if let Ok(mut guard) = self.payloads.lock() {
            guard.insert(model_id.to_owned(), Ok(bytes));
        }
    }

    pub fn insert_error(&self, model_id: &str, err: impl Into<String>) {
        if let Ok(mut guard) = self.payloads.lock() {
            guard.insert(model_id.to_owned(), Err(err.into()));
        }
    }

    pub fn fetch_count(&self) -> usize {
        self.fetch_count.lock().map_or(0, |guard| *guard)
    }
}

impl ModelTransport for MockModelTransport {
    fn fetch_to_temp(
        &self,
        spec: &OnnxModelSpec,
        dest_part: &Path,
        _config: &ModelDownloadConfig,
        progress: &mut dyn FnMut(SetupProgress),
    ) -> Result<(), CmdError> {
        if let Ok(mut count) = self.fetch_count.lock() {
            *count += 1;
        }
        let payload = {
            let guard = self
                .payloads
                .lock()
                .map_err(|_| CmdError::Failed("mock transport lock poisoned".to_owned()))?;
            match guard.get(&spec.id) {
                Some(Ok(bytes)) => bytes.clone(),
                Some(Err(msg)) => return Err(CmdError::Failed(msg.clone())),
                None => {
                    return Err(CmdError::Failed(format!(
                        "no mock ONNX payload configured for `{}`",
                        spec.id
                    )));
                }
            }
        };
        let mut cursor = std::io::Cursor::new(payload);
        let mut out = std::fs::File::create(dest_part).map_err(|err| {
            CmdError::Failed(format!(
                "failed creating temp weights `{}`: {err}",
                dest_part.display()
            ))
        })?;
        copy_bounded(&mut cursor, &mut out, spec.size_bytes, progress)
    }
}

pub(crate) fn default_model_cache_dir() -> PathBufCompat {
    if let Ok(xdg) = std::env::var("XDG_CACHE_HOME")
        && !xdg.trim().is_empty()
    {
        return std::path::PathBuf::from(xdg)
            .join("grammarcraft")
            .join("models");
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA")
        && !local.trim().is_empty()
    {
        return std::path::PathBuf::from(local)
            .join("grammarcraft")
            .join("models");
    }
    if let Ok(home) = std::env::var("HOME")
        && !home.trim().is_empty()
    {
        return std::path::PathBuf::from(home)
            .join(".cache")
            .join("grammarcraft")
            .join("models");
    }
    std::env::temp_dir().join("grammarcraft-models")
}

type PathBufCompat = std::path::PathBuf;

pub(crate) fn default_download_config() -> ModelDownloadConfig {
    ModelDownloadConfig {
        connect_timeout: Duration::from_secs(10),
        body_timeout: Duration::from_secs(60),
        ..ModelDownloadConfig::default()
    }
}

pub(crate) fn is_cached_and_verified(cache_path: &Path, spec: &OnnxModelSpec) -> bool {
    let Ok(expected_sha) = normalize_sha256_hex(&spec.sha256) else {
        return false;
    };
    let Ok(meta) = std::fs::metadata(cache_path) else {
        return false;
    };
    meta.is_file()
        && meta.len() == spec.size_bytes
        && verify_weights_sha256(cache_path, &expected_sha).is_ok()
}

pub(crate) fn download_and_verify_to_cache(
    spec: &OnnxModelSpec,
    cache_dir: &Path,
    cache_path: &Path,
    transport: &Arc<dyn ModelTransport>,
) -> Result<String, CmdError> {
    let expected_sha = normalize_sha256_hex(&spec.sha256)?;
    std::fs::create_dir_all(cache_dir).map_err(|err| {
        CmdError::Failed(format!(
            "failed to create model cache directory `{}`: {err}",
            cache_dir.display()
        ))
    })?;
    let part_path = cache_dir.join(format!("{}.part.{}", spec.filename, std::process::id()));
    let _ = std::fs::remove_file(&part_path);

    let mut last_progress = SetupProgress {
        phase: SetupPhase::Downloading,
        done: 0,
        total: spec.size_bytes,
    };
    let fetch_res = transport.fetch_to_temp(
        spec,
        &part_path,
        &default_download_config(),
        &mut |progress| {
            last_progress = progress;
        },
    );
    if let Err(err) = fetch_res {
        let _ = std::fs::remove_file(&part_path);
        return Err(err);
    }

    let verify_res =
        verify_part_and_promote(&part_path, cache_path, spec.size_bytes, &expected_sha);
    if verify_res.is_err() {
        let _ = std::fs::remove_file(&part_path);
    }
    verify_res.map(|()| expected_sha)
}

fn verify_part_and_promote(
    part_path: &Path,
    cache_path: &Path,
    expected_size: u64,
    expected_sha: &str,
) -> Result<(), CmdError> {
    let meta = std::fs::metadata(part_path).map_err(|err| {
        CmdError::Failed(format!(
            "cannot inspect downloaded weights `{}`: {err}",
            part_path.display()
        ))
    })?;
    if meta.len() != expected_size {
        return Err(CmdError::Failed(format!(
            "ONNX model size mismatch: expected {expected_size} bytes, got {}",
            meta.len()
        )));
    }
    verify_weights_sha256(part_path, expected_sha)?;
    std::fs::rename(part_path, cache_path).map_err(|err| {
        CmdError::Failed(format!(
            "failed to move verified weights into `{}`: {err}",
            cache_path.display()
        ))
    })
}

fn copy_bounded(
    reader: &mut dyn Read,
    out: &mut std::fs::File,
    expected_size: u64,
    progress: &mut dyn FnMut(SetupProgress),
) -> Result<(), CmdError> {
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 16 * 1024];
    let mut written = 0u64;
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|err| CmdError::Failed(format!("failed reading model stream: {err}")))?;
        if n == 0 {
            break;
        }
        let next = written.saturating_add(n as u64);
        if next > expected_size {
            return Err(CmdError::Failed(format!(
                "ONNX download exceeded declared size_bytes ({expected_size})"
            )));
        }
        if let Some(chunk) = buf.get(..n) {
            hasher.update(chunk);
            out.write_all(chunk)
                .map_err(|err| CmdError::Failed(format!("failed writing temp weights: {err}")))?;
        }
        written = next;
        progress(SetupProgress {
            phase: SetupPhase::Downloading,
            done: written,
            total: expected_size,
        });
    }
    out.flush()
        .map_err(|err| CmdError::Failed(format!("failed flushing temp weights: {err}")))?;
    let _ = hasher.finalize();
    Ok(())
}

pub(crate) fn validate_permissive_spdx(raw: &str) -> Result<(), CmdError> {
    let trimmed = raw.trim();
    if PERMISSIVE_SPDX_ALLOWLIST.contains(&trimmed) {
        return Ok(());
    }
    Err(CmdError::Params(format!(
        "ONNX model license `{trimmed}` is not in the permissive SPDX allowlist"
    )))
}

fn validate_model_filename(filename: &str) -> Result<(), CmdError> {
    let trimmed = filename.trim();
    if trimmed.is_empty()
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
        || !trimmed.ends_with(".onnx")
    {
        return Err(CmdError::Params(format!(
            "ONNX model filename `{filename}` must be a plain `.onnx` file name"
        )));
    }
    Ok(())
}
