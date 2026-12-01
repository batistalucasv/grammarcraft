//! Phase 3 & Phase 4 L2 GECToR artifact persistence (FP32 v1 & INT8 sparse v2),
//! `rten` ONNX two-head runner, staged training/distillation/quantization orchestration,
//! baseline-vs-hybrid F0.5 reporting, and CPU latency/memory benchmarking.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::time::Instant;

use craft_atomic::atomic_write;
use grammarcraft_core::{
    Document, Formality, IgnoredIssueSet, MAX_DOCUMENT_BYTES, PersonalDictionary, StyleGuide,
    WritingGoals,
};
use grammarcraft_rules::AnalysisEngine;
use grammarcraft_rules::edit_tags::EditF05Metrics;
use grammarcraft_rules::gector_model::{
    CompactGectorTagger, DecodedPass, DistillationConfig, GectorCalibrationConfig,
    GectorInferenceResult, QuantizedFeatureRow, QuantizedGectorTagger, StagedTrainConfig,
    decode_two_head_logits,
};
use grammarcraft_rules::synthetic::{
    CorruptionConfig, DatasetSplit, LanguageFilter, evaluate_baseline_on_frozen,
};
use rten::Model as RtenModel;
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
    model: RtenModel,
    vocab: Vec<String>,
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

    pub const fn model_bytes(&self) -> u64 {
        self.model_bytes
    }

    /// Executes a single GECToR ONNX forward pass and decodes with `keep_bias` + `min_error_prob`.
    ///
    /// Expects `edit_input` shaped `[1, seq_len, vocab_size]` (or Transformer token features when
    /// running a full exported encoder) and optional `detect_input` shaped `[1, seq_len]`.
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
