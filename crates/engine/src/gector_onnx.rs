//! Phase 3 & Phase 4 L2 GECToR artifact persistence (FP32 v1 & INT8 sparse v2),
//! `rten` ONNX two-head runner, staged training/distillation/quantization orchestration,
//! baseline-vs-hybrid F0.5 reporting, and CPU latency/memory benchmarking.

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

use craft_atomic::atomic_write;
use grammarcraft_core::{
    Confidence, Document, Formality, IgnoredIssueKey, IgnoredIssueSet, IssueCategory, IssueId,
    MAX_DOCUMENT_BYTES, PersonalDictionary, Replacement, Severity, StyleGuide, TextSpan,
    WritingGoals,
};
use grammarcraft_rules::AnalysisEngine;
use grammarcraft_rules::edit_tags::{
    EditF05Metrics, GectorEditTag, apply_edit_pass, detokenize_gector, tokenize_gector,
};
#[cfg(feature = "onnx")]
use grammarcraft_rules::gector_model::decode_two_head_logits;
use grammarcraft_rules::gector_model::{
    CompactGectorTagger, DecodedPass, DistillationConfig, GectorCalibrationConfig,
    GectorInferenceResult, QuantizedFeatureRow, QuantizedGectorTagger, StagedTrainConfig,
};
use grammarcraft_rules::synthetic::{
    CorruptionConfig, DatasetSplit, LanguageFilter, evaluate_baseline_on_frozen,
};
#[cfg(feature = "onnx")]
use rten::Model as RtenModel;
#[cfg(feature = "onnx")]
use rten_tensor::Tensor;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::CmdError;
use crate::ai::{MAX_RTEN_MODEL_BYTES, verify_weights_sha256};
use crate::dataset::generate_dataset_report;

const MAX_ARTIFACT_BYTES: usize = 16 * 1024 * 1024;
const ARTIFACT_SCHEMA_VERSION: u32 = 1;
const QUANTIZED_ARTIFACT_SCHEMA_VERSION: u32 = 2;
const QUANTIZATION_KIND_INT8_SPARSE: &str = "int8_sparse_per_feature";

/// Persisted JSON snapshot of a calibrated compact GECToR model (`schema_version = 1`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GectorArtifact {
    pub schema_version: u32,
    pub model_digest: String,
    pub frozen_manifest_digest: String,
    pub vocab: Vec<String>,
    pub keep_index: usize,
    pub edit_weights: BTreeMap<String, Vec<f32>>,
    pub edit_bias: Vec<f32>,
    pub detect_weights: BTreeMap<String, f32>,
    pub detect_bias: f32,
    pub keep_bias: f32,
    pub min_error_prob: f32,
    pub min_edit_confidence: f32,
    pub max_iterations: usize,
}

impl GectorArtifact {
    pub fn from_tagger(tagger: &CompactGectorTagger, frozen_manifest_digest: &str) -> Self {
        Self {
            schema_version: ARTIFACT_SCHEMA_VERSION,
            model_digest: format!("{:016x}", tagger.model_digest),
            frozen_manifest_digest: frozen_manifest_digest.to_owned(),
            vocab: tagger.vocab.clone(),
            keep_index: tagger.keep_index,
            edit_weights: tagger.edit_weights.clone(),
            edit_bias: tagger.edit_bias.clone(),
            detect_weights: tagger.detect_weights.clone(),
            detect_bias: tagger.detect_bias,
            keep_bias: tagger.calibration.keep_bias,
            min_error_prob: tagger.calibration.min_error_prob,
            min_edit_confidence: tagger.calibration.min_edit_confidence,
            max_iterations: tagger.calibration.max_iterations,
        }
    }

    pub fn to_tagger(&self) -> Result<CompactGectorTagger, CmdError> {
        if self.schema_version != ARTIFACT_SCHEMA_VERSION {
            return Err(CmdError::Params(format!(
                "unsupported GECToR artifact schema_version {}",
                self.schema_version
            )));
        }
        if self.vocab.is_empty() || self.keep_index >= self.vocab.len() {
            return Err(CmdError::Params(
                "GECToR artifact has empty vocab or out-of-range keep_index".to_owned(),
            ));
        }
        if self.edit_bias.len() != self.vocab.len() {
            return Err(CmdError::Params(
                "GECToR artifact edit_bias length does not match vocab length".to_owned(),
            ));
        }
        let mut tagger = CompactGectorTagger {
            vocab: self.vocab.clone(),
            keep_index: self.keep_index,
            edit_weights: self.edit_weights.clone(),
            edit_bias: self.edit_bias.clone(),
            detect_weights: self.detect_weights.clone(),
            detect_bias: self.detect_bias,
            calibration: GectorCalibrationConfig {
                keep_bias: self.keep_bias,
                min_error_prob: self.min_error_prob,
                min_edit_confidence: self.min_edit_confidence,
                max_iterations: self.max_iterations.clamp(1, 3),
            },
            model_digest: 0,
        };
        tagger.recompute_digest();
        Ok(tagger)
    }

    pub fn save_atomic(&self, path: &Path) -> Result<(), CmdError> {
        let bytes = serde_json::to_vec_pretty(self).map_err(|err| {
            CmdError::Failed(format!("failed serializing GECToR artifact: {err}"))
        })?;
        if bytes.len() > MAX_ARTIFACT_BYTES {
            return Err(CmdError::Failed(format!(
                "GECToR artifact exceeds MAX_ARTIFACT_BYTES ({MAX_ARTIFACT_BYTES})"
            )));
        }
        atomic_write(path, &bytes).map_err(|err| {
            CmdError::Failed(format!(
                "failed writing GECToR artifact `{}`: {err}",
                path.display()
            ))
        })
    }

    pub fn load_bounded(path: &Path) -> Result<Self, CmdError> {
        let file = File::open(path).map_err(|err| {
            CmdError::Failed(format!(
                "failed opening GECToR artifact `{}`: {err}",
                path.display()
            ))
        })?;
        let limit = u64::try_from(MAX_ARTIFACT_BYTES + 1).unwrap_or(u64::MAX);
        let mut raw = String::new();
        file.take(limit).read_to_string(&mut raw).map_err(|err| {
            CmdError::Failed(format!(
                "failed reading GECToR artifact `{}`: {err}",
                path.display()
            ))
        })?;
        if raw.len() > MAX_ARTIFACT_BYTES {
            return Err(CmdError::Params(format!(
                "GECToR artifact `{}` exceeds MAX_ARTIFACT_BYTES ({MAX_ARTIFACT_BYTES})",
                path.display()
            )));
        }
        let parsed: Self = serde_json::from_str(&raw)
            .map_err(|err| CmdError::Params(format!("invalid GECToR artifact JSON: {err}")))?;
        let _ = parsed.to_tagger()?;
        Ok(parsed)
    }
}

/// Pure-Rust `rten` ONNX runner for exported two-head GECToR Transformer models
/// (`edit_logits: [1, seq_len, vocab]` and optional `detect_probs: [1, seq_len, 1]`).
pub struct RtenGectorOnnxRunner {
    #[cfg(feature = "onnx")]
    model: RtenModel,
    #[cfg(feature = "onnx")]
    vocab: Vec<String>,
    #[cfg(feature = "onnx")]
    keep_index: usize,
    model_bytes: u64,
}

impl RtenGectorOnnxRunner {
    /// Loads and verifies an `.onnx` GECToR model via optional SHA-256 before executing `rten`.
    pub fn load(
        weights_path: &Path,
        expected_sha256: Option<&str>,
        vocab: Vec<String>,
        keep_index: usize,
    ) -> Result<Self, CmdError> {
        if vocab.is_empty() || keep_index >= vocab.len() {
            return Err(CmdError::Params(
                "RtenGectorOnnxRunner requires non-empty vocab and valid keep_index".to_owned(),
            ));
        }
        let meta = std::fs::metadata(weights_path).map_err(|err| {
            CmdError::Failed(format!(
                "cannot inspect ONNX weights `{}`: {err}",
                weights_path.display()
            ))
        })?;
        if !meta.is_file() || meta.len() > MAX_RTEN_MODEL_BYTES {
            return Err(CmdError::Params(format!(
                "ONNX weights `{}` must be a regular file up to {MAX_RTEN_MODEL_BYTES} bytes",
                weights_path.display()
            )));
        }
        if let Some(sha) = expected_sha256 {
            verify_weights_sha256(weights_path, sha)?;
        }
        #[cfg(feature = "onnx")]
        {
            let model = RtenModel::load_file(weights_path).map_err(|err| {
                CmdError::Failed(format!(
                    "rten failed loading ONNX model `{}`: {err}",
                    weights_path.display()
                ))
            })?;
            Ok(Self {
                model,
                vocab,
                keep_index,
                model_bytes: meta.len(),
            })
        }
        #[cfg(not(feature = "onnx"))]
        {
            let _ = meta;
            Err(CmdError::Disabled(
                "ONNX/rten runtime is disabled in this lightweight build (rebuild with `--features onnx`)"
                    .to_owned(),
            ))
        }
    }

    pub const fn model_bytes(&self) -> u64 {
        self.model_bytes
    }

    /// Executes a single GECToR ONNX forward pass and decodes with `keep_bias` + `min_error_prob`.
    ///
    /// Expects `edit_input` shaped `[1, seq_len, vocab_size]` (or Transformer token features when
    /// running a full exported encoder) and optional `detect_input` shaped `[1, seq_len]`.
    #[cfg(feature = "onnx")]
    pub fn run_two_head_pass(
        &self,
        edit_tensor: Tensor<f32>,
        detect_tensor: Option<Tensor<f32>>,
        calibration: GectorCalibrationConfig,
    ) -> Result<DecodedPass, CmdError> {
        let input_ids = self.model.input_ids();
        let output_ids = self.model.output_ids();
        let first_in = *input_ids
            .first()
            .ok_or_else(|| CmdError::Failed("ONNX model has no input nodes".to_owned()))?;
        if output_ids.is_empty() {
            return Err(CmdError::Failed(
                "ONNX model has no output nodes".to_owned(),
            ));
        }

        let mut inputs = vec![(first_in, edit_tensor.into())];
        if let (Some(&second_in), Some(det_t)) = (input_ids.get(1), detect_tensor) {
            inputs.push((second_in, det_t.into()));
        }
        let outputs = self
            .model
            .run(inputs, output_ids, None)
            .map_err(|err| CmdError::Failed(format!("rten GECToR execution failed: {err}")))?;

        let edit_view = outputs
            .first()
            .and_then(|v| v.as_tensor_view::<f32>())
            .ok_or_else(|| {
                CmdError::Failed("ONNX edit_logits output is not a float32 tensor".to_owned())
            })?;
        let vocab_size = self.vocab.len();
        let flat_edits: Vec<f32> = edit_view.iter().copied().collect();
        if vocab_size == 0 || !flat_edits.len().is_multiple_of(vocab_size) {
            return Err(CmdError::Failed(format!(
                "edit_logits length {} is not divisible by vocab size {vocab_size}",
                flat_edits.len()
            )));
        }
        let seq_len = flat_edits.len() / vocab_size;
        let edit_logits: Vec<Vec<f32>> = flat_edits
            .chunks_exact(vocab_size)
            .map(<[f32]>::to_vec)
            .collect();

        let detect_probs: Vec<f32> =
            if let Some(det_view) = outputs.get(1).and_then(|v| v.as_tensor_view::<f32>()) {
                det_view.iter().copied().take(seq_len).collect()
            } else {
                edit_logits
                    .iter()
                    .map(|logits| {
                        let probs = grammarcraft_rules::gector_model::softmax(logits);
                        1.0 - probs.get(self.keep_index).copied().unwrap_or(1.0)
                    })
                    .collect()
            };

        Ok(decode_two_head_logits(
            &self.vocab,
            self.keep_index,
            &edit_logits,
            &detect_probs,
            calibration,
        ))
    }

    /// Executes a Transformer GECToR ONNX forward pass (`input_ids: [1, subwords]`,
    /// `attention_mask: [1, subwords]`) and aligns first-subword logits back to word slots.
    #[cfg(feature = "onnx")]
    pub fn run_transformer_pass(
        &self,
        input_ids_t: Tensor<i32>,
        attention_mask_t: Tensor<i32>,
        word_positions: &[Option<usize>],
        calibration: GectorCalibrationConfig,
    ) -> Result<DecodedPass, CmdError> {
        let input_ids = self.model.input_ids();
        let output_ids = self.model.output_ids();
        let first_in = *input_ids
            .first()
            .ok_or_else(|| CmdError::Failed("ONNX model has no input nodes".to_owned()))?;
        let second_in = *input_ids.get(1).ok_or_else(|| {
            CmdError::Failed("ONNX model missing attention_mask input".to_owned())
        })?;
        if output_ids.is_empty() {
            return Err(CmdError::Failed(
                "ONNX model has no output nodes".to_owned(),
            ));
        }

        let outputs = self
            .model
            .run(
                vec![
                    (first_in, input_ids_t.into()),
                    (second_in, attention_mask_t.into()),
                ],
                output_ids,
                None,
            )
            .map_err(|err| CmdError::Failed(format!("rten Transformer execution failed: {err}")))?;

        let edit_view = outputs
            .first()
            .and_then(|v| v.as_tensor_view::<f32>())
            .ok_or_else(|| {
                CmdError::Failed("ONNX edit_logits output is not a float32 tensor".to_owned())
            })?;
        let vocab_size = self.vocab.len();
        let flat_edits: Vec<f32> = edit_view.iter().copied().collect();
        if vocab_size == 0 || !flat_edits.len().is_multiple_of(vocab_size) {
            return Err(CmdError::Failed(format!(
                "edit_logits length {} is not divisible by vocab size {vocab_size}",
                flat_edits.len()
            )));
        }
        let subword_len = flat_edits.len() / vocab_size;
        let subword_logits: Vec<&[f32]> = flat_edits.chunks_exact(vocab_size).collect();
        let subword_dets: Vec<f32> =
            if let Some(det_view) = outputs.get(1).and_then(|v| v.as_tensor_view::<f32>()) {
                det_view.iter().copied().take(subword_len).collect()
            } else {
                Vec::new()
            };

        let mut keep_default = vec![-10.0_f32; vocab_size];
        if let Some(slot) = keep_default.get_mut(self.keep_index) {
            *slot = 10.0;
        }
        let mut word_edit_logits = Vec::with_capacity(word_positions.len());
        let mut word_detect_probs = Vec::with_capacity(word_positions.len());
        for pos in word_positions {
            if let Some(idx) = *pos
                && let Some(logits_slice) = subword_logits.get(idx)
            {
                let vec_logits = logits_slice.to_vec();
                let det_p = subword_dets.get(idx).copied().unwrap_or_else(|| {
                    let probs = grammarcraft_rules::gector_model::softmax(&vec_logits);
                    1.0 - probs.get(self.keep_index).copied().unwrap_or(1.0)
                });
                word_edit_logits.push(vec_logits);
                word_detect_probs.push(det_p);
            } else {
                word_edit_logits.push(keep_default.clone());
                word_detect_probs.push(0.0);
            }
        }

        Ok(decode_two_head_logits(
            &self.vocab,
            self.keep_index,
            &word_edit_logits,
            &word_detect_probs,
            calibration,
        ))
    }
}

const MAX_VOCAB_TXT_BYTES: usize = 8 * 1024 * 1024;

/// Pure-Rust WordPiece tokenizer matching HuggingFace `BertTokenizer` / `DistilBertTokenizer`
/// (`vocab.txt`), keeping zero `unsafe` and bounded allocations.
#[derive(Debug, Clone)]
pub struct WordPieceTokenizer {
    vocab: HashMap<String, i32>,
    cls_id: i32,
    sep_id: i32,
    unk_id: i32,
    do_lower_case: bool,
    max_length: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedWordPiece {
    pub input_ids: Vec<i32>,
    pub attention_mask: Vec<i32>,
    pub word_positions: Vec<Option<usize>>,
}

impl WordPieceTokenizer {
    pub fn from_vocab_str(
        raw: &str,
        cls_id: i32,
        sep_id: i32,
        unk_id: i32,
        do_lower_case: bool,
        max_length: usize,
    ) -> Self {
        let mut vocab = HashMap::new();
        for (idx, line) in raw.lines().enumerate() {
            if let Ok(id) = i32::try_from(idx) {
                vocab.insert(line.to_owned(), id);
            }
        }
        Self {
            vocab,
            cls_id,
            sep_id,
            unk_id,
            do_lower_case,
            max_length: max_length.clamp(8, 512),
        }
    }

    pub fn from_vocab_file(
        path: &Path,
        cls_id: i32,
        sep_id: i32,
        unk_id: i32,
        do_lower_case: bool,
        max_length: usize,
    ) -> Result<Self, CmdError> {
        let file = File::open(path).map_err(|err| {
            CmdError::Failed(format!(
                "failed opening WordPiece vocab `{}`: {err}",
                path.display()
            ))
        })?;
        let limit = u64::try_from(MAX_VOCAB_TXT_BYTES + 1).unwrap_or(u64::MAX);
        let mut raw = String::new();
        file.take(limit).read_to_string(&mut raw).map_err(|err| {
            CmdError::Failed(format!(
                "failed reading WordPiece vocab `{}`: {err}",
                path.display()
            ))
        })?;
        if raw.len() > MAX_VOCAB_TXT_BYTES {
            return Err(CmdError::Params(format!(
                "WordPiece vocab `{}` exceeds {MAX_VOCAB_TXT_BYTES} bytes",
                path.display()
            )));
        }
        Ok(Self::from_vocab_str(
            &raw,
            cls_id,
            sep_id,
            unk_id,
            do_lower_case,
            max_length,
        ))
    }

    /// Encodes `words` (`["$START", ...tokens]`) into `[CLS] ... [SEP]` and returns the index of
    /// the first subword corresponding to each input word.
    pub fn encode_words(&self, words: &[String]) -> EncodedWordPiece {
        let mut input_ids = Vec::with_capacity(self.max_length.min(words.len() * 2 + 2));
        let mut word_positions = vec![None; words.len()];
        input_ids.push(self.cls_id);
        let limit = self.max_length.saturating_sub(1);

        for (w_idx, word) in words.iter().enumerate() {
            if input_ids.len() >= limit {
                break;
            }
            let pieces = self.tokenize_word(word);
            if pieces.is_empty() {
                continue;
            }
            word_positions[w_idx] = Some(input_ids.len());
            for piece_id in pieces {
                if input_ids.len() >= limit {
                    break;
                }
                input_ids.push(piece_id);
            }
        }
        input_ids.push(self.sep_id);
        let attention_mask = vec![1_i32; input_ids.len()];
        EncodedWordPiece {
            input_ids,
            attention_mask,
            word_positions,
        }
    }

    fn tokenize_word(&self, raw: &str) -> Vec<i32> {
        let normalized = if self.do_lower_case {
            raw.to_lowercase()
        } else {
            raw.to_owned()
        };
        if normalized.is_empty() {
            return Vec::new();
        }
        if let Some(&id) = self.vocab.get(&normalized) {
            return vec![id];
        }
        // Mirror HuggingFace BasicTokenizer punctuation splitting (e.g. "$START" -> ["$", "START"]).
        let mut chunks = Vec::new();
        let mut buf = String::new();
        for ch in normalized.chars() {
            if is_bert_punctuation(ch) {
                if !buf.is_empty() {
                    chunks.push(std::mem::take(&mut buf));
                }
                chunks.push(ch.to_string());
            } else {
                buf.push(ch);
            }
        }
        if !buf.is_empty() {
            chunks.push(buf);
        }
        let mut all_ids = Vec::new();
        for chunk in chunks {
            all_ids.extend(self.wordpiece_chunk(&chunk));
        }
        all_ids
    }

    fn wordpiece_chunk(&self, token: &str) -> Vec<i32> {
        if let Some(&id) = self.vocab.get(token) {
            return vec![id];
        }
        let chars: Vec<char> = token.chars().collect();
        if chars.len() > 100 {
            return vec![self.unk_id];
        }
        let mut out = Vec::new();
        let mut start = 0usize;
        while start < chars.len() {
            let mut end = chars.len();
            let mut found = None;
            while start < end {
                let slice: String = chars[start..end].iter().collect();
                let candidate = if start > 0 {
                    format!("##{slice}")
                } else {
                    slice
                };
                if let Some(&id) = self.vocab.get(&candidate) {
                    found = Some(id);
                    break;
                }
                end -= 1;
            }
            if let Some(id) = found {
                out.push(id);
                start = end;
            } else {
                return vec![self.unk_id];
            }
        }
        out
    }
}

fn is_bert_punctuation(ch: char) -> bool {
    let cp = ch as u32;
    matches!(cp, 33..=47 | 58..=64 | 91..=96 | 123..=126) || ch.is_ascii_punctuation()
}

#[derive(Debug, Clone, Deserialize)]
pub struct TokenizerMetaJson {
    pub cls_id: i32,
    pub sep_id: i32,
    pub unk_id: i32,
    #[serde(default)]
    pub do_lower_case: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CalibrationMetaJson {
    pub keep_bias: f32,
    pub min_error_prob: f32,
    pub min_edit_confidence: f32,
    pub max_iterations: usize,
    #[serde(default)]
    pub verify_edits: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GectorOnnxMeta {
    pub schema_version: u32,
    pub model_id: String,
    pub lang: String,
    pub encoder: String,
    pub spdx_license: String,
    pub onnx_filename: String,
    pub onnx_sha256: String,
    pub vocab_filename: String,
    pub max_length: usize,
    pub keep_index: usize,
    pub vocab: Vec<String>,
    pub tokenizer: TokenizerMetaJson,
    pub calibration: CalibrationMetaJson,
}

const MAX_ONNX_SENTENCE_CACHE: usize = 4_096;

/// Resolves an installed ONNX specialist bundle directory under
/// `$XDG_DATA_HOME/grammarcraft/models/<slot>` (fallback
/// `$HOME/.local/share/grammarcraft/models/<slot>`), returning `Some(dir)`
/// only when `gector_meta.json` exists as a regular file inside.
///
/// Set `GRAMMARCRAFT_DISABLE_AUTO_MODELS=1` to opt out of auto-discovery.
pub fn auto_discover_onnx_bundle(slot: &str) -> Option<PathBuf> {
    if std::env::var("GRAMMARCRAFT_DISABLE_AUTO_MODELS").as_deref() == Ok("1") {
        return None;
    }
    auto_discover_onnx_bundle_in_base(
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from),
        std::env::var_os("HOME").map(PathBuf::from),
        slot,
    )
}

/// Pure helper resolving `<base>/grammarcraft/models/<slot>` (preferring a
/// non-empty `xdg_data_home`, falling back to `<home>/.local/share`) and
/// verifying `gector_meta.json` exists inside.
pub fn auto_discover_onnx_bundle_in_base(
    xdg_data_home: Option<PathBuf>,
    home: Option<PathBuf>,
    slot: &str,
) -> Option<PathBuf> {
    let trimmed = slot.trim();
    if trimmed.is_empty()
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
    {
        return None;
    }
    let base = xdg_data_home
        .filter(|p| !p.as_os_str().is_empty())
        .or_else(|| {
            home.filter(|p| !p.as_os_str().is_empty())
                .map(|h| h.join(".local/share"))
        })?;
    let candidate = base.join("grammarcraft").join("models").join(trimmed);
    candidate
        .join("gector_meta.json")
        .is_file()
        .then_some(candidate)
}

#[derive(Debug, Clone, PartialEq)]
struct CachedOnnxEdit {
    rel_start: usize,
    rel_end: usize,
    replacement: String,
    confidence_prob: f32,
}

/// Loaded specialist Transformer GECToR ONNX bundle (PT-BR or EN) exported by Colab/PyTorch.
pub struct GectorOnnxSpecialist {
    meta: GectorOnnxMeta,
    #[cfg(feature = "onnx")]
    tokenizer: WordPieceTokenizer,
    runner: RtenGectorOnnxRunner,
    sentence_cache: Mutex<HashMap<u64, Vec<CachedOnnxEdit>>>,
}

impl std::fmt::Debug for GectorOnnxSpecialist {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GectorOnnxSpecialist")
            .field("model_id", &self.meta.model_id)
            .field("lang", &self.meta.lang)
            .field("encoder", &self.meta.encoder)
            .field("model_bytes", &self.runner.model_bytes())
            .finish()
    }
}

impl GectorOnnxSpecialist {
    /// Loads and SHA-256-verifies a specialist ONNX bundle directory (`gector_meta.json`,
    /// `vocab.txt`, and `<model-id>-int8.onnx`).
    pub fn load_bundle_dir(dir: &Path) -> Result<Self, CmdError> {
        let meta_path = dir.join("gector_meta.json");
        let raw = read_bounded_artifact_string(&meta_path)?;
        let meta: GectorOnnxMeta = serde_json::from_str(&raw)
            .map_err(|err| CmdError::Params(format!("invalid gector_meta.json: {err}")))?;
        if meta.schema_version != 1 {
            return Err(CmdError::Params(format!(
                "unsupported gector_meta schema_version {}",
                meta.schema_version
            )));
        }
        validate_safe_bundle_filename(&meta.onnx_filename)?;
        validate_safe_bundle_filename(&meta.vocab_filename)?;
        crate::onnx_manifest::validate_permissive_spdx(&meta.spdx_license)?;

        let onnx_path = dir.join(&meta.onnx_filename);
        let vocab_path = dir.join(&meta.vocab_filename);
        let runner = RtenGectorOnnxRunner::load(
            &onnx_path,
            Some(&meta.onnx_sha256),
            meta.vocab.clone(),
            meta.keep_index,
        )?;
        #[cfg(feature = "onnx")]
        {
            let tokenizer = WordPieceTokenizer::from_vocab_file(
                &vocab_path,
                meta.tokenizer.cls_id,
                meta.tokenizer.sep_id,
                meta.tokenizer.unk_id,
                meta.tokenizer.do_lower_case,
                meta.max_length,
            )?;
            Ok(Self {
                meta,
                tokenizer,
                runner,
                sentence_cache: Mutex::new(HashMap::new()),
            })
        }
        #[cfg(not(feature = "onnx"))]
        {
            let _ = (vocab_path, runner);
            Err(CmdError::Disabled(
                "ONNX specialist runtime is disabled in this lightweight build (rebuild with `--features onnx`)"
                    .to_owned(),
            ))
        }
    }

    pub fn sentence_cache_len(&self) -> usize {
        self.sentence_cache
            .lock()
            .map(|guard| guard.len())
            .unwrap_or(0)
    }

    pub fn lang(&self) -> &str {
        &self.meta.lang
    }

    pub fn model_id(&self) -> &str {
        &self.meta.model_id
    }

    pub fn calibration(&self) -> GectorCalibrationConfig {
        GectorCalibrationConfig {
            keep_bias: self.meta.calibration.keep_bias,
            min_error_prob: self.meta.calibration.min_error_prob,
            min_edit_confidence: self.meta.calibration.min_edit_confidence,
            max_iterations: self.meta.calibration.max_iterations.clamp(1, 4),
        }
    }

    pub fn infer_sentence(
        &self,
        text: &str,
        calibration_override: Option<GectorCalibrationConfig>,
    ) -> Result<GectorInferenceResult, CmdError> {
        if text.len() > MAX_DOCUMENT_BYTES {
            return Err(CmdError::Params(format!(
                "ONNX specialist input exceeds MAX_DOCUMENT_BYTES ({MAX_DOCUMENT_BYTES})"
            )));
        }
        let cfg = calibration_override.unwrap_or_else(|| self.calibration());
        let max_iters = cfg.max_iterations.clamp(1, 4);
        let mut current: Vec<String> = tokenize_gector(text).into_iter().map(|t| t.text).collect();
        let mut passes = Vec::new();
        let mut converged = false;
        let mut max_err_prob = 0.0_f32;

        for _ in 0..max_iters {
            let decoded = self.run_tokens_pass(&current, cfg)?;
            max_err_prob = max_err_prob.max(decoded.sentence_error_prob);
            let all_keep = decoded.tags.iter().all(GectorEditTag::is_keep);
            let next = apply_edit_pass(&current, &decoded.tags);
            if all_keep || next == current {
                passes.push(decoded);
                converged = true;
                break;
            }
            // Test-time verification (+0 MB): confirm the edit pass reduces error probability.
            if self.meta.calibration.verify_edits {
                let verify_pass = self.run_tokens_pass(&next, cfg)?;
                if verify_pass.sentence_error_prob > decoded.sentence_error_prob + 0.05 {
                    passes.push(decoded);
                    converged = true;
                    break;
                }
            }
            passes.push(decoded);
            current = next;
        }

        Ok(GectorInferenceResult {
            source: text.to_owned(),
            corrected: detokenize_gector(&current),
            iterations_run: passes.len(),
            converged,
            max_sentence_error_prob: max_err_prob,
            passes,
        })
    }

    pub fn infer_to_json(
        &self,
        text: &str,
        calibration_override: Option<GectorCalibrationConfig>,
    ) -> Result<Value, CmdError> {
        let cfg = calibration_override.unwrap_or_else(|| self.calibration());
        let res = self.infer_sentence(text, Some(cfg))?;
        Ok(format_infer_result(res, cfg, "onnx_transformer_int8"))
    }

    /// Merges non-overlapping `model.gector.onnx` suggestions into an existing [`AnalysisReport`]
    /// strictly below spelling and deterministic rule priority (`Spelling > Rule > Model`).
    ///
    /// Splits multi-sentence text into sentence chunks (preserving exact UTF-8 byte offsets so
    /// long documents are never truncated past `meta.max_length`), runs up to 2 iterative passes
    /// with original-span composition and optional `verify_edits` gating, and caches results per
    /// sentence.
    pub fn merge_into_report(
        &self,
        text: &str,
        report: &mut grammarcraft_rules::AnalysisReport,
        personal_dict: &PersonalDictionary,
        ignored: &IgnoredIssueSet,
    ) -> Result<(), CmdError> {
        let sentences = split_sentences_with_offsets(text);
        if sentences.is_empty() {
            return Ok(());
        }
        let is_pt = self.meta.lang.starts_with("pt");
        let mut next_id = report
            .issues
            .iter()
            .map(|i| i.id.get())
            .max()
            .unwrap_or(0)
            .saturating_add(1);

        for (sent_offset, sent_text) in sentences {
            let edits = self.infer_sentence_edits(sent_text)?;
            for edit in edits {
                if push_onnx_edit(
                    text,
                    sent_offset,
                    &edit,
                    is_pt,
                    next_id,
                    report,
                    personal_dict,
                    ignored,
                ) {
                    next_id = next_id.saturating_add(1);
                }
            }
        }
        Ok(())
    }

    fn infer_sentence_edits(&self, sent_text: &str) -> Result<Vec<CachedOnnxEdit>, CmdError> {
        let key = fnv1a64(sent_text.as_bytes());
        if let Ok(cache) = self.sentence_cache.lock()
            && let Some(cached) = cache.get(&key)
        {
            return Ok(cached.clone());
        }

        let tokens = tokenize_gector(sent_text);
        if tokens.is_empty() {
            return Ok(Vec::new());
        }

        let cfg = self.calibration();
        let max_passes = cfg.max_iterations.clamp(1, 2);
        let mut current_tokens: Vec<String> = tokens.iter().map(|t| t.text.clone()).collect();
        let mut orig_spans: Vec<Option<(usize, usize)>> = tokens
            .iter()
            .map(|t| Some((t.byte_start, t.byte_end)))
            .collect();
        let mut edits_by_span: BTreeMap<(usize, usize), (String, f32)> = BTreeMap::new();
        let mut pending_decoded: Option<DecodedPass> = None;

        for _ in 0..max_passes {
            let decoded = match pending_decoded.take() {
                Some(prev) => prev,
                None => self.run_tokens_pass(&current_tokens, cfg)?,
            };
            if decoded.gated_by_min_error_prob || decoded.tags.iter().all(GectorEditTag::is_keep) {
                break;
            }
            let (next_tokens, next_spans, pass_edits) =
                apply_pass_with_spans(sent_text, &current_tokens, &orig_spans, &decoded);
            if next_tokens == current_tokens || pass_edits.is_empty() {
                break;
            }

            if self.meta.calibration.verify_edits {
                let verify = self.run_tokens_pass(&next_tokens, cfg)?;
                if verify.sentence_error_prob > decoded.sentence_error_prob + 0.05 {
                    break;
                }
                pending_decoded = Some(verify);
            }

            for (span, rep, conf) in pass_edits {
                edits_by_span.insert(span, (rep, conf));
            }
            current_tokens = next_tokens;
            orig_spans = next_spans;
        }

        let result: Vec<CachedOnnxEdit> = edits_by_span
            .into_iter()
            .map(
                |((rel_start, rel_end), (replacement, confidence_prob))| CachedOnnxEdit {
                    rel_start,
                    rel_end,
                    replacement,
                    confidence_prob,
                },
            )
            .collect();

        if let Ok(mut cache) = self.sentence_cache.lock() {
            if cache.len() >= MAX_ONNX_SENTENCE_CACHE {
                cache.clear();
            }
            cache.insert(key, result.clone());
        }
        Ok(result)
    }

    #[cfg(feature = "onnx")]
    fn run_tokens_pass(
        &self,
        tokens: &[String],
        cfg: GectorCalibrationConfig,
    ) -> Result<DecodedPass, CmdError> {
        let mut words = Vec::with_capacity(tokens.len() + 1);
        words.push("$START".to_owned());
        words.extend(tokens.iter().cloned());
        let encoded = self.tokenizer.encode_words(&words);
        let seq_len = encoded.input_ids.len();
        let ids_t = Tensor::from_data(&[1, seq_len], encoded.input_ids);
        let mask_t = Tensor::from_data(&[1, seq_len], encoded.attention_mask);
        self.runner
            .run_transformer_pass(ids_t, mask_t, &encoded.word_positions, cfg)
    }

    #[cfg(not(feature = "onnx"))]
    fn run_tokens_pass(
        &self,
        _tokens: &[String],
        _cfg: GectorCalibrationConfig,
    ) -> Result<DecodedPass, CmdError> {
        Err(CmdError::Disabled(
            "ONNX/rten runtime is disabled in this lightweight build (rebuild with `--features onnx`)"
                .to_owned(),
        ))
    }
}

fn validate_safe_bundle_filename(name: &str) -> Result<(), CmdError> {
    if name.is_empty()
        || name.contains('/')
        || name.contains('\\')
        || name.contains("..")
        || name.starts_with('.')
    {
        return Err(CmdError::Params(format!(
            "unsafe bundle filename `{name}` in gector_meta.json"
        )));
    }
    Ok(())
}

fn onnx_span_and_replacement(
    text: &str,
    byte_start: usize,
    byte_end: usize,
    tok_text: &str,
    tag: &GectorEditTag,
) -> Option<(usize, usize, String)> {
    match tag {
        GectorEditTag::Keep => None,
        GectorEditTag::Replace(rep) => Some((byte_start, byte_end, rep.clone())),
        GectorEditTag::Transform(tr) => Some((byte_start, byte_end, tr.apply(tok_text)?)),
        GectorEditTag::Delete => {
            let mut start = byte_start;
            if start > 0 && text.as_bytes().get(start - 1) == Some(&b' ') {
                start -= 1;
            }
            Some((start, byte_end, String::new()))
        }
        GectorEditTag::Append(ins) => {
            let is_punct = matches!(ins.as_str(), "." | "," | ";" | ":" | "!" | "?" | ")");
            let rep = if is_punct {
                format!("{tok_text}{ins}")
            } else {
                format!("{tok_text} {ins}")
            };
            Some((byte_start, byte_end, rep))
        }
    }
}

/// Runs Phase 3 staged training on `Train`, grid calibration strictly on `Dev`,
/// and isolated comparative evaluation (Baseline vs Hybrid) on `FrozenTest`.
pub fn train_calibrate_and_eval(
    filter: LanguageFilter,
    seed: u64,
    variants: usize,
) -> (CompactGectorTagger, GectorArtifact, Value) {
    let config = CorruptionConfig {
        seed,
        variants_per_sentence: variants.clamp(1, 8),
        clean_keep_percent: 12,
        max_corruptions_per_sample: 2,
        language_filter: filter,
    };
    let dataset = generate_dataset_report(&config, None);
    let bundle = CompactGectorTagger::train_and_calibrate(&dataset, StagedTrainConfig::default());

    let mut baseline_engine = AnalysisEngine::new();
    let frozen_baseline = evaluate_baseline_on_frozen(&mut baseline_engine, &dataset);

    let mut hybrid_engine = AnalysisEngine::new();
    hybrid_engine.set_gector_tagger(Some(bundle.tagger.clone()));
    let frozen_hybrid = evaluate_baseline_on_frozen(&mut hybrid_engine, &dataset);

    let artifact = GectorArtifact::from_tagger(&bundle.tagger, &dataset.frozen_manifest_digest);

    let stages_json: Vec<Value> = bundle
        .stages
        .iter()
        .map(|st| {
            json!({
                "stage": st.stage,
                "name": st.name,
                "samples_used": st.samples_used,
                "epochs": st.epochs,
                "final_edit_loss": round4(f64::from(st.final_edit_loss)),
                "final_detect_loss": round4(f64::from(st.final_detect_loss)),
            })
        })
        .collect();

    let by_lang_hybrid: Map<String, Value> = frozen_hybrid
        .by_language
        .iter()
        .map(|(lang, m)| (lang.clone(), metrics_json(*m)))
        .collect();

    let report = json!({
        "seed": seed,
        "frozen_manifest_digest": dataset.frozen_manifest_digest,
        "model_digest": artifact.model_digest,
        "vocab_size": bundle.tagger.vocab.len(),
        "feature_count": bundle.tagger.edit_weights.len(),
        "stages": stages_json,
        "calibration": {
            "tuned_on": "dev",
            "grid_candidates_evaluated": bundle.calibration_report.grid_candidates_evaluated,
            "keep_bias": round4(f64::from(bundle.calibration_report.best_config.keep_bias)),
            "min_error_prob": round4(f64::from(bundle.calibration_report.best_config.min_error_prob)),
            "min_edit_confidence": round4(f64::from(bundle.calibration_report.best_config.min_edit_confidence)),
            "max_iterations": bundle.calibration_report.best_config.max_iterations,
            "dev_metrics": metrics_json(bundle.calibration_report.dev_metrics),
        },
        "frozen_evaluation": {
            "evaluated_samples": frozen_hybrid.evaluated_samples,
            "baseline_phase1": metrics_json(frozen_baseline.overall),
            "hybrid_phase3": metrics_json(frozen_hybrid.overall),
            "delta_f05": round4(frozen_hybrid.overall.f05 - frozen_baseline.overall.f05),
            "hybrid_by_language": by_lang_hybrid,
        },
    });

    (bundle.tagger, artifact, report)
}

pub fn infer_to_json(
    tagger: &CompactGectorTagger,
    text: &str,
    lang: &str,
    calibration_override: Option<GectorCalibrationConfig>,
) -> Result<Value, CmdError> {
    if text.len() > MAX_DOCUMENT_BYTES {
        return Err(CmdError::Params(format!(
            "model.infer input exceeds MAX_DOCUMENT_BYTES ({MAX_DOCUMENT_BYTES})"
        )));
    }
    let cfg = calibration_override.unwrap_or(tagger.calibration);
    let result: GectorInferenceResult = tagger.infer_with_config(text, lang, cfg);
    Ok(format_infer_result(result, cfg, "fp32"))
}

pub fn infer_quantized_to_json(
    tagger: &QuantizedGectorTagger,
    text: &str,
    lang: &str,
    calibration_override: Option<GectorCalibrationConfig>,
) -> Result<Value, CmdError> {
    if text.len() > MAX_DOCUMENT_BYTES {
        return Err(CmdError::Params(format!(
            "model.infer input exceeds MAX_DOCUMENT_BYTES ({MAX_DOCUMENT_BYTES})"
        )));
    }
    let cfg = calibration_override.unwrap_or(tagger.calibration);
    let result: GectorInferenceResult = tagger.infer_with_config(text, lang, cfg);
    Ok(format_infer_result(
        result,
        cfg,
        QUANTIZATION_KIND_INT8_SPARSE,
    ))
}

fn format_infer_result(
    result: GectorInferenceResult,
    cfg: GectorCalibrationConfig,
    precision_mode: &str,
) -> Value {
    let passes_json: Vec<Value> = result
        .passes
        .iter()
        .map(|p| {
            let labels: Vec<String> = p.tags.iter().map(|t| t.as_label()).collect();
            json!({
                "tags": labels,
                "sentence_error_prob": round4(f64::from(p.sentence_error_prob)),
                "gated_by_min_error_prob": p.gated_by_min_error_prob,
            })
        })
        .collect();
    json!({
        "precision_mode": precision_mode,
        "source": result.source,
        "corrected": result.corrected,
        "iterations_run": result.iterations_run,
        "converged": result.converged,
        "max_sentence_error_prob": round4(f64::from(result.max_sentence_error_prob)),
        "calibration": {
            "keep_bias": round4(f64::from(cfg.keep_bias)),
            "min_error_prob": round4(f64::from(cfg.min_error_prob)),
            "min_edit_confidence": round4(f64::from(cfg.min_edit_confidence)),
            "max_iterations": cfg.max_iterations,
        },
        "passes": passes_json,
    })
}

/// JSON row for a quantized sparse feature (`schema_version = 2`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuantizedRowJson {
    pub scale: f32,
    pub entries: Vec<(u16, i8)>,
}

/// Persisted compact JSON snapshot of a distilled & INT8-quantized GECToR model (`schema_version = 2`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuantizedGectorArtifact {
    pub schema_version: u32,
    pub quantization: String,
    pub model_digest: String,
    pub frozen_manifest_digest: String,
    pub vocab: Vec<String>,
    pub keep_index: usize,
    pub edit_weights: BTreeMap<String, QuantizedRowJson>,
    pub edit_bias: Vec<f32>,
    pub detect_scale: f32,
    pub detect_weights: BTreeMap<String, i8>,
    pub detect_bias: f32,
    pub keep_bias: f32,
    pub min_error_prob: f32,
    pub min_edit_confidence: f32,
    pub max_iterations: usize,
}

impl QuantizedGectorArtifact {
    pub fn from_tagger(tagger: &QuantizedGectorTagger, frozen_manifest_digest: &str) -> Self {
        let edit_weights = tagger
            .edit_weights
            .iter()
            .map(|(k, row)| {
                (
                    k.clone(),
                    QuantizedRowJson {
                        scale: row.scale,
                        entries: row.entries.clone(),
                    },
                )
            })
            .collect();
        Self {
            schema_version: QUANTIZED_ARTIFACT_SCHEMA_VERSION,
            quantization: QUANTIZATION_KIND_INT8_SPARSE.to_owned(),
            model_digest: format!("{:016x}", tagger.model_digest),
            frozen_manifest_digest: frozen_manifest_digest.to_owned(),
            vocab: tagger.vocab.clone(),
            keep_index: tagger.keep_index,
            edit_weights,
            edit_bias: tagger.edit_bias.clone(),
            detect_scale: tagger.detect_scale,
            detect_weights: tagger.detect_weights.clone(),
            detect_bias: tagger.detect_bias,
            keep_bias: tagger.calibration.keep_bias,
            min_error_prob: tagger.calibration.min_error_prob,
            min_edit_confidence: tagger.calibration.min_edit_confidence,
            max_iterations: tagger.calibration.max_iterations,
        }
    }

    pub fn to_tagger(&self) -> Result<QuantizedGectorTagger, CmdError> {
        if self.schema_version != QUANTIZED_ARTIFACT_SCHEMA_VERSION {
            return Err(CmdError::Params(format!(
                "unsupported quantized GECToR artifact schema_version {}",
                self.schema_version
            )));
        }
        if self.vocab.is_empty() || self.keep_index >= self.vocab.len() {
            return Err(CmdError::Params(
                "quantized GECToR artifact has empty vocab or out-of-range keep_index".to_owned(),
            ));
        }
        if self.edit_bias.len() != self.vocab.len() {
            return Err(CmdError::Params(
                "quantized GECToR artifact edit_bias length does not match vocab length".to_owned(),
            ));
        }
        let edit_weights = self
            .edit_weights
            .iter()
            .map(|(k, row)| {
                (
                    k.clone(),
                    QuantizedFeatureRow {
                        scale: row.scale,
                        entries: row.entries.clone(),
                    },
                )
            })
            .collect();
        let mut tagger = QuantizedGectorTagger {
            vocab: self.vocab.clone(),
            keep_index: self.keep_index,
            edit_weights,
            edit_bias: self.edit_bias.clone(),
            detect_scale: self.detect_scale,
            detect_weights: self.detect_weights.clone(),
            detect_bias: self.detect_bias,
            calibration: GectorCalibrationConfig {
                keep_bias: self.keep_bias,
                min_error_prob: self.min_error_prob,
                min_edit_confidence: self.min_edit_confidence,
                max_iterations: self.max_iterations.clamp(1, 3),
            },
            model_digest: 0,
        };
        tagger.recompute_digest();
        Ok(tagger)
    }

    pub fn serialized_bytes(&self) -> Result<usize, CmdError> {
        let bytes = serde_json::to_vec(self).map_err(|err| {
            CmdError::Failed(format!(
                "failed serializing quantized GECToR artifact: {err}"
            ))
        })?;
        Ok(bytes.len())
    }

    pub fn save_atomic(&self, path: &Path) -> Result<(), CmdError> {
        let bytes = serde_json::to_vec(self).map_err(|err| {
            CmdError::Failed(format!(
                "failed serializing quantized GECToR artifact: {err}"
            ))
        })?;
        if bytes.len() > MAX_ARTIFACT_BYTES {
            return Err(CmdError::Failed(format!(
                "quantized GECToR artifact exceeds MAX_ARTIFACT_BYTES ({MAX_ARTIFACT_BYTES})"
            )));
        }
        atomic_write(path, &bytes).map_err(|err| {
            CmdError::Failed(format!(
                "failed writing quantized GECToR artifact `{}`: {err}",
                path.display()
            ))
        })
    }

    pub fn load_bounded(path: &Path) -> Result<Self, CmdError> {
        let raw = read_bounded_artifact_string(path)?;
        let parsed: Self = serde_json::from_str(&raw).map_err(|err| {
            CmdError::Params(format!("invalid quantized GECToR artifact JSON: {err}"))
        })?;
        let _ = parsed.to_tagger()?;
        Ok(parsed)
    }
}

/// Unified loader accepting both FP32 (`schema_version = 1`) and INT8 (`schema_version = 2`).
#[derive(Debug, Clone, PartialEq)]
pub enum LoadedGectorArtifact {
    Fp32(GectorArtifact),
    Int8(QuantizedGectorArtifact),
}

impl LoadedGectorArtifact {
    pub fn load_any(path: &Path) -> Result<Self, CmdError> {
        let raw = read_bounded_artifact_string(path)?;
        let probe: Value = serde_json::from_str(&raw)
            .map_err(|err| CmdError::Params(format!("invalid GECToR artifact JSON: {err}")))?;
        let version = probe
            .get("schema_version")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        match version {
            1 => {
                let parsed: GectorArtifact = serde_json::from_value(probe).map_err(|err| {
                    CmdError::Params(format!("invalid v1 GECToR artifact JSON: {err}"))
                })?;
                let _ = parsed.to_tagger()?;
                Ok(Self::Fp32(parsed))
            }
            2 => {
                let parsed: QuantizedGectorArtifact =
                    serde_json::from_value(probe).map_err(|err| {
                        CmdError::Params(format!(
                            "invalid v2 quantized GECToR artifact JSON: {err}"
                        ))
                    })?;
                let _ = parsed.to_tagger()?;
                Ok(Self::Int8(parsed))
            }
            other => Err(CmdError::Params(format!(
                "unsupported GECToR artifact schema_version {other}"
            ))),
        }
    }

    pub fn calibration(&self) -> GectorCalibrationConfig {
        match self {
            Self::Fp32(a) => GectorCalibrationConfig {
                keep_bias: a.keep_bias,
                min_error_prob: a.min_error_prob,
                min_edit_confidence: a.min_edit_confidence,
                max_iterations: a.max_iterations.clamp(1, 3),
            },
            Self::Int8(a) => GectorCalibrationConfig {
                keep_bias: a.keep_bias,
                min_error_prob: a.min_error_prob,
                min_edit_confidence: a.min_edit_confidence,
                max_iterations: a.max_iterations.clamp(1, 3),
            },
        }
    }

    pub fn infer_to_json(
        &self,
        text: &str,
        lang: &str,
        calibration_override: Option<GectorCalibrationConfig>,
    ) -> Result<Value, CmdError> {
        match self {
            Self::Fp32(a) => {
                let tagger = a.to_tagger()?;
                infer_to_json(&tagger, text, lang, calibration_override)
            }
            Self::Int8(a) => {
                let tagger = a.to_tagger()?;
                infer_quantized_to_json(&tagger, text, lang, calibration_override)
            }
        }
    }
}

fn read_bounded_artifact_string(path: &Path) -> Result<String, CmdError> {
    let file = File::open(path).map_err(|err| {
        CmdError::Failed(format!(
            "failed opening GECToR artifact `{}`: {err}",
            path.display()
        ))
    })?;
    let limit = u64::try_from(MAX_ARTIFACT_BYTES + 1).unwrap_or(u64::MAX);
    let mut raw = String::new();
    file.take(limit).read_to_string(&mut raw).map_err(|err| {
        CmdError::Failed(format!(
            "failed reading GECToR artifact `{}`: {err}",
            path.display()
        ))
    })?;
    if raw.len() > MAX_ARTIFACT_BYTES {
        return Err(CmdError::Params(format!(
            "GECToR artifact `{}` exceeds MAX_ARTIFACT_BYTES ({MAX_ARTIFACT_BYTES})",
            path.display()
        )));
    }
    Ok(raw)
}

/// Phase 4 distillation + symmetric INT8 sparse quantization + comparative size/memory/F0.5 report.
pub fn distill_and_quantize_report(
    filter: LanguageFilter,
    seed: u64,
    variants: usize,
    max_features: usize,
    min_weight_abs: f32,
) -> (QuantizedGectorTagger, QuantizedGectorArtifact, Value) {
    let config = CorruptionConfig {
        seed,
        variants_per_sentence: variants.clamp(1, 8),
        clean_keep_percent: 12,
        max_corruptions_per_sample: 2,
        language_filter: filter,
    };
    let dataset = generate_dataset_report(&config, None);
    let teacher_bundle =
        CompactGectorTagger::train_and_calibrate(&dataset, StagedTrainConfig::default());
    let fp32_artifact =
        GectorArtifact::from_tagger(&teacher_bundle.tagger, &dataset.frozen_manifest_digest);
    let fp32_artifact_bytes = serde_json::to_vec(&fp32_artifact).map_or(0, |b| b.len());
    let fp32_memory_bytes = teacher_bundle.tagger.estimated_memory_bytes();

    let distill_cfg = DistillationConfig {
        max_features: max_features.clamp(32, 4_096),
        ..DistillationConfig::default()
    };
    let (student, distill_report) = teacher_bundle.tagger.distill_student(&dataset, distill_cfg);
    let quantized = student.quantize_int8(min_weight_abs.clamp(0.0, 0.5));
    let int8_artifact =
        QuantizedGectorArtifact::from_tagger(&quantized, &dataset.frozen_manifest_digest);
    let int8_artifact_bytes = int8_artifact.serialized_bytes().unwrap_or(0);
    let int8_memory_bytes = quantized.estimated_memory_bytes();

    let dev_samples: Vec<_> = dataset
        .samples
        .iter()
        .filter(|s| s.split == DatasetSplit::Dev)
        .collect();
    let int8_dev_metrics = quantized.evaluate_samples(&dev_samples, quantized.calibration);

    let mut fp32_engine = AnalysisEngine::new();
    fp32_engine.set_gector_tagger(Some(teacher_bundle.tagger.clone()));
    let frozen_fp32 = evaluate_baseline_on_frozen(&mut fp32_engine, &dataset);

    let mut int8_engine = AnalysisEngine::new();
    int8_engine.set_quantized_gector_tagger(Some(quantized.clone()));
    let frozen_int8 = evaluate_baseline_on_frozen(&mut int8_engine, &dataset);

    let artifact_compression = if int8_artifact_bytes > 0 {
        (fp32_artifact_bytes as f64) / (int8_artifact_bytes as f64)
    } else {
        1.0
    };
    let artifact_reduction_pct = if fp32_artifact_bytes > 0 {
        (1.0 - (int8_artifact_bytes as f64) / (fp32_artifact_bytes as f64)) * 100.0
    } else {
        0.0
    };
    let memory_reduction_pct = if fp32_memory_bytes > 0 {
        (1.0 - (int8_memory_bytes as f64) / (fp32_memory_bytes as f64)) * 100.0
    } else {
        0.0
    };

    let report = json!({
        "seed": seed,
        "frozen_manifest_digest": dataset.frozen_manifest_digest,
        "quantization": QUANTIZATION_KIND_INT8_SPARSE,
        "model_digest": int8_artifact.model_digest,
        "vocab_size": quantized.vocab.len(),
        "distillation": {
            "temperature": round4(f64::from(distill_cfg.temperature)),
            "alpha": round4(f64::from(distill_cfg.alpha)),
            "teacher_features": distill_report.teacher_features,
            "student_features": distill_report.student_features,
            "quantized_features": quantized.edit_weights.len(),
            "non_zero_int8_entries": quantized.non_zero_edit_entries(),
            "min_weight_abs": round4(f64::from(min_weight_abs.clamp(0.0, 0.5))),
            "final_soft_loss": round4(f64::from(distill_report.final_soft_loss)),
            "final_hard_loss": round4(f64::from(distill_report.final_hard_loss)),
        },
        "footprint": {
            "fp32_artifact_bytes": fp32_artifact_bytes,
            "int8_artifact_bytes": int8_artifact_bytes,
            "artifact_compression_ratio": round4(artifact_compression),
            "artifact_size_reduction_pct": round4(artifact_reduction_pct),
            "fp32_memory_bytes": fp32_memory_bytes,
            "int8_memory_bytes": int8_memory_bytes,
            "memory_reduction_pct": round4(memory_reduction_pct),
        },
        "dev_evaluation": {
            "teacher_fp32": metrics_json(teacher_bundle.calibration_report.dev_metrics),
            "student_int8": metrics_json(int8_dev_metrics),
        },
        "frozen_evaluation": {
            "evaluated_samples": frozen_int8.evaluated_samples,
            "hybrid_fp32": metrics_json(frozen_fp32.overall),
            "hybrid_int8": metrics_json(frozen_int8.overall),
            "delta_f05": round4(frozen_int8.overall.f05 - frozen_fp32.overall.f05),
        },
    });

    (quantized, int8_artifact, report)
}

/// Latency distribution summary (milliseconds) verified against a target budget (`< 300 ms`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LatencySummary {
    pub iterations: usize,
    pub budget_ms: f64,
    pub min_ms: f64,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub max_ms: f64,
    pub mean_ms: f64,
    pub within_budget: bool,
}

impl LatencySummary {
    pub fn from_samples(samples_ms: &[f64], budget_ms: f64) -> Self {
        if samples_ms.is_empty() {
            return Self {
                iterations: 0,
                budget_ms,
                min_ms: 0.0,
                p50_ms: 0.0,
                p95_ms: 0.0,
                p99_ms: 0.0,
                max_ms: 0.0,
                mean_ms: 0.0,
                within_budget: true,
            };
        }
        let mut sorted = samples_ms.to_vec();
        sorted.sort_by(f64::total_cmp);
        let n = sorted.len();
        let sum: f64 = sorted.iter().sum();
        let p50_ms = percentile_sorted(&sorted, 0.50);
        let p95_ms = percentile_sorted(&sorted, 0.95);
        let p99_ms = percentile_sorted(&sorted, 0.99);
        Self {
            iterations: n,
            budget_ms,
            min_ms: sorted[0],
            p50_ms,
            p95_ms,
            p99_ms,
            max_ms: sorted[n - 1],
            mean_ms: sum / (n as f64),
            within_budget: p95_ms < budget_ms,
        }
    }

    fn to_json(self) -> Value {
        json!({
            "iterations": self.iterations,
            "budget_ms": round4(self.budget_ms),
            "min_ms": round4(self.min_ms),
            "p50_ms": round4(self.p50_ms),
            "p95_ms": round4(self.p95_ms),
            "p99_ms": round4(self.p99_ms),
            "max_ms": round4(self.max_ms),
            "mean_ms": round4(self.mean_ms),
            "within_budget": self.within_budget,
        })
    }
}

fn percentile_sorted(sorted: &[f64], q: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let rank = ((sorted.len() as f64) * q).ceil().max(1.0) as usize;
    let idx = rank.saturating_sub(1).min(sorted.len() - 1);
    sorted[idx]
}

const BENCH_CORPUS: &[(&str, &str)] = &[
    (
        "pt-BR",
        "Voce nao pode revisar o relatorio hoje porque agente precisa enviar os dados as 15h. A equipe tambem revisou os numeros finais do projeto.",
    ),
    (
        "en-US",
        "The team teh report was write yesterday and recieve quick feedback before launch. Please verify every final paragraph carefully.",
    ),
    (
        "pt-BR",
        "A reuniao de amanha vai confirmar as metas do trimestre. Nos revisamos os graficos principais sem nenhum erro critico.",
    ),
    (
        "en-US",
        "Their going to finalize the release notes after lunch because its important to avoid regressions in production.",
    ),
];

/// Runs Phase 4 CPU latency and memory benchmarks across cold, warm-cache, and goals-change
/// scenarios, verifying `p95 < budget_ms` (default `300 ms`).
pub fn benchmark_latency_report(
    filter: LanguageFilter,
    seed: u64,
    iterations: usize,
    budget_ms: f64,
    use_quantized: bool,
) -> Value {
    let iters = iterations.clamp(5, 2_000);
    let budget = budget_ms.clamp(1.0, 10_000.0);
    let mut engine = AnalysisEngine::new();
    let mode_label = if use_quantized {
        let (quantized, _, _) = distill_and_quantize_report(filter, seed, 3, 640, 0.01);
        engine.set_quantized_gector_tagger(Some(quantized));
        QUANTIZATION_KIND_INT8_SPARSE
    } else {
        let (tagger, _, _) = train_calibrate_and_eval(filter, seed, 3);
        engine.set_gector_tagger(Some(tagger));
        "fp32"
    };

    let cases: Vec<(&str, &str)> = BENCH_CORPUS
        .iter()
        .copied()
        .filter(|(lang, _)| match filter {
            LanguageFilter::All => true,
            LanguageFilter::PtBr => lang.starts_with("pt"),
            LanguageFilter::EnUs => lang.starts_with("en"),
        })
        .collect();
    let active_cases = if cases.is_empty() {
        BENCH_CORPUS
    } else {
        cases.as_slice()
    };

    let dict = PersonalDictionary::new();
    let ignored = IgnoredIssueSet::new();
    let guide = StyleGuide::new();
    let neutral = WritingGoals::default();
    let formal = WritingGoals {
        formality: Formality::Formal,
        ..WritingGoals::default()
    };

    // Scenario 1: cold fast_only (worst-case uncached keystroke pause).
    let mut cold_ms = Vec::with_capacity(iters);
    for i in 0..iters {
        let (lang, text) = active_cases[i % active_cases.len()];
        engine.clear_cache();
        let mut doc = Document::new();
        let _ = doc.set_text(text);
        let t0 = Instant::now();
        let _ = engine.analyze_fast(&doc, Some(lang), neutral, &dict, &ignored, &guide);
        cold_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
    }

    // Scenario 2: warm sentence cache (typical incremental editing).
    engine.clear_cache();
    for &(lang, text) in active_cases {
        let mut doc = Document::new();
        let _ = doc.set_text(text);
        let _ = engine.analyze_fast(&doc, Some(lang), neutral, &dict, &ignored, &guide);
    }
    let mut warm_ms = Vec::with_capacity(iters);
    for i in 0..iters {
        let (lang, text) = active_cases[i % active_cases.len()];
        let mut doc = Document::new();
        let _ = doc.set_text(text);
        let t0 = Instant::now();
        let _ = engine.analyze_fast(&doc, Some(lang), neutral, &dict, &ignored, &guide);
        warm_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
    }

    // Scenario 3: WritingGoals change -> sentence_cache misses, dedicated GECToR sentence cache hits.
    let gector_hits_before = engine.gector_cache_hits();
    let gector_misses_before = engine.gector_cache_misses();
    let mut goals_change_ms = Vec::with_capacity(iters);
    for i in 0..iters {
        let (lang, text) = active_cases[i % active_cases.len()];
        let goals = if i % 2 == 0 { formal } else { neutral };
        let mut doc = Document::new();
        let _ = doc.set_text(text);
        let t0 = Instant::now();
        let _ = engine.analyze_fast(&doc, Some(lang), goals, &dict, &ignored, &guide);
        goals_change_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    let gector_hits_delta = engine
        .gector_cache_hits()
        .saturating_sub(gector_hits_before);
    let gector_misses_delta = engine
        .gector_cache_misses()
        .saturating_sub(gector_misses_before);

    let cold_summary = LatencySummary::from_samples(&cold_ms, budget);
    let warm_summary = LatencySummary::from_samples(&warm_ms, budget);
    let goals_summary = LatencySummary::from_samples(&goals_change_ms, budget);
    let all_within_budget =
        cold_summary.within_budget && warm_summary.within_budget && goals_summary.within_budget;

    let total_gector_lookups = engine.gector_cache_hits() + engine.gector_cache_misses();
    let gector_hit_rate = if total_gector_lookups > 0 {
        (engine.gector_cache_hits() as f64) / (total_gector_lookups as f64)
    } else {
        0.0
    };

    json!({
        "precision_mode": mode_label,
        "iterations": iters,
        "budget_ms": round4(budget),
        "all_within_budget": all_within_budget,
        "scenarios": {
            "cold_fast_only": cold_summary.to_json(),
            "warm_sentence_cache": warm_summary.to_json(),
            "goals_change_gector_cache": goals_summary.to_json(),
        },
        "cache": {
            "sentence_cache_entries": engine.sentence_cache_len(),
            "sentence_cache_hits": engine.cache_hits(),
            "sentence_cache_misses": engine.cache_misses(),
            "gector_cache_entries": engine.gector_cache_len(),
            "gector_cache_hits": engine.gector_cache_hits(),
            "gector_cache_misses": engine.gector_cache_misses(),
            "gector_cache_hit_rate": round4(gector_hit_rate),
            "goals_change_gector_hits": gector_hits_delta,
            "goals_change_gector_misses": gector_misses_delta,
        },
        "memory": {
            "model_memory_bytes": engine.gector_memory_bytes(),
            "estimated_engine_memory_bytes": engine.estimated_memory_bytes(),
        },
    })
}

fn metrics_json(m: EditF05Metrics) -> Value {
    json!({
        "tp": m.tp,
        "fp": m.fp,
        "fn": m.fn_count,
        "precision": round4(m.precision),
        "recall": round4(m.recall),
        "f05": round4(m.f05),
    })
}

fn round4(v: f64) -> f64 {
    (v * 10_000.0).round() / 10_000.0
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

fn is_abbreviation_dot(text: &str, dot_idx: usize) -> bool {
    let before = text.get(..dot_idx).unwrap_or("");
    let word = before
        .rsplit(|c: char| !c.is_alphabetic() && c != '.')
        .next()
        .unwrap_or("")
        .to_lowercase();
    matches!(
        word.as_str(),
        "sr" | "sra"
            | "dr"
            | "dra"
            | "prof"
            | "mr"
            | "mrs"
            | "ms"
            | "etc"
            | "ex"
            | "vs"
            | "p"
            | "fig"
            | "a.e.c"
            | "a.c"
            | "d.c"
    )
}

/// Splits multi-paragraph / multi-sentence text into `(byte_offset, sentence_slice)` chunks
/// preserving exact UTF-8 byte offsets into `text`.
fn split_sentences_with_offsets(text: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut start = 0usize;
    let mut i = 0usize;

    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\n' {
            if let Some(chunk) = trimmed_slice_with_offset(text, start, i) {
                out.push(chunk);
            }
            i += 1;
            start = i;
            continue;
        }
        if matches!(b, b'.' | b'!' | b'?') {
            let mut end = i + 1;
            while end < bytes.len() && matches!(bytes[end], b'.' | b'!' | b'?' | b'"' | b'\'') {
                end += 1;
            }
            let at_boundary = end >= bytes.len() || bytes[end].is_ascii_whitespace();
            let abbrev = b == b'.' && is_abbreviation_dot(text, i);
            if at_boundary && !abbrev {
                if let Some(chunk) = trimmed_slice_with_offset(text, start, end) {
                    out.push(chunk);
                }
                i = end;
                start = end;
                continue;
            }
        }
        i += 1;
    }

    if start < text.len()
        && let Some(chunk) = trimmed_slice_with_offset(text, start, text.len())
    {
        out.push(chunk);
    }
    out
}

fn trimmed_slice_with_offset(
    text: &str,
    raw_start: usize,
    raw_end: usize,
) -> Option<(usize, &str)> {
    let slice = text.get(raw_start..raw_end)?;
    let trimmed_start = slice.trim_start();
    let leading = slice.len().saturating_sub(trimmed_start.len());
    let trimmed = trimmed_start.trim_end();
    if trimmed.is_empty() {
        return None;
    }
    Some((raw_start.saturating_add(leading), trimmed))
}

type SpanEdit = ((usize, usize), String, f32);

fn apply_pass_with_spans(
    sent_text: &str,
    tokens: &[String],
    orig_spans: &[Option<(usize, usize)>],
    decoded: &DecodedPass,
) -> (Vec<String>, Vec<Option<(usize, usize)>>, Vec<SpanEdit>) {
    let mut next_tokens = Vec::with_capacity(tokens.len());
    let mut next_spans = Vec::with_capacity(tokens.len());
    let mut pass_edits = Vec::new();

    for (idx, tok) in tokens.iter().enumerate() {
        let span_opt = orig_spans.get(idx).copied().flatten();
        let tag = decoded.tags.get(idx + 1).unwrap_or(&GectorEditTag::Keep);
        let conf = decoded.tag_confidences.get(idx + 1).copied().unwrap_or(0.5);

        match tag {
            GectorEditTag::Keep => {
                next_tokens.push(tok.clone());
                next_spans.push(span_opt);
            }
            GectorEditTag::Delete => {
                if let Some((orig_s, orig_e)) = span_opt
                    && let Some((s, e, rep)) =
                        onnx_span_and_replacement(sent_text, orig_s, orig_e, tok, tag)
                {
                    pass_edits.push(((s, e), rep, conf));
                }
            }
            GectorEditTag::Replace(rep) => {
                next_tokens.push(rep.clone());
                next_spans.push(span_opt);
                if let Some(span) = span_opt {
                    pass_edits.push((span, rep.clone(), conf));
                }
            }
            GectorEditTag::Transform(tr) => {
                if let Some(rep) = tr.apply(tok) {
                    next_tokens.push(rep.clone());
                    next_spans.push(span_opt);
                    if let Some(span) = span_opt {
                        pass_edits.push((span, rep, conf));
                    }
                } else {
                    next_tokens.push(tok.clone());
                    next_spans.push(span_opt);
                }
            }
            GectorEditTag::Append(ins) => {
                next_tokens.push(tok.clone());
                next_spans.push(span_opt);
                next_tokens.push(ins.clone());
                next_spans.push(None);
                if let Some((orig_s, orig_e)) = span_opt
                    && let Some((s, e, rep)) =
                        onnx_span_and_replacement(sent_text, orig_s, orig_e, tok, tag)
                {
                    pass_edits.push(((s, e), rep, conf));
                }
            }
        }
    }

    (next_tokens, next_spans, pass_edits)
}

/// Suppresses noisy end-of-message period insertions (e.g. `suave -> suave.`) emitted by
/// sentence-trained GECToR models on unpunctuated chat messages, headings, or short inputs.
fn is_spurious_trailing_period(text: &str, end: usize, snippet: &str, replacement: &str) -> bool {
    let trimmed = text.trim_end();
    end == trimmed.len()
        && !snippet.ends_with('.')
        && replacement.strip_suffix('.') == Some(snippet)
}

#[allow(clippy::too_many_arguments)]
fn push_onnx_edit(
    text: &str,
    sent_offset: usize,
    edit: &CachedOnnxEdit,
    is_pt: bool,
    next_id: u64,
    report: &mut grammarcraft_rules::AnalysisReport,
    personal_dict: &PersonalDictionary,
    ignored: &IgnoredIssueSet,
) -> bool {
    let start = sent_offset.saturating_add(edit.rel_start);
    let end = sent_offset.saturating_add(edit.rel_end);
    let replacement = edit.replacement.as_str();
    let conf_p = edit.confidence_prob;
    if report
        .issues
        .iter()
        .any(|existing| existing.span.start() < end && start < existing.span.end())
    {
        return false;
    }
    let Ok(span) = TextSpan::new(text, start, end) else {
        return false;
    };
    let snippet = span.slice(text).unwrap_or("");
    if snippet == replacement
        || personal_dict.contains(snippet)
        || is_spurious_trailing_period(text, end, snippet, replacement)
    {
        return false;
    }
    if let Ok(key) = IgnoredIssueKey::new("model.gector.onnx", start, snippet)
        && ignored.is_ignored(&key)
    {
        return false;
    }
    let confidence = if conf_p >= 0.80 {
        Confidence::High
    } else if conf_p >= 0.55 {
        Confidence::Medium
    } else {
        Confidence::Low
    };
    let (title, explanation) = if is_pt {
        (
            "Correção gramatical (Transformer INT8)".to_owned(),
            format!("Substituir por `{replacement}` conforme o contexto da frase."),
        )
    } else {
        (
            "Grammar correction (INT8 Transformer)".to_owned(),
            format!("Replace with `{replacement}` based on sentence context."),
        )
    };
    report.issues.push(grammarcraft_core::Issue {
        id: IssueId::from_raw(next_id),
        rule_id: "model.gector.onnx".to_owned(),
        category: IssueCategory::SpellingAndGrammar,
        severity: Severity::Warning,
        confidence,
        span,
        title,
        explanation,
        replacements: vec![Replacement::new(replacement.to_owned())],
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_sentences_preserves_utf8_offsets_and_skips_abbreviations() {
        let text = "O Dr. João foi à reunião ontem.\nEla chegou às 10h! Tudo bem?";
        let chunks = split_sentences_with_offsets(text);
        assert_eq!(chunks.len(), 3);
        assert_eq!(chunks[0].1, "O Dr. João foi à reunião ontem.");
        assert_eq!(chunks[1].1, "Ela chegou às 10h!");
        assert_eq!(chunks[2].1, "Tudo bem?");
        for (offset, slice) in chunks {
            assert_eq!(text.get(offset..offset + slice.len()), Some(slice));
        }
    }

    #[test]
    fn suppresses_spurious_trailing_period_on_unpunctuated_chat_messages() {
        let msg = "todos estao em desenvolvimento";
        let end = msg.len();
        assert!(is_spurious_trailing_period(
            msg,
            end,
            "desenvolvimento",
            "desenvolvimento."
        ));
        assert!(!is_spurious_trailing_period(
            msg,
            end,
            "desenvolvimento",
            "desenvolvimento?"
        ));
        assert!(!is_spurious_trailing_period(
            "todos estao em desenvolvimento agora",
            "todos estao em desenvolvimento".len(),
            "desenvolvimento",
            "desenvolvimento."
        ));
    }

    #[test]
    fn apply_pass_with_spans_composes_two_passes_on_original_byte_spans() {
        let sent = "As nova funcionalidade ficou boa.";
        let toks = tokenize_gector(sent);
        let tokens0: Vec<String> = toks.iter().map(|t| t.text.clone()).collect();
        let spans0: Vec<Option<(usize, usize)>> = toks
            .iter()
            .map(|t| Some((t.byte_start, t.byte_end)))
            .collect();

        // Pass 1 edits "nova" -> "novas" and "ficou" -> "ficaram"
        let pass1 = DecodedPass {
            tags: vec![
                GectorEditTag::Keep, // $START
                GectorEditTag::Keep, // As
                GectorEditTag::Replace("novas".to_owned()),
                GectorEditTag::Keep, // funcionalidade
                GectorEditTag::Replace("ficaram".to_owned()),
                GectorEditTag::Keep, // boa
                GectorEditTag::Keep, // .
            ],
            tag_confidences: vec![1.0; 7],
            sentence_error_prob: 0.98,
            gated_by_min_error_prob: false,
        };
        let (tokens1, spans1, edits1) = apply_pass_with_spans(sent, &tokens0, &spans0, &pass1);
        assert_eq!(edits1.len(), 2);

        // Pass 2 edits "funcionalidade" -> "funcionalidades" and "boa" -> "boas"
        let pass2 = DecodedPass {
            tags: vec![
                GectorEditTag::Keep,
                GectorEditTag::Keep,
                GectorEditTag::Keep,
                GectorEditTag::Replace("funcionalidades".to_owned()),
                GectorEditTag::Keep,
                GectorEditTag::Replace("boas".to_owned()),
                GectorEditTag::Keep,
            ],
            tag_confidences: vec![1.0; 7],
            sentence_error_prob: 0.91,
            gated_by_min_error_prob: false,
        };
        let (_tokens2, _spans2, edits2) = apply_pass_with_spans(sent, &tokens1, &spans1, &pass2);
        assert_eq!(edits2.len(), 2);

        let mut composed = BTreeMap::new();
        for (span, rep, conf) in edits1.into_iter().chain(edits2) {
            composed.insert(span, (rep, conf));
        }
        assert_eq!(composed.len(), 4);
        for ((s, e), (rep, _)) in &composed {
            let orig = sent.get(*s..*e).expect("valid original span");
            assert_ne!(orig, rep.as_str());
        }
        assert_eq!(
            composed
                .get(&(toks[2].byte_start, toks[2].byte_end))
                .map(|v| v.0.as_str()),
            Some("funcionalidades")
        );
        assert_eq!(
            composed
                .get(&(toks[4].byte_start, toks[4].byte_end))
                .map(|v| v.0.as_str()),
            Some("boas")
        );
    }

    #[test]
    fn auto_discover_onnx_bundle_respects_xdg_home_fallback_and_meta_check() {
        let root =
            std::env::temp_dir().join(format!("gc-auto-discover-onnx-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);

        let xdg_dir = root.join("xdg");
        let home_dir = root.join("home");
        let xdg_pt = xdg_dir
            .join("grammarcraft")
            .join("models")
            .join("active-pt-br");
        let home_en = home_dir
            .join(".local/share")
            .join("grammarcraft")
            .join("models")
            .join("active-en-us");
        let home_missing_meta = home_dir
            .join(".local/share")
            .join("grammarcraft")
            .join("models")
            .join("incomplete-slot");

        std::fs::create_dir_all(&xdg_pt).expect("create xdg slot");
        std::fs::create_dir_all(&home_en).expect("create home slot");
        std::fs::create_dir_all(&home_missing_meta).expect("create incomplete slot");
        std::fs::write(xdg_pt.join("gector_meta.json"), "{}").expect("write xdg meta");
        std::fs::write(home_en.join("gector_meta.json"), "{}").expect("write home meta");

        // XDG_DATA_HOME takes precedence when non-empty.
        assert_eq!(
            auto_discover_onnx_bundle_in_base(
                Some(xdg_dir.clone()),
                Some(home_dir.clone()),
                "active-pt-br",
            ),
            Some(xdg_pt)
        );

        // Empty XDG_DATA_HOME falls back to $HOME/.local/share.
        assert_eq!(
            auto_discover_onnx_bundle_in_base(
                Some(PathBuf::new()),
                Some(home_dir.clone()),
                "active-en-us",
            ),
            Some(home_en.clone())
        );
        assert_eq!(
            auto_discover_onnx_bundle_in_base(None, Some(home_dir.clone()), "active-en-us"),
            Some(home_en)
        );

        // Missing gector_meta.json returns None.
        assert_eq!(
            auto_discover_onnx_bundle_in_base(None, Some(home_dir.clone()), "incomplete-slot"),
            None
        );

        // Path traversal / empty slots are rejected.
        assert_eq!(
            auto_discover_onnx_bundle_in_base(Some(xdg_dir), Some(home_dir), "../escape"),
            None
        );
        assert_eq!(
            auto_discover_onnx_bundle("nonexistent-slot-unit-test"),
            None
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn load_configured_onnx_specialists_ignores_missing_explicit_dirs_gracefully() {
        let mut session = crate::Session::new();
        let missing_pt = std::env::temp_dir().join("gc-definitely-missing-pt-onnx");
        let missing_en = std::env::temp_dir().join("gc-definitely-missing-en-onnx");
        let loaded = session.load_configured_onnx_specialists(Some(&missing_pt), Some(&missing_en));
        assert!(loaded.is_empty());
        assert!(session.loaded_onnx_specialists().is_empty());
    }
}
