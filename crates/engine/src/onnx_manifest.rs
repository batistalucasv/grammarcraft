use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use craft_ai_client::{ModelDownloadConfig, SetupPhase, SetupProgress};
use serde::{Deserialize, Serialize};

use crate::CmdError;
use crate::ai::{MAX_RTEN_MODEL_BYTES, normalize_sha256_hex, verify_weights_sha256};

pub const MAX_ONNX_MODEL_BYTES: u64 = MAX_RTEN_MODEL_BYTES;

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

/// Wall-clock ceiling for one file download, regardless of how slowly bytes trickle in.
const DOWNLOAD_GLOBAL_TIMEOUT: Duration = Duration::from_secs(30 * 60);
static PART_COUNTER: AtomicU64 = AtomicU64::new(0);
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

/// Single file entry within a multi-file ONNX specialist bundle (e.g. `gector_meta.json`,
/// `vocab.txt`, and `*-int8.onnx`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnnxBundleFile {
    pub filename: String,
    pub url: String,
    pub sha256: String,
    pub size_bytes: u64,
}

impl OnnxBundleFile {
    /// Validate safe filename, HTTPS URL, 64-char hex SHA-256, and bounded byte size.
    pub fn validate(&self, model_id: &str) -> Result<(), CmdError> {
        validate_safe_segment(&self.filename, "ONNX bundle filename")?;
        if !self.url.starts_with("https://") || self.url.len() <= "https://".len() {
            return Err(CmdError::Params(format!(
                "ONNX bundle file `{}` for `{model_id}` url must use https://",
                self.filename
            )));
        }
        let _ = normalize_sha256_hex(&self.sha256)?;
        if self.size_bytes == 0 || self.size_bytes > MAX_ONNX_MODEL_BYTES {
            return Err(CmdError::Params(format!(
                "ONNX bundle file `{}` for `{model_id}` size_bytes must be between 1 and {MAX_ONNX_MODEL_BYTES}",
                self.filename
            )));
        }
        Ok(())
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
    #[serde(default)]
    pub bundle_files: Vec<OnnxBundleFile>,
    #[serde(default)]
    pub slot: Option<String>,
}

impl OnnxModelSpec {
    /// Returns `true` when this entry describes a multi-file specialist bundle.
    pub fn is_bundle(&self) -> bool {
        !self.bundle_files.is_empty()
    }

    /// Total declared byte size across either the single ONNX file or all bundle files.
    pub fn total_size_bytes(&self) -> u64 {
        if self.bundle_files.is_empty() {
            self.size_bytes
        } else {
            self.bundle_files
                .iter()
                .fold(0u64, |acc, file| acc.saturating_add(file.size_bytes))
        }
    }

    /// Validate required metadata, permissive SPDX license, SHA-256 hex digest, size bound,
    /// safe filename, optional slot, and any multi-file bundle entries.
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
        validate_safe_segment(&self.id, "ONNX model id")?;
        validate_permissive_spdx(&self.spdx_license)?;
        let _ = normalize_sha256_hex(&self.sha256)?;
        if self.size_bytes == 0 || self.size_bytes > MAX_ONNX_MODEL_BYTES {
            return Err(CmdError::Params(format!(
                "ONNX model `{}` size_bytes must be between 1 and {MAX_ONNX_MODEL_BYTES}",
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
        validate_bundle_files(&self.id, &self.bundle_files)?;
        if let Some(slot) = &self.slot {
            validate_safe_segment(slot, "ONNX model slot")?;
        }
        Ok(())
    }
}

fn validate_bundle_files(model_id: &str, files: &[OnnxBundleFile]) -> Result<(), CmdError> {
    let mut seen = BTreeSet::new();
    for file in files {
        file.validate(model_id)?;
        if !seen.insert(file.filename.as_str()) {
            return Err(CmdError::Params(format!(
                "ONNX model `{model_id}` has duplicate bundle filename `{}`",
                file.filename
            )));
        }
    }
    Ok(())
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
            models: vec![
                builtin_gector_pt_br_v5_distill_spec(),
                builtin_gector_pt_br_v5_fast_6l_spec(),
                builtin_gector_en_us_spec(),
            ],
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
    pub verified: bool,
    #[serde(default)]
    pub installed_files: Vec<String>,
    #[serde(default)]
    pub slot: Option<String>,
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

    fn fetch_bundle_file_to_temp(
        &self,
        spec: &OnnxModelSpec,
        file: &OnnxBundleFile,
        dest_part: &Path,
        config: &ModelDownloadConfig,
        progress: &mut dyn FnMut(SetupProgress),
    ) -> Result<(), CmdError> {
        let mut file_spec = spec.clone();
        file_spec.source_url = file.url.clone();
        file_spec.sha256 = file.sha256.clone();
        file_spec.size_bytes = file.size_bytes;
        file_spec.filename = file.filename.clone();
        self.fetch_to_temp(&file_spec, dest_part, config, progress)
    }
}

/// Live HTTPS transport backed by `ureq` with strict size caps and `ModelDownloadConfig` timeouts.
#[derive(Debug, Default)]
pub struct HttpModelTransport;

impl HttpModelTransport {
    fn fetch_url_to_temp(
        url: &str,
        label: &str,
        expected_size: u64,
        dest_part: &Path,
        config: &ModelDownloadConfig,
        progress: &mut dyn FnMut(SetupProgress),
    ) -> Result<(), CmdError> {
        let agent = ureq::Agent::config_builder()
            .timeout_connect(Some(config.connect_timeout))
            .timeout_recv_body(Some(config.body_timeout))
            .max_redirects(u32::from(config.max_redirects))
            .https_only(true)
            .timeout_global(Some(DOWNLOAD_GLOBAL_TIMEOUT))
            .build()
            .new_agent();

        let mut response = agent.get(url).call().map_err(|err| {
            CmdError::Failed(format!("failed fetching ONNX weights for `{label}`: {err}"))
        })?;

        let mut reader = response
            .body_mut()
            .as_reader()
            .take(expected_size.saturating_add(1));
        let mut out = create_part_file(dest_part).map_err(|err| {
            CmdError::Failed(format!(
                "failed creating temp weights `{}`: {err}",
                dest_part.display()
            ))
        })?;
        copy_bounded(&mut reader, &mut out, expected_size, progress)
    }
}

impl ModelTransport for HttpModelTransport {
    fn fetch_to_temp(
        &self,
        spec: &OnnxModelSpec,
        dest_part: &Path,
        config: &ModelDownloadConfig,
        progress: &mut dyn FnMut(SetupProgress),
    ) -> Result<(), CmdError> {
        Self::fetch_url_to_temp(
            &spec.source_url,
            &spec.id,
            spec.size_bytes,
            dest_part,
            config,
            progress,
        )
    }

    fn fetch_bundle_file_to_temp(
        &self,
        spec: &OnnxModelSpec,
        file: &OnnxBundleFile,
        dest_part: &Path,
        config: &ModelDownloadConfig,
        progress: &mut dyn FnMut(SetupProgress),
    ) -> Result<(), CmdError> {
        let label = format!("{}/{}", spec.id, file.filename);
        Self::fetch_url_to_temp(
            &file.url,
            &label,
            file.size_bytes,
            dest_part,
            config,
            progress,
        )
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

    pub fn insert_bundle_file_bytes(&self, model_id: &str, filename: &str, bytes: Vec<u8>) {
        self.insert_bytes(&format!("{model_id}/{filename}"), bytes);
    }

    pub fn insert_bundle_file_error(&self, model_id: &str, filename: &str, err: impl Into<String>) {
        self.insert_error(&format!("{model_id}/{filename}"), err);
    }

    pub fn fetch_count(&self) -> usize {
        self.fetch_count.lock().map_or(0, |guard| *guard)
    }

    fn write_mock_payload(
        &self,
        keys: &[&str],
        label: &str,
        expected_size: u64,
        dest_part: &Path,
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
            let found = keys.iter().find_map(|key| guard.get(*key));
            match found {
                Some(Ok(bytes)) => bytes.clone(),
                Some(Err(msg)) => return Err(CmdError::Failed(msg.clone())),
                None => {
                    return Err(CmdError::Failed(format!(
                        "no mock ONNX payload configured for `{label}`"
                    )));
                }
            }
        };
        let mut cursor = std::io::Cursor::new(payload);
        let mut out = create_part_file(dest_part).map_err(|err| {
            CmdError::Failed(format!(
                "failed creating temp weights `{}`: {err}",
                dest_part.display()
            ))
        })?;
        copy_bounded(&mut cursor, &mut out, expected_size, progress)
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
        self.write_mock_payload(
            &[spec.id.as_str()],
            &spec.id,
            spec.size_bytes,
            dest_part,
            progress,
        )
    }

    fn fetch_bundle_file_to_temp(
        &self,
        spec: &OnnxModelSpec,
        file: &OnnxBundleFile,
        dest_part: &Path,
        _config: &ModelDownloadConfig,
        progress: &mut dyn FnMut(SetupProgress),
    ) -> Result<(), CmdError> {
        let composite = format!("{}/{}", spec.id, file.filename);
        self.write_mock_payload(
            &[
                composite.as_str(),
                file.url.as_str(),
                file.filename.as_str(),
            ],
            &composite,
            file.size_bytes,
            dest_part,
            progress,
        )
    }
}

pub(crate) fn default_model_cache_dir() -> PathBuf {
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

pub(crate) fn default_download_config() -> ModelDownloadConfig {
    ModelDownloadConfig {
        connect_timeout: Duration::from_secs(10),
        body_timeout: Duration::from_secs(60),
        ..ModelDownloadConfig::default()
    }
}

pub(crate) fn is_file_cached_and_verified(
    path: &Path,
    expected_size: u64,
    expected_sha256: &str,
) -> bool {
    let Ok(expected_sha) = normalize_sha256_hex(expected_sha256) else {
        return false;
    };
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    meta.is_file()
        && meta.len() == expected_size
        && verify_weights_sha256(path, &expected_sha).is_ok()
}

pub(crate) fn is_cached_and_verified(cache_path: &Path, spec: &OnnxModelSpec) -> bool {
    is_file_cached_and_verified(cache_path, spec.size_bytes, &spec.sha256)
}

pub(crate) fn is_bundle_cached_and_verified(bundle_dir: &Path, spec: &OnnxModelSpec) -> bool {
    !spec.bundle_files.is_empty()
        && spec.bundle_files.iter().all(|file| {
            is_file_cached_and_verified(
                &bundle_dir.join(&file.filename),
                file.size_bytes,
                &file.sha256,
            )
        })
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
    let part_path = unique_part_path(cache_dir, &spec.filename);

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

pub(crate) fn download_and_verify_bundle_to_cache(
    spec: &OnnxModelSpec,
    bundle_dir: &Path,
    transport: &Arc<dyn ModelTransport>,
) -> Result<(), CmdError> {
    std::fs::create_dir_all(bundle_dir).map_err(|err| {
        CmdError::Failed(format!(
            "failed to create model bundle directory `{}`: {err}",
            bundle_dir.display()
        ))
    })?;
    let mut staged: Vec<(PathBuf, PathBuf)> = Vec::new();
    for file in &spec.bundle_files {
        let final_path = bundle_dir.join(&file.filename);
        if is_file_cached_and_verified(&final_path, file.size_bytes, &file.sha256) {
            continue;
        }
        match stage_and_verify_bundle_file(spec, file, bundle_dir, transport) {
            Ok(part_path) => staged.push((part_path, final_path)),
            Err(err) => {
                cleanup_staged_parts(&staged, bundle_dir);
                return Err(err);
            }
        }
    }
    for (part_path, final_path) in &staged {
        if let Err(err) = promote_part_file(part_path, final_path) {
            cleanup_staged_parts(&staged, bundle_dir);
            return Err(err);
        }
    }
    Ok(())
}

fn stage_and_verify_bundle_file(
    spec: &OnnxModelSpec,
    file: &OnnxBundleFile,
    bundle_dir: &Path,
    transport: &Arc<dyn ModelTransport>,
) -> Result<PathBuf, CmdError> {
    let expected_sha = normalize_sha256_hex(&file.sha256)?;
    let part_path = unique_part_path(bundle_dir, &file.filename);

    let mut last_progress = SetupProgress {
        phase: SetupPhase::Downloading,
        done: 0,
        total: file.size_bytes,
    };
    let fetch_res = transport.fetch_bundle_file_to_temp(
        spec,
        file,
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
    if let Err(err) = verify_part_file(&part_path, file.size_bytes, &expected_sha) {
        let _ = std::fs::remove_file(&part_path);
        return Err(err);
    }
    Ok(part_path)
}

fn cleanup_staged_parts(staged: &[(PathBuf, PathBuf)], bundle_dir: &Path) {
    for (part_path, _) in staged {
        let _ = std::fs::remove_file(part_path);
    }
    let _ = std::fs::remove_dir(bundle_dir);
}

pub(crate) fn update_bundle_slot(
    models_root: &Path,
    slot: &str,
    target_bundle_dir: &Path,
) -> Result<(), CmdError> {
    validate_safe_segment(slot, "ONNX model slot")?;
    std::fs::create_dir_all(models_root).map_err(|err| {
        CmdError::Failed(format!(
            "failed to create models root `{}`: {err}",
            models_root.display()
        ))
    })?;
    #[cfg(unix)]
    {
        update_bundle_slot_unix(models_root, slot, target_bundle_dir)
    }
    #[cfg(not(unix))]
    {
        update_bundle_slot_copy(models_root, slot, target_bundle_dir)
    }
}

#[cfg(unix)]
fn update_bundle_slot_unix(
    models_root: &Path,
    slot: &str,
    target_bundle_dir: &Path,
) -> Result<(), CmdError> {
    let slot_path = models_root.join(slot);
    let tmp_link = models_root.join(format!(".{slot}.tmp.{}", std::process::id()));
    let _ = std::fs::remove_file(&tmp_link);
    let target = target_bundle_dir
        .file_name()
        .map(Path::new)
        .unwrap_or(target_bundle_dir);
    std::os::unix::fs::symlink(target, &tmp_link).map_err(|err| {
        CmdError::Failed(format!(
            "failed to create slot symlink `{}` -> `{}`: {err}",
            tmp_link.display(),
            target.display()
        ))
    })?;
    // A real directory cannot be replaced by rename(2) with a symlink, so move it aside first and
    // restore it if activation fails; it is only deleted once the new slot is in place.
    let mut aside: Option<PathBuf> = None;
    if let Ok(meta) = std::fs::symlink_metadata(&slot_path)
        && meta.is_dir()
        && !meta.file_type().is_symlink()
    {
        let old = models_root.join(format!(".{slot}.old.{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&old);
        std::fs::rename(&slot_path, &old).map_err(|err| {
            let _ = std::fs::remove_file(&tmp_link);
            CmdError::Failed(format!(
                "failed to replace existing slot directory `{}`: {err}",
                slot_path.display()
            ))
        })?;
        aside = Some(old);
    }
    if let Err(err) = std::fs::rename(&tmp_link, &slot_path) {
        let _ = std::fs::remove_file(&tmp_link);
        if let Some(old) = &aside {
            let _ = std::fs::rename(old, &slot_path);
        }
        return Err(CmdError::Failed(format!(
            "failed to activate model slot `{}`: {err}",
            slot_path.display()
        )));
    }
    if let Some(old) = aside {
        let _ = std::fs::remove_dir_all(old);
    }
    Ok(())
}

#[cfg(not(unix))]
fn update_bundle_slot_copy(
    models_root: &Path,
    slot: &str,
    target_bundle_dir: &Path,
) -> Result<(), CmdError> {
    let slot_path = models_root.join(slot);
    let tmp_dir = models_root.join(format!(".{slot}.tmp.{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).map_err(|err| {
        CmdError::Failed(format!(
            "failed to create staging slot dir `{}`: {err}",
            tmp_dir.display()
        ))
    })?;
    let entries = std::fs::read_dir(target_bundle_dir).map_err(|err| {
        let _ = std::fs::remove_dir_all(&tmp_dir);
        CmdError::Failed(format!(
            "failed to read bundle dir `{}`: {err}",
            target_bundle_dir.display()
        ))
    })?;
    for entry in entries {
        let entry = entry.map_err(|err| {
            let _ = std::fs::remove_dir_all(&tmp_dir);
            CmdError::Failed(format!("failed reading bundle entry: {err}"))
        })?;
        let src = entry.path();
        if src.is_file() {
            let dst = tmp_dir.join(entry.file_name());
            std::fs::copy(&src, &dst).map_err(|err| {
                let _ = std::fs::remove_dir_all(&tmp_dir);
                CmdError::Failed(format!(
                    "failed copying `{}` into slot staging: {err}",
                    src.display()
                ))
            })?;
        }
    }
    let old = models_root.join(format!(".{slot}.old.{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&old);
    let had_old = slot_path.exists() && std::fs::rename(&slot_path, &old).is_ok();
    if let Err(err) = std::fs::rename(&tmp_dir, &slot_path) {
        let _ = std::fs::remove_dir_all(&tmp_dir);
        if had_old {
            let _ = std::fs::rename(&old, &slot_path);
        }
        return Err(CmdError::Failed(format!(
            "failed to activate model slot `{}`: {err}",
            slot_path.display()
        )));
    }
    if had_old {
        let _ = std::fs::remove_dir_all(&old);
    }
    Ok(())
}

fn verify_part_file(
    part_path: &Path,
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
    verify_weights_sha256(part_path, expected_sha)
}

fn promote_part_file(part_path: &Path, cache_path: &Path) -> Result<(), CmdError> {
    #[cfg(windows)]
    if cache_path.exists() {
        let _ = std::fs::remove_file(cache_path);
    }
    std::fs::rename(part_path, cache_path).map_err(|err| {
        CmdError::Failed(format!(
            "failed to move verified weights into `{}`: {err}",
            cache_path.display()
        ))
    })
}

fn verify_part_and_promote(
    part_path: &Path,
    cache_path: &Path,
    expected_size: u64,
    expected_sha: &str,
) -> Result<(), CmdError> {
    verify_part_file(part_path, expected_size, expected_sha)?;
    promote_part_file(part_path, cache_path)
}

/// A `.part` path unique per process and per call, so concurrent installs never share a file.
fn unique_part_path(dir: &Path, filename: &str) -> PathBuf {
    let n = PART_COUNTER.fetch_add(1, Ordering::Relaxed);
    dir.join(format!("{filename}.part.{}.{n}", std::process::id()))
}

fn create_part_file(path: &Path) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
}

fn copy_bounded(
    reader: &mut dyn Read,
    out: &mut std::fs::File,
    expected_size: u64,
    progress: &mut dyn FnMut(SetupProgress),
) -> Result<(), CmdError> {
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

fn validate_safe_segment(raw: &str, kind: &str) -> Result<(), CmdError> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed != raw
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
        || trimmed.contains('\0')
    {
        return Err(CmdError::Params(format!(
            "{kind} `{raw}` must be a safe single path segment"
        )));
    }
    Ok(())
}

fn validate_model_filename(filename: &str) -> Result<(), CmdError> {
    let trimmed = filename.trim();
    if trimmed.is_empty()
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
        || trimmed.contains('\0')
        || !trimmed.ends_with(".onnx")
    {
        return Err(CmdError::Params(format!(
            "ONNX model filename `{filename}` must be a plain `.onnx` file name"
        )));
    }
    Ok(())
}

fn builtin_gector_pt_br_v5_distill_spec() -> OnnxModelSpec {
    const BASE: &str =
        "https://models.storytold.org/grammarcraft/grammarcraft-gector-pt-br-v5-distill-int8";
    const ONNX_FILENAME: &str = "grammarcraft-gector-pt-br-v5-distill-int8.onnx";
    const ONNX_SHA256: &str = "95b507d9b3734d44002ba7c181f00593bfee5c31f04d531402efec88be11f68c";
    const ONNX_SIZE: u64 = 158_722_447;

    OnnxModelSpec {
        id: "grammarcraft-gector-pt-br-v5-distill-int8".to_owned(),
        label: "GrammarCraft GECToR pt-BR v5 Distill INT8 (neuralmind/bert-base-portuguese-cased)"
            .to_owned(),
        task: "text.complete".to_owned(),
        version: "0.5.0".to_owned(),
        spdx_license: "MIT".to_owned(),
        source_url: format!("{BASE}/{ONNX_FILENAME}"),
        sha256: ONNX_SHA256.to_owned(),
        size_bytes: ONNX_SIZE,
        filename: ONNX_FILENAME.to_owned(),
        rten_compat: "0.28".to_owned(),
        bundle_files: vec![
            OnnxBundleFile {
                filename: "gector_meta.json".to_owned(),
                url: format!("{BASE}/gector_meta.json"),
                sha256: "a06ade5fb62e7dcdb0ab9ea1df552251c86a341446c04efc51ef6dfc69699f23"
                    .to_owned(),
                size_bytes: 404_949,
            },
            OnnxBundleFile {
                filename: "vocab.txt".to_owned(),
                url: format!("{BASE}/vocab.txt"),
                sha256: "69c28584c67a0e5018f85ca734aa272cc38e26b5dd0d33fffa28059299f21707"
                    .to_owned(),
                size_bytes: 209_528,
            },
            OnnxBundleFile {
                filename: ONNX_FILENAME.to_owned(),
                url: format!("{BASE}/{ONNX_FILENAME}"),
                sha256: ONNX_SHA256.to_owned(),
                size_bytes: ONNX_SIZE,
            },
        ],
        slot: Some("active-pt-br".to_owned()),
    }
}

fn builtin_gector_pt_br_v5_fast_6l_spec() -> OnnxModelSpec {
    const BASE: &str =
        "https://models.storytold.org/grammarcraft/grammarcraft-gector-pt-br-v5-fast-6l-int8";
    const ONNX_FILENAME: &str = "grammarcraft-gector-pt-br-v5-fast-6l-int8.onnx";
    const ONNX_SHA256: &str = "dcd4142f285ef2ed446d6388b2d8785333a98eccf346513389ba43c7c60b63d2";
    const ONNX_SIZE: u64 = 115_627_428;

    OnnxModelSpec {
        id: "grammarcraft-gector-pt-br-v5-fast-6l-int8".to_owned(),
        label: "GrammarCraft GECToR pt-BR v5 Fast 6L INT8 (neuralmind/bert-base-portuguese-cased)"
            .to_owned(),
        task: "text.complete".to_owned(),
        version: "0.5.0".to_owned(),
        spdx_license: "MIT".to_owned(),
        source_url: format!("{BASE}/{ONNX_FILENAME}"),
        sha256: ONNX_SHA256.to_owned(),
        size_bytes: ONNX_SIZE,
        filename: ONNX_FILENAME.to_owned(),
        rten_compat: "0.28".to_owned(),
        bundle_files: vec![
            OnnxBundleFile {
                filename: "gector_meta.json".to_owned(),
                url: format!("{BASE}/gector_meta.json"),
                sha256: "8c293f86f28815bcb7282985417654c8f5760bc9fe1bd00bf833424401d1b077"
                    .to_owned(),
                size_bytes: 404_948,
            },
            OnnxBundleFile {
                filename: "vocab.txt".to_owned(),
                url: format!("{BASE}/vocab.txt"),
                sha256: "69c28584c67a0e5018f85ca734aa272cc38e26b5dd0d33fffa28059299f21707"
                    .to_owned(),
                size_bytes: 209_528,
            },
            OnnxBundleFile {
                filename: ONNX_FILENAME.to_owned(),
                url: format!("{BASE}/{ONNX_FILENAME}"),
                sha256: ONNX_SHA256.to_owned(),
                size_bytes: ONNX_SIZE,
            },
        ],
        slot: Some("active-pt-br".to_owned()),
    }
}

fn builtin_gector_en_us_spec() -> OnnxModelSpec {
    const BASE: &str = "https://models.storytold.org/grammarcraft/grammarcraft-gector-en-us-int8";
    const ONNX_FILENAME: &str = "grammarcraft-gector-en-us-int8.onnx";
    const ONNX_SHA256: &str = "0fd1f7c86d15a0ea298f3df58ed8f46ac99dcff4cf95eb4d7e9d382c2bc90e0b";
    const ONNX_SIZE: u64 = 68_213_952;

    OnnxModelSpec {
        id: "grammarcraft-gector-en-us-int8".to_owned(),
        label: "GrammarCraft GECToR en-US INT8 (distilbert-base-cased)".to_owned(),
        task: "text.complete".to_owned(),
        version: "0.1.0".to_owned(),
        spdx_license: "MIT".to_owned(),
        source_url: format!("{BASE}/{ONNX_FILENAME}"),
        sha256: ONNX_SHA256.to_owned(),
        size_bytes: ONNX_SIZE,
        filename: ONNX_FILENAME.to_owned(),
        rten_compat: "0.28".to_owned(),
        bundle_files: vec![
            OnnxBundleFile {
                filename: "gector_meta.json".to_owned(),
                url: format!("{BASE}/gector_meta.json"),
                sha256: "1f3ee229f04a027d69f453046233a61c3ab72f0b4a8e530328b26052ae448931"
                    .to_owned(),
                size_bytes: 82_348,
            },
            OnnxBundleFile {
                filename: "vocab.txt".to_owned(),
                url: format!("{BASE}/vocab.txt"),
                sha256: "eeaa9875b23b04b4c54ef759d03db9d1ba1554838f8fb26c5d96fa551df93d02"
                    .to_owned(),
                size_bytes: 213_450,
            },
            OnnxBundleFile {
                filename: ONNX_FILENAME.to_owned(),
                url: format!("{BASE}/{ONNX_FILENAME}"),
                sha256: ONNX_SHA256.to_owned(),
                size_bytes: ONNX_SIZE,
            },
        ],
        slot: Some("active-en-us".to_owned()),
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::{MAX_ONNX_MODEL_BYTES, OnnxBundleFile, OnnxModelManifest, OnnxModelSpec};

    fn sample_bundle_spec() -> OnnxModelSpec {
        let sha = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        OnnxModelSpec {
            id: "sample-gector-pt-br".to_owned(),
            label: "Sample Specialist".to_owned(),
            task: "text.complete".to_owned(),
            version: "1.0.0".to_owned(),
            spdx_license: "MIT".to_owned(),
            source_url: "https://models.storytold.org/sample/model-int8.onnx".to_owned(),
            sha256: sha.to_owned(),
            size_bytes: 128,
            filename: "model-int8.onnx".to_owned(),
            rten_compat: "0.28".to_owned(),
            bundle_files: vec![
                OnnxBundleFile {
                    filename: "gector_meta.json".to_owned(),
                    url: "https://models.storytold.org/sample/gector_meta.json".to_owned(),
                    sha256: sha.to_owned(),
                    size_bytes: 64,
                },
                OnnxBundleFile {
                    filename: "vocab.txt".to_owned(),
                    url: "https://models.storytold.org/sample/vocab.txt".to_owned(),
                    sha256: sha.to_owned(),
                    size_bytes: 32,
                },
                OnnxBundleFile {
                    filename: "model-int8.onnx".to_owned(),
                    url: "https://models.storytold.org/sample/model-int8.onnx".to_owned(),
                    sha256: sha.to_owned(),
                    size_bytes: 128,
                },
            ],
            slot: Some("active-pt-br".to_owned()),
        }
    }

    #[test]
    fn builtin_manifest_is_valid_and_contains_only_installable_specialists() {
        let manifest = OnnxModelManifest::builtin();
        manifest.validate().expect("builtin manifest must validate");
        for spec in &manifest.models {
            assert!(!spec.is_bundle() || spec.slot.is_some(), "{}", spec.id);
            let digests =
                std::iter::once(&spec.sha256).chain(spec.bundle_files.iter().map(|f| &f.sha256));
            for digest in digests {
                assert!(
                    !digest.contains("0123456789abcdef"),
                    "placeholder digest in `{}`",
                    spec.id
                );
            }
        }

        let pt_distill = manifest
            .find("grammarcraft-gector-pt-br-v5-distill-int8")
            .expect("pt-br v5-distill specialist present");
        assert_eq!(pt_distill.slot.as_deref(), Some("active-pt-br"));
        assert_eq!(pt_distill.spdx_license, "MIT");
        assert_eq!(pt_distill.bundle_files.len(), 3);

        let pt_fast = manifest
            .find("grammarcraft-gector-pt-br-v5-fast-6l-int8")
            .expect("pt-br v5-fast-6l specialist present");
        assert_eq!(pt_fast.slot.as_deref(), Some("active-pt-br"));
        assert_eq!(pt_fast.spdx_license, "MIT");
        assert_eq!(pt_fast.bundle_files.len(), 3);

        let en = manifest
            .find("grammarcraft-gector-en-us-int8")
            .expect("en-us specialist present");
        assert_eq!(en.slot.as_deref(), Some("active-en-us"));
        assert_eq!(en.spdx_license, "MIT");
        assert_eq!(en.bundle_files.len(), 3);
    }

    #[test]
    fn multi_file_spec_json_roundtrip_and_backward_compat_defaults() {
        let spec = sample_bundle_spec();
        spec.validate().expect("sample bundle spec must validate");
        let manifest = OnnxModelManifest {
            schema_version: 1,
            models: vec![spec.clone()],
        };
        let encoded = serde_json::to_string(&manifest).expect("serialize manifest");
        let decoded = OnnxModelManifest::from_json(&encoded).expect("roundtrip manifest");
        assert_eq!(decoded, manifest);

        // Legacy JSON omitting `bundle_files` and `slot` must deserialize cleanly.
        let legacy = r#"{
            "schema_version": 1,
            "models": [{
                "id": "legacy-tiny",
                "label": "Legacy Tiny",
                "task": "text.complete",
                "version": "0.1.0",
                "spdx_license": "MIT",
                "source_url": "https://models.storytold.org/legacy.onnx",
                "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                "size_bytes": 64,
                "filename": "legacy.onnx",
                "rten_compat": "0.28"
            }]
        }"#;
        let parsed = OnnxModelManifest::from_json(legacy).expect("legacy manifest parses");
        assert!(parsed.models[0].bundle_files.is_empty());
        assert_eq!(parsed.models[0].slot, None);
    }

    #[test]
    fn multi_file_spec_validation_rejects_malformed_bundle_and_slot_fields() {
        // Bad SHA-256
        let mut bad_sha = sample_bundle_spec();
        bad_sha.bundle_files[0].sha256 = "not-a-sha256".to_owned();
        assert!(bad_sha.validate().is_err());

        // Path traversal filename
        for bad_name in [
            "../escape.json",
            "sub/meta.json",
            r"sub\meta.json",
            "..",
            ".",
        ] {
            let mut bad_file = sample_bundle_spec();
            bad_file.bundle_files[0].filename = bad_name.to_owned();
            assert!(
                bad_file.validate().is_err(),
                "filename `{bad_name}` must be rejected"
            );
        }

        // Duplicate filename
        let mut dup = sample_bundle_spec();
        let clone_first = dup.bundle_files[0].clone();
        dup.bundle_files.push(clone_first);
        assert!(dup.validate().is_err());

        // Non-HTTPS URL
        let mut http_url = sample_bundle_spec();
        http_url.bundle_files[1].url = "http://models.storytold.org/sample/vocab.txt".to_owned();
        assert!(http_url.validate().is_err());

        // Size bounds (0 or > MAX_ONNX_MODEL_BYTES)
        let mut zero_size = sample_bundle_spec();
        zero_size.bundle_files[0].size_bytes = 0;
        assert!(zero_size.validate().is_err());

        let mut oversize = sample_bundle_spec();
        oversize.bundle_files[2].size_bytes = MAX_ONNX_MODEL_BYTES + 1;
        assert!(oversize.validate().is_err());

        // Bad slot values
        for bad_slot in ["", "  ", "../active-pt-br", "a/b", r"a\b", "..", "."] {
            let mut bad = sample_bundle_spec();
            bad.slot = Some(bad_slot.to_owned());
            assert!(
                bad.validate().is_err(),
                "slot `{bad_slot}` must be rejected"
            );
        }
    }
}
