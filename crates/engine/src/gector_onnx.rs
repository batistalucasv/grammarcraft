//! Phase 3 L2 GECToR artifact persistence, `rten` ONNX two-head runner,
//! staged training/calibration orchestration, and baseline-vs-hybrid F0.5 reporting.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use craft_atomic::atomic_write;
use grammarcraft_core::MAX_DOCUMENT_BYTES;
use grammarcraft_rules::AnalysisEngine;
use grammarcraft_rules::edit_tags::EditF05Metrics;
use grammarcraft_rules::gector_model::{
    CompactGectorTagger, DecodedPass, GectorCalibrationConfig, GectorInferenceResult,
    StagedTrainConfig, decode_two_head_logits,
};
use grammarcraft_rules::synthetic::{
    CorruptionConfig, LanguageFilter, evaluate_baseline_on_frozen,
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
    Ok(json!({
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
    }))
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
