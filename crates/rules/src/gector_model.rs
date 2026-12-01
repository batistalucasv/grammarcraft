//! Clean-room local GECToR two-head edit-tagging model, staged training,
//! `Dev`-only precision calibration (`keep_bias` + `min_error_prob`), iterative inference,
//! knowledge distillation, and symmetric INT8 sparse quantization.
//!
//! Scientific references (open literature, clean-room implementation):
//! - Omelianchuk et al. (2020), *GECToR – Grammatical Error Correction: Tag, Not Rewrite*
//!   (ACL BEA Workshop 2020): dual token-level heads (edit tag classification + binary error
//!   detection), iterative inference (1–3 passes), and precision-biased inference calibration
//!   via `$KEEP` probability bias (`c_keep`) and minimum sentence error probability (`min_prob`).
//! - Hinton, Vinyals & Dean (2015), *Distilling the Knowledge in a Neural Network*:
//!   temperature-scaled soft-target knowledge distillation from teacher to compact student.
//! - Jacob et al. (2018), *Quantization and Training of Neural Networks for Efficient
//!   Integer-Arithmetic-Only Inference* (CVPR 2018): symmetric INT8 quantization (`[-127, 127]`).

use std::collections::{BTreeMap, BTreeSet};

use grammarcraft_core::{Confidence, IssueCategory, Replacement, Severity};

use crate::RawFinding;
use crate::edit_tags::{
    EditF05Metrics, GectorEditTag, GectorToken, apply_edit_pass, detokenize_gector,
    score_edit_pair, tokenize_gector,
};
use crate::synthetic::{DatasetSplit, SyntheticDataset, SyntheticSample};

/// Inference calibration parameters (tuned strictly on `Dev`, never on `FrozenTest`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GectorCalibrationConfig {
    /// Positive probability bias added to `$KEEP` to favor precision over recall (`c_keep`).
    pub keep_bias: f32,
    /// Minimum sentence-level error detection probability required before applying any edit.
    pub min_error_prob: f32,
    /// Minimum post-softmax confidence for an individual non-`$KEEP` tag.
    pub min_edit_confidence: f32,
    /// Maximum iterative inference passes (`1..=3`).
    pub max_iterations: usize,
}

impl Default for GectorCalibrationConfig {
    fn default() -> Self {
        Self {
            keep_bias: 0.15,
            min_error_prob: 0.35,
            min_edit_confidence: 0.45,
            max_iterations: 3,
        }
    }
}

/// Staged training hyperparameters (Stage 1 synthetic -> Stage 2 error focus -> Stage 3 precision mix).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StagedTrainConfig {
    pub stage1_epochs: usize,
    pub stage2_epochs: usize,
    pub stage3_epochs: usize,
    pub stage1_lr: f32,
    pub stage2_lr: f32,
    pub stage3_lr: f32,
    pub l2_decay: f32,
}

impl Default for StagedTrainConfig {
    fn default() -> Self {
        Self {
            stage1_epochs: 6,
            stage2_epochs: 4,
            stage3_epochs: 4,
            stage1_lr: 0.28,
            stage2_lr: 0.14,
            stage3_lr: 0.07,
            l2_decay: 0.0002,
        }
    }
}

/// Single step of decoded two-head logits (`edit_logits` + `detect_probs`) for one sentence.
#[derive(Debug, Clone, PartialEq)]
pub struct DecodedPass {
    pub tags: Vec<GectorEditTag>,
    pub tag_confidences: Vec<f32>,
    pub sentence_error_prob: f32,
    pub gated_by_min_error_prob: bool,
}

/// Complete iterative inference output for a sentence.
#[derive(Debug, Clone, PartialEq)]
pub struct GectorInferenceResult {
    pub source: String,
    pub corrected: String,
    pub iterations_run: usize,
    pub converged: bool,
    pub max_sentence_error_prob: f32,
    pub passes: Vec<DecodedPass>,
}

/// Serializable snapshot of a trained & calibrated compact GECToR tagger.
#[derive(Debug, Clone, PartialEq)]
pub struct CompactGectorTagger {
    pub vocab: Vec<String>,
    pub keep_index: usize,
    pub edit_weights: BTreeMap<String, Vec<f32>>,
    pub edit_bias: Vec<f32>,
    pub detect_weights: BTreeMap<String, f32>,
    pub detect_bias: f32,
    pub calibration: GectorCalibrationConfig,
    pub model_digest: u64,
}

/// Calibration summary produced by grid search on the `Dev` split.
#[derive(Debug, Clone, PartialEq)]
pub struct CalibrationReport {
    pub best_config: GectorCalibrationConfig,
    pub dev_metrics: EditF05Metrics,
    pub grid_candidates_evaluated: usize,
}

/// Training stage loss/accuracy summary.
#[derive(Debug, Clone, PartialEq)]
pub struct StageProgress {
    pub stage: u8,
    pub name: &'static str,
    pub samples_used: usize,
    pub epochs: usize,
    pub final_edit_loss: f32,
    pub final_detect_loss: f32,
}

/// Full result of staged training (`Train`) + grid calibration (`Dev`).
#[derive(Debug, Clone, PartialEq)]
pub struct TrainedGectorBundle {
    pub tagger: CompactGectorTagger,
    pub stages: Vec<StageProgress>,
    pub calibration_report: CalibrationReport,
}

/// Configuration for clean-room teacher-to-student distillation + feature pruning (Phase 4).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DistillationConfig {
    /// Softmax temperature `T >= 1.0` applied to teacher logits.
    pub temperature: f32,
    /// Blend weight `alpha in [0.0, 1.0]` on soft teacher loss vs hard label loss.
    pub alpha: f32,
    /// Number of distillation epochs over the `Train` split.
    pub epochs: usize,
    /// Student learning rate.
    pub lr: f32,
    /// L2 weight decay applied to student weights.
    pub l2_decay: f32,
    /// Maximum top-norm features kept in the distilled student.
    pub max_features: usize,
}

impl Default for DistillationConfig {
    fn default() -> Self {
        Self {
            temperature: 2.0,
            alpha: 0.5,
            epochs: 5,
            lr: 0.16,
            l2_decay: 0.0002,
            max_features: 640,
        }
    }
}

/// Summary of teacher -> pruned student knowledge distillation and `Dev` re-calibration.
#[derive(Debug, Clone, PartialEq)]
pub struct DistillationReport {
    pub teacher_features: usize,
    pub student_features: usize,
    pub final_soft_loss: f32,
    pub final_hard_loss: f32,
    pub calibration_report: CalibrationReport,
}

/// Per-feature symmetric INT8 quantized sparse row (`w_approx = scale * q`).
#[derive(Debug, Clone, PartialEq)]
pub struct QuantizedFeatureRow {
    pub scale: f32,
    pub entries: Vec<(u16, i8)>,
}

/// Memory-compact symmetric INT8 quantized GECToR tagger with sparse zero pruning (Phase 4).
#[derive(Debug, Clone, PartialEq)]
pub struct QuantizedGectorTagger {
    pub vocab: Vec<String>,
    pub keep_index: usize,
    pub edit_weights: BTreeMap<String, QuantizedFeatureRow>,
    pub edit_bias: Vec<f32>,
    pub detect_scale: f32,
    pub detect_weights: BTreeMap<String, i8>,
    pub detect_bias: f32,
    pub calibration: GectorCalibrationConfig,
    pub model_digest: u64,
}

trait TokenScorer {
    fn vocab(&self) -> &[String];
    fn keep_index(&self) -> usize;
    fn calibration(&self) -> GectorCalibrationConfig;
    fn score_tokens(&self, lang: &str, tokens: &[String]) -> (Vec<Vec<f32>>, Vec<f32>);
}

/// Decodes two-head GECToR logits (`edit_logits: [seq_len][vocab]`, `detect_probs: [seq_len]`)
/// with `keep_bias`, `min_error_prob`, and `min_edit_confidence`.
///
/// Shared by both `CompactGectorTagger` (L1) and `RtenGectorRunner` (L2 ONNX runtime).
pub fn decode_two_head_logits(
    vocab: &[String],
    keep_index: usize,
    edit_logits: &[Vec<f32>],
    detect_probs: &[f32],
    calibration: GectorCalibrationConfig,
) -> DecodedPass {
    let seq_len = edit_logits.len();
    let sentence_error_prob = detect_probs
        .iter()
        .copied()
        .fold(0.0_f32, f32::max)
        .clamp(0.0, 1.0);

    if sentence_error_prob < calibration.min_error_prob || vocab.is_empty() {
        return DecodedPass {
            tags: vec![GectorEditTag::Keep; seq_len],
            tag_confidences: vec![1.0; seq_len],
            sentence_error_prob,
            gated_by_min_error_prob: true,
        };
    }

    let mut tags = Vec::with_capacity(seq_len);
    let mut confidences = Vec::with_capacity(seq_len);

    for logits in edit_logits {
        let probs = softmax(logits);
        let (best_idx, raw_prob) = pick_calibrated_tag(&probs, keep_index, calibration.keep_bias);
        if best_idx == keep_index || raw_prob < calibration.min_edit_confidence {
            tags.push(GectorEditTag::Keep);
            confidences.push(probs.get(keep_index).copied().unwrap_or(1.0));
        } else {
            let parsed = vocab
                .get(best_idx)
                .and_then(|label| GectorEditTag::parse(label))
                .unwrap_or(GectorEditTag::Keep);
            tags.push(parsed);
            confidences.push(raw_prob);
        }
    }

    DecodedPass {
        tags,
        tag_confidences: confidences,
        sentence_error_prob,
        gated_by_min_error_prob: false,
    }
}

fn pick_calibrated_tag(probs: &[f32], keep_index: usize, keep_bias: f32) -> (usize, f32) {
    let mut best_idx = keep_index.min(probs.len().saturating_sub(1));
    let mut best_score = probs.get(best_idx).copied().unwrap_or(0.0) + keep_bias;

    for (idx, &prob) in probs.iter().enumerate() {
        let adjusted = if idx == keep_index {
            prob + keep_bias
        } else {
            prob
        };
        if adjusted > best_score {
            best_score = adjusted;
            best_idx = idx;
        }
    }
    let raw_prob = probs.get(best_idx).copied().unwrap_or(0.0);
    (best_idx, raw_prob)
}

pub fn softmax(logits: &[f32]) -> Vec<f32> {
    if logits.is_empty() {
        return Vec::new();
    }
    let max_val = logits.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let mut exps = Vec::with_capacity(logits.len());
    let mut sum = 0.0_f32;
    for &x in logits {
        let e = (x - max_val).clamp(-40.0, 0.0).exp();
        exps.push(e);
        sum += e;
    }
    if sum <= 0.0 || !sum.is_finite() {
        let uniform = 1.0 / (logits.len() as f32);
        return vec![uniform; logits.len()];
    }
    for v in &mut exps {
        *v /= sum;
    }
    exps
}

fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x.clamp(-20.0, 20.0)).exp())
}

impl CompactGectorTagger {
    /// Trains in 3 stages on `Train` split and calibrates `(keep_bias, min_error_prob)` strictly on `Dev`.
    pub fn train_and_calibrate(
        dataset: &SyntheticDataset,
        train_cfg: StagedTrainConfig,
    ) -> TrainedGectorBundle {
        let train_samples: Vec<&SyntheticSample> = dataset
            .samples
            .iter()
            .filter(|s| s.split == DatasetSplit::Train)
            .collect();
        let dev_samples: Vec<&SyntheticSample> = dataset
            .samples
            .iter()
            .filter(|s| s.split == DatasetSplit::Dev)
            .collect();

        let vocab = build_tag_vocab(&train_samples);
        let vocab_index: BTreeMap<String, usize> = vocab
            .iter()
            .enumerate()
            .map(|(i, label)| (label.clone(), i))
            .collect();

        let mut tagger = Self {
            edit_bias: vec![0.0; vocab.len()],
            vocab,
            keep_index: 0,
            edit_weights: BTreeMap::new(),
            detect_weights: BTreeMap::new(),
            detect_bias: -0.5,
            calibration: GectorCalibrationConfig::default(),
            model_digest: 0,
        };

        // Stage 1: synthetic error pre-training (error-weighted for ~90% $KEEP class imbalance).
        let corrupted_train: Vec<&SyntheticSample> = train_samples
            .iter()
            .copied()
            .filter(|s| !s.error_kinds.is_empty())
            .collect();
        let stage1_samples = if corrupted_train.is_empty() {
            &train_samples
        } else {
            &corrupted_train
        };
        let (s1_edit, s1_det) = tagger.run_sgd_stage(
            stage1_samples,
            &vocab_index,
            train_cfg.stage1_epochs,
            train_cfg.stage1_lr,
            train_cfg.l2_decay,
            3.5,
        );

        // Stage 2: contextual / multi-error refinement.
        let hard_train: Vec<&SyntheticSample> = corrupted_train
            .iter()
            .copied()
            .filter(|s| s.error_kinds.len() >= 2 || s.passes.len() > 1)
            .collect();
        let stage2_samples = if hard_train.is_empty() {
            stage1_samples
        } else {
            &hard_train
        };
        let (s2_edit, s2_det) = tagger.run_sgd_stage(
            stage2_samples,
            &vocab_index,
            train_cfg.stage2_epochs,
            train_cfg.stage2_lr,
            train_cfg.l2_decay,
            2.5,
        );

        // Stage 3: full precision-preserving fine-tuning including clean `$KEEP` sentences.
        let (s3_edit, s3_det) = tagger.run_sgd_stage(
            &train_samples,
            &vocab_index,
            train_cfg.stage3_epochs,
            train_cfg.stage3_lr,
            train_cfg.l2_decay,
            1.5,
        );

        let calibration_report = tagger.calibrate_on_dev(&dev_samples);
        tagger.calibration = calibration_report.best_config;
        tagger.recompute_digest();

        let stages = vec![
            StageProgress {
                stage: 1,
                name: "synthetic_pretrain",
                samples_used: stage1_samples.len(),
                epochs: train_cfg.stage1_epochs,
                final_edit_loss: s1_edit,
                final_detect_loss: s1_det,
            },
            StageProgress {
                stage: 2,
                name: "contextual_refinement",
                samples_used: stage2_samples.len(),
                epochs: train_cfg.stage2_epochs,
                final_edit_loss: s2_edit,
                final_detect_loss: s2_det,
            },
            StageProgress {
                stage: 3,
                name: "precision_finetune",
                samples_used: train_samples.len(),
                epochs: train_cfg.stage3_epochs,
                final_edit_loss: s3_edit,
                final_detect_loss: s3_det,
            },
        ];

        TrainedGectorBundle {
            tagger,
            stages,
            calibration_report,
        }
    }

    pub fn recompute_digest(&mut self) {
        let mut h = 0xcbf2_9ce4_8422_2325_u64;
        for label in &self.vocab {
            h = fnv_extend(h, label.as_bytes());
            h = fnv_extend(h, b"\x00");
        }
        h = fnv_extend(h, &self.calibration.keep_bias.to_bits().to_le_bytes());
        h = fnv_extend(h, &self.calibration.min_error_prob.to_bits().to_le_bytes());
        h = fnv_extend(h, &(self.edit_weights.len() as u64).to_le_bytes());
        self.model_digest = h;
    }

    fn run_sgd_stage(
        &mut self,
        samples: &[&SyntheticSample],
        vocab_index: &BTreeMap<String, usize>,
        epochs: usize,
        lr: f32,
        l2_decay: f32,
        error_weight: f32,
    ) -> (f32, f32) {
        let mut last_edit_loss = 0.0_f32;
        let mut last_detect_loss = 0.0_f32;
        let num_classes = self.vocab.len();
        if samples.is_empty() || num_classes == 0 {
            return (0.0, 0.0);
        }

        for _ in 0..epochs {
            let mut epoch_edit_loss = 0.0_f32;
            let mut epoch_detect_loss = 0.0_f32;
            let mut token_count = 0usize;

            for sample in samples {
                for pass in &sample.passes {
                    for slot in 0..=pass.source_tokens.len() {
                        let Some(tag) = pass.tags.get(slot) else {
                            continue;
                        };
                        let target_idx = vocab_index
                            .get(&tag.as_label())
                            .copied()
                            .unwrap_or(self.keep_index);
                        let is_error = if target_idx == self.keep_index {
                            0.0_f32
                        } else {
                            1.0_f32
                        };
                        let sample_w = if target_idx == self.keep_index {
                            0.4_f32
                        } else {
                            error_weight
                        };
                        let feats = extract_token_features(&sample.lang, &pass.source_tokens, slot);
                        let (e_loss, d_loss) =
                            self.sgd_step(&feats, target_idx, is_error, lr * sample_w, l2_decay);
                        epoch_edit_loss += e_loss;
                        epoch_detect_loss += d_loss;
                        token_count += 1;
                    }
                }
            }

            if token_count > 0 {
                last_edit_loss = epoch_edit_loss / (token_count as f32);
                last_detect_loss = epoch_detect_loss / (token_count as f32);
            }
        }
        (last_edit_loss, last_detect_loss)
    }

    fn sgd_step(
        &mut self,
        features: &[String],
        target_idx: usize,
        is_error: f32,
        lr: f32,
        l2_decay: f32,
    ) -> (f32, f32) {
        let num_classes = self.vocab.len();
        let (logits, det_logit) = self.score_features(features);
        let probs = softmax(&logits);
        let det_prob = sigmoid(det_logit);

        let target_prob = probs.get(target_idx).copied().unwrap_or(1e-6).max(1e-6);
        let edit_loss = -target_prob.ln();
        let det_loss = -(is_error * det_prob.max(1e-6).ln()
            + (1.0 - is_error) * (1.0 - det_prob).max(1e-6).ln());

        let mut grad_edit = probs;
        if let Some(g) = grad_edit.get_mut(target_idx) {
            *g -= 1.0;
        }
        let grad_det = det_prob - is_error;
        let feat_scale = lr / (features.len().max(1) as f32).sqrt();

        for (b, &g) in self.edit_bias.iter_mut().zip(grad_edit.iter()) {
            *b -= feat_scale * 0.5 * g;
        }
        self.detect_bias -= feat_scale * 0.5 * grad_det;

        for feat in features {
            let weights = self
                .edit_weights
                .entry(feat.clone())
                .or_insert_with(|| vec![0.0; num_classes]);
            for (w, &g) in weights.iter_mut().zip(grad_edit.iter()) {
                *w = *w * (1.0 - feat_scale * l2_decay) - feat_scale * g;
            }
            let dw = self.detect_weights.entry(feat.clone()).or_insert(0.0);
            *dw = *dw * (1.0 - feat_scale * l2_decay) - feat_scale * grad_det;
        }

        (edit_loss, det_loss)
    }

    /// Evaluates calibration grid strictly on `Dev` split to maximize edit-based F0.5.
    fn calibrate_on_dev(&self, dev_samples: &[&SyntheticSample]) -> CalibrationReport {
        const KEEP_BIASES: &[f32] = &[0.0, 0.05, 0.10, 0.15, 0.25, 0.35, 0.50];
        const MIN_ERR_PROBS: &[f32] = &[0.15, 0.25, 0.35, 0.45, 0.55, 0.65];

        let mut best_cfg = self.calibration;
        let mut best_metrics = EditF05Metrics::default();
        let mut evaluated = 0usize;

        for &keep_bias in KEEP_BIASES {
            for &min_error_prob in MIN_ERR_PROBS {
                let candidate = GectorCalibrationConfig {
                    keep_bias,
                    min_error_prob,
                    min_edit_confidence: self.calibration.min_edit_confidence,
                    max_iterations: self.calibration.max_iterations,
                };
                let metrics = self.evaluate_samples(dev_samples, candidate);
                evaluated += 1;
                if is_better_calibration(metrics, candidate, best_metrics, best_cfg) {
                    best_metrics = metrics;
                    best_cfg = candidate;
                }
            }
        }

        CalibrationReport {
            best_config: best_cfg,
            dev_metrics: best_metrics,
            grid_candidates_evaluated: evaluated,
        }
    }

    pub fn evaluate_samples(
        &self,
        samples: &[&SyntheticSample],
        calibration: GectorCalibrationConfig,
    ) -> EditF05Metrics {
        let mut tp = 0usize;
        let mut fp = 0usize;
        let mut fn_count = 0usize;
        for sample in samples {
            let inferred =
                self.infer_with_config(&sample.corrupted_text, &sample.lang, calibration);
            let (s_tp, s_fp, s_fn) = score_edit_pair(
                &sample.corrupted_text,
                &inferred.corrected,
                &sample.clean_text,
            );
            tp += s_tp;
            fp += s_fp;
            fn_count += s_fn;
        }
        EditF05Metrics::from_counts(tp, fp, fn_count)
    }

    /// Runs iterative GECToR inference (`1..=max_iterations`) using the tagger's active calibration.
    pub fn infer_sentence(&self, text: &str, lang: &str) -> GectorInferenceResult {
        self.infer_with_config(text, lang, self.calibration)
    }

    pub fn infer_with_config(
        &self,
        text: &str,
        lang: &str,
        calibration: GectorCalibrationConfig,
    ) -> GectorInferenceResult {
        infer_with_scorer(self, text, lang, calibration)
    }

    /// Produces `RawFinding` edits for a single sentence so `AnalysisEngine` can fuse them
    /// under `Spelling > Rule > Model` priority.
    pub(crate) fn findings_for_sentence(&self, sent_text: &str, lang: &str) -> Vec<RawFinding> {
        findings_with_scorer(self, sent_text, lang)
    }

    /// Estimates heap memory used by this FP32 tagger (weights, keys, vocab, biases).
    pub fn estimated_memory_bytes(&self) -> usize {
        let vocab_bytes: usize = self
            .vocab
            .iter()
            .map(|s| s.capacity() + std::mem::size_of::<String>())
            .sum();
        let edit_bytes: usize = self
            .edit_weights
            .iter()
            .map(|(k, v)| {
                k.capacity()
                    + std::mem::size_of::<String>()
                    + v.capacity() * std::mem::size_of::<f32>()
                    + std::mem::size_of::<Vec<f32>>()
            })
            .sum();
        let detect_bytes: usize = self
            .detect_weights
            .keys()
            .map(|k| k.capacity() + std::mem::size_of::<String>() + std::mem::size_of::<f32>())
            .sum();
        let bias_bytes = self.edit_bias.capacity() * std::mem::size_of::<f32>();
        std::mem::size_of::<Self>() + vocab_bytes + edit_bytes + detect_bytes + bias_bytes
    }

    /// Distills this FP32 teacher into a feature-pruned student using temperature-scaled soft
    /// targets blended with ground-truth labels on `Train`, then re-calibrates on `Dev`.
    pub fn distill_student(
        &self,
        dataset: &SyntheticDataset,
        cfg: DistillationConfig,
    ) -> (Self, DistillationReport) {
        let train_samples: Vec<&SyntheticSample> = dataset
            .samples
            .iter()
            .filter(|s| s.split == DatasetSplit::Train)
            .collect();
        let dev_samples: Vec<&SyntheticSample> = dataset
            .samples
            .iter()
            .filter(|s| s.split == DatasetSplit::Dev)
            .collect();

        let kept_features = select_top_features(self, cfg.max_features.max(1));
        let mut student = Self {
            vocab: self.vocab.clone(),
            keep_index: self.keep_index,
            edit_weights: BTreeMap::new(),
            edit_bias: self.edit_bias.clone(),
            detect_weights: BTreeMap::new(),
            detect_bias: self.detect_bias,
            calibration: self.calibration,
            model_digest: 0,
        };
        for feat in &kept_features {
            if let Some(w) = self.edit_weights.get(feat) {
                student.edit_weights.insert(feat.clone(), w.clone());
            }
            if let Some(&dw) = self.detect_weights.get(feat) {
                student.detect_weights.insert(feat.clone(), dw);
            }
        }

        let vocab_index: BTreeMap<String, usize> = self
            .vocab
            .iter()
            .enumerate()
            .map(|(i, label)| (label.clone(), i))
            .collect();
        let (final_soft_loss, final_hard_loss) =
            student.run_distill_epochs(self, &train_samples, &vocab_index, &kept_features, cfg);

        let calibration_report = student.calibrate_on_dev(&dev_samples);
        student.calibration = calibration_report.best_config;
        student.recompute_digest();

        let report = DistillationReport {
            teacher_features: self.edit_weights.len(),
            student_features: student.edit_weights.len(),
            final_soft_loss,
            final_hard_loss,
            calibration_report,
        };
        (student, report)
    }

    fn run_distill_epochs(
        &mut self,
        teacher: &Self,
        samples: &[&SyntheticSample],
        vocab_index: &BTreeMap<String, usize>,
        allowed_features: &BTreeSet<String>,
        cfg: DistillationConfig,
    ) -> (f32, f32) {
        let temp = cfg.temperature.max(1.0);
        let alpha = cfg.alpha.clamp(0.0, 1.0);
        let mut last_soft = 0.0_f32;
        let mut last_hard = 0.0_f32;
        if samples.is_empty() || self.vocab.is_empty() {
            return (0.0, 0.0);
        }

        for _ in 0..cfg.epochs {
            let mut sum_soft = 0.0_f32;
            let mut sum_hard = 0.0_f32;
            let mut count = 0usize;
            for sample in samples {
                for pass in &sample.passes {
                    for slot in 0..=pass.source_tokens.len() {
                        let Some(tag) = pass.tags.get(slot) else {
                            continue;
                        };
                        let target_idx = vocab_index
                            .get(&tag.as_label())
                            .copied()
                            .unwrap_or(self.keep_index);
                        let is_error = if target_idx == self.keep_index {
                            0.0_f32
                        } else {
                            1.0_f32
                        };
                        let all_feats =
                            extract_token_features(&sample.lang, &pass.source_tokens, slot);
                        let (t_logits, t_det_logit) = teacher.score_features(&all_feats);
                        let student_feats: Vec<String> = all_feats
                            .into_iter()
                            .filter(|f| allowed_features.contains(f))
                            .collect();
                        let sample_w = if target_idx == self.keep_index {
                            0.5_f32
                        } else {
                            2.5_f32
                        };
                        let (s_loss, h_loss) = self.distill_step(
                            &student_feats,
                            &t_logits,
                            sigmoid(t_det_logit),
                            target_idx,
                            is_error,
                            temp,
                            alpha,
                            cfg.lr * sample_w,
                            cfg.l2_decay,
                        );
                        sum_soft += s_loss;
                        sum_hard += h_loss;
                        count += 1;
                    }
                }
            }
            if count > 0 {
                last_soft = sum_soft / (count as f32);
                last_hard = sum_hard / (count as f32);
            }
        }
        (last_soft, last_hard)
    }

    #[allow(clippy::too_many_arguments)]
    fn distill_step(
        &mut self,
        features: &[String],
        teacher_logits: &[f32],
        teacher_det_prob: f32,
        target_idx: usize,
        is_error: f32,
        temp: f32,
        alpha: f32,
        lr: f32,
        l2_decay: f32,
    ) -> (f32, f32) {
        let num_classes = self.vocab.len();
        let (student_logits, student_det_logit) = self.score_features(features);
        let student_probs = softmax(&student_logits);
        let student_det_prob = sigmoid(student_det_logit);

        let t_scaled: Vec<f32> = teacher_logits.iter().map(|&x| x / temp).collect();
        let s_scaled: Vec<f32> = student_logits.iter().map(|&x| x / temp).collect();
        let t_soft = softmax(&t_scaled);
        let s_soft = softmax(&s_scaled);

        let hard_loss = -student_probs
            .get(target_idx)
            .copied()
            .unwrap_or(1e-6)
            .max(1e-6)
            .ln();
        let soft_loss: f32 = t_soft
            .iter()
            .zip(s_soft.iter())
            .map(|(&tp, &sp)| -tp * sp.max(1e-6).ln())
            .sum();

        let mut grad_edit = vec![0.0_f32; num_classes];
        for i in 0..num_classes {
            let hard_g = student_probs[i] - if i == target_idx { 1.0 } else { 0.0 };
            let soft_g = (s_soft[i] - t_soft[i]) * temp;
            grad_edit[i] = (1.0 - alpha) * hard_g + alpha * soft_g;
        }
        let target_det = (1.0 - alpha) * is_error + alpha * teacher_det_prob;
        let grad_det = student_det_prob - target_det;
        let feat_scale = lr / (features.len().max(1) as f32).sqrt();

        for (b, &g) in self.edit_bias.iter_mut().zip(grad_edit.iter()) {
            *b -= feat_scale * 0.5 * g;
        }
        self.detect_bias -= feat_scale * 0.5 * grad_det;

        for feat in features {
            let weights = self
                .edit_weights
                .entry(feat.clone())
                .or_insert_with(|| vec![0.0; num_classes]);
            for (w, &g) in weights.iter_mut().zip(grad_edit.iter()) {
                *w = *w * (1.0 - feat_scale * l2_decay) - feat_scale * g;
            }
            let dw = self.detect_weights.entry(feat.clone()).or_insert(0.0);
            *dw = *dw * (1.0 - feat_scale * l2_decay) - feat_scale * grad_det;
        }

        (soft_loss, hard_loss)
    }

    /// Converts FP32 weights into symmetric per-feature INT8 sparse weights (`[-127, 127]`),
    /// pruning weights with `|w| < min_weight_abs` or quantized magnitude `0`.
    pub fn quantize_int8(&self, min_weight_abs: f32) -> QuantizedGectorTagger {
        let threshold = min_weight_abs.max(0.0);
        let mut q_edit = BTreeMap::new();
        for (feat, weights) in &self.edit_weights {
            let max_abs = weights
                .iter()
                .copied()
                .map(f32::abs)
                .fold(0.0_f32, f32::max);
            if max_abs <= threshold || max_abs <= 1e-7 {
                continue;
            }
            let scale = max_abs / 127.0;
            let mut entries = Vec::new();
            for (idx, &w) in weights.iter().enumerate() {
                if w.abs() < threshold {
                    continue;
                }
                let q = quantize_scalar_i8(w, scale);
                if q != 0
                    && let Ok(col) = u16::try_from(idx)
                {
                    entries.push((col, q));
                }
            }
            if !entries.is_empty() {
                q_edit.insert(feat.clone(), QuantizedFeatureRow { scale, entries });
            }
        }

        let max_det_abs = self
            .detect_weights
            .values()
            .copied()
            .map(f32::abs)
            .fold(0.0_f32, f32::max);
        let detect_scale = if max_det_abs > 1e-7 {
            max_det_abs / 127.0
        } else {
            1.0
        };
        let mut q_detect = BTreeMap::new();
        for (feat, &w) in &self.detect_weights {
            if w.abs() < threshold {
                continue;
            }
            let q = quantize_scalar_i8(w, detect_scale);
            if q != 0 {
                q_detect.insert(feat.clone(), q);
            }
        }

        let mut quantized = QuantizedGectorTagger {
            vocab: self.vocab.clone(),
            keep_index: self.keep_index,
            edit_weights: q_edit,
            edit_bias: self.edit_bias.clone(),
            detect_scale,
            detect_weights: q_detect,
            detect_bias: self.detect_bias,
            calibration: self.calibration,
            model_digest: 0,
        };
        quantized.recompute_digest();
        quantized
    }

    fn score_tokens(&self, lang: &str, tokens: &[String]) -> (Vec<Vec<f32>>, Vec<f32>) {
        let mut edit_logits = Vec::with_capacity(tokens.len() + 1);
        let mut detect_probs = Vec::with_capacity(tokens.len() + 1);
        for slot in 0..=tokens.len() {
            let feats = extract_token_features(lang, tokens, slot);
            let (logits, det_logit) = self.score_features(&feats);
            edit_logits.push(logits);
            detect_probs.push(sigmoid(det_logit));
        }
        (edit_logits, detect_probs)
    }

    fn score_features(&self, features: &[String]) -> (Vec<f32>, f32) {
        let mut logits = self.edit_bias.clone();
        let mut det = self.detect_bias;
        for feat in features {
            if let Some(weights) = self.edit_weights.get(feat) {
                for (acc, &w) in logits.iter_mut().zip(weights.iter()) {
                    *acc += w;
                }
            }
            if let Some(&dw) = self.detect_weights.get(feat) {
                det += dw;
            }
        }
        (logits, det)
    }
}

impl TokenScorer for CompactGectorTagger {
    fn vocab(&self) -> &[String] {
        &self.vocab
    }

    fn keep_index(&self) -> usize {
        self.keep_index
    }

    fn calibration(&self) -> GectorCalibrationConfig {
        self.calibration
    }

    fn score_tokens(&self, lang: &str, tokens: &[String]) -> (Vec<Vec<f32>>, Vec<f32>) {
        Self::score_tokens(self, lang, tokens)
    }
}

impl QuantizedGectorTagger {
    /// Builds the default clean-room PT-BR + EN distilled & INT8-quantized local GECToR tagger
    /// directly from the built-in seed corpus (`wasm32`-clean, deterministic, zero network).
    pub fn builtin_default() -> Self {
        let seeds = crate::synthetic::builtin_seed_sentences();
        let dataset = crate::synthetic::generate_synthetic_dataset(
            &seeds,
            &crate::synthetic::CorruptionConfig::default(),
        );
        let bundle =
            CompactGectorTagger::train_and_calibrate(&dataset, StagedTrainConfig::default());
        let (student, _) = bundle
            .tagger
            .distill_student(&dataset, DistillationConfig::default());
        student.quantize_int8(0.01)
    }

    pub fn recompute_digest(&mut self) {
        let mut h = 0xcbf2_9ce4_8422_2325_u64;
        h = fnv_extend(h, b"int8-v2:");
        for label in &self.vocab {
            h = fnv_extend(h, label.as_bytes());
            h = fnv_extend(h, b"\x00");
        }
        h = fnv_extend(h, &self.calibration.keep_bias.to_bits().to_le_bytes());
        h = fnv_extend(h, &self.calibration.min_error_prob.to_bits().to_le_bytes());
        h = fnv_extend(h, &(self.edit_weights.len() as u64).to_le_bytes());
        h = fnv_extend(h, &(self.non_zero_edit_entries() as u64).to_le_bytes());
        self.model_digest = h;
    }

    pub fn non_zero_edit_entries(&self) -> usize {
        self.edit_weights.values().map(|r| r.entries.len()).sum()
    }

    pub fn estimated_memory_bytes(&self) -> usize {
        let vocab_bytes: usize = self
            .vocab
            .iter()
            .map(|s| s.capacity() + std::mem::size_of::<String>())
            .sum();
        let edit_bytes: usize = self
            .edit_weights
            .iter()
            .map(|(k, row)| {
                k.capacity()
                    + std::mem::size_of::<String>()
                    + std::mem::size_of::<QuantizedFeatureRow>()
                    + row.entries.capacity() * std::mem::size_of::<(u16, i8)>()
            })
            .sum();
        let detect_bytes: usize = self
            .detect_weights
            .keys()
            .map(|k| k.capacity() + std::mem::size_of::<String>() + std::mem::size_of::<i8>())
            .sum();
        let bias_bytes = self.edit_bias.capacity() * std::mem::size_of::<f32>();
        std::mem::size_of::<Self>() + vocab_bytes + edit_bytes + detect_bytes + bias_bytes
    }

    pub fn infer_sentence(&self, text: &str, lang: &str) -> GectorInferenceResult {
        self.infer_with_config(text, lang, self.calibration)
    }

    pub fn infer_with_config(
        &self,
        text: &str,
        lang: &str,
        calibration: GectorCalibrationConfig,
    ) -> GectorInferenceResult {
        infer_with_scorer(self, text, lang, calibration)
    }

    pub fn evaluate_samples(
        &self,
        samples: &[&SyntheticSample],
        calibration: GectorCalibrationConfig,
    ) -> EditF05Metrics {
        let mut tp = 0usize;
        let mut fp = 0usize;
        let mut fn_count = 0usize;
        for sample in samples {
            let inferred =
                self.infer_with_config(&sample.corrupted_text, &sample.lang, calibration);
            let (s_tp, s_fp, s_fn) = score_edit_pair(
                &sample.corrupted_text,
                &inferred.corrected,
                &sample.clean_text,
            );
            tp += s_tp;
            fp += s_fp;
            fn_count += s_fn;
        }
        EditF05Metrics::from_counts(tp, fp, fn_count)
    }

    pub(crate) fn findings_for_sentence(&self, sent_text: &str, lang: &str) -> Vec<RawFinding> {
        findings_with_scorer(self, sent_text, lang)
    }

    fn score_tokens(&self, lang: &str, tokens: &[String]) -> (Vec<Vec<f32>>, Vec<f32>) {
        let mut edit_logits = Vec::with_capacity(tokens.len() + 1);
        let mut detect_probs = Vec::with_capacity(tokens.len() + 1);
        for slot in 0..=tokens.len() {
            let feats = extract_token_features(lang, tokens, slot);
            let (logits, det_logit) = self.score_features(&feats);
            edit_logits.push(logits);
            detect_probs.push(sigmoid(det_logit));
        }
        (edit_logits, detect_probs)
    }

    fn score_features(&self, features: &[String]) -> (Vec<f32>, f32) {
        let mut logits = self.edit_bias.clone();
        let mut det = self.detect_bias;
        for feat in features {
            if let Some(row) = self.edit_weights.get(feat) {
                for &(col, q) in &row.entries {
                    if let Some(acc) = logits.get_mut(usize::from(col)) {
                        *acc += f32::from(q) * row.scale;
                    }
                }
            }
            if let Some(&q_det) = self.detect_weights.get(feat) {
                det += f32::from(q_det) * self.detect_scale;
            }
        }
        (logits, det)
    }
}

impl TokenScorer for QuantizedGectorTagger {
    fn vocab(&self) -> &[String] {
        &self.vocab
    }

    fn keep_index(&self) -> usize {
        self.keep_index
    }

    fn calibration(&self) -> GectorCalibrationConfig {
        self.calibration
    }

    fn score_tokens(&self, lang: &str, tokens: &[String]) -> (Vec<Vec<f32>>, Vec<f32>) {
        Self::score_tokens(self, lang, tokens)
    }
}

fn infer_with_scorer<S: TokenScorer>(
    scorer: &S,
    text: &str,
    lang: &str,
    calibration: GectorCalibrationConfig,
) -> GectorInferenceResult {
    let max_iters = calibration.max_iterations.clamp(1, 3);
    let mut current: Vec<String> = tokenize_gector(text).into_iter().map(|t| t.text).collect();
    let mut passes = Vec::new();
    let mut converged = false;
    let mut max_err_prob = 0.0_f32;

    for _ in 0..max_iters {
        let (edit_logits, detect_probs) = scorer.score_tokens(lang, &current);
        let decoded = decode_two_head_logits(
            scorer.vocab(),
            scorer.keep_index(),
            &edit_logits,
            &detect_probs,
            calibration,
        );
        max_err_prob = max_err_prob.max(decoded.sentence_error_prob);
        let all_keep = decoded.tags.iter().all(GectorEditTag::is_keep);
        let next = apply_edit_pass(&current, &decoded.tags);
        passes.push(decoded);
        if all_keep || next == current {
            converged = true;
            break;
        }
        current = next;
    }

    GectorInferenceResult {
        source: text.to_owned(),
        corrected: detokenize_gector(&current),
        iterations_run: passes.len(),
        converged,
        max_sentence_error_prob: max_err_prob,
        passes,
    }
}

fn findings_with_scorer<S: TokenScorer>(
    scorer: &S,
    sent_text: &str,
    lang: &str,
) -> Vec<RawFinding> {
    let tokens = tokenize_gector(sent_text);
    if tokens.is_empty() {
        return Vec::new();
    }
    let surface: Vec<String> = tokens.iter().map(|t| t.text.clone()).collect();
    let (edit_logits, detect_probs) = scorer.score_tokens(lang, &surface);
    let decoded = decode_two_head_logits(
        scorer.vocab(),
        scorer.keep_index(),
        &edit_logits,
        &detect_probs,
        scorer.calibration(),
    );
    if decoded.gated_by_min_error_prob {
        return Vec::new();
    }

    let is_pt = lang.starts_with("pt");
    let mut findings = Vec::new();

    // Slot 0 ($START) leading insertion attaches to the first surface token.
    if let Some(GectorEditTag::Append(inserted)) = decoded.tags.first()
        && let Some(first_tok) = tokens.first()
    {
        let conf = decoded.tag_confidences.first().copied().unwrap_or(0.5);
        let rep = format!("{inserted} {}", first_tok.text);
        findings.push(build_model_finding(
            first_tok.byte_start,
            first_tok.byte_end,
            rep,
            &GectorEditTag::Append(inserted.clone()),
            conf,
            is_pt,
        ));
    }

    for idx in 0..tokens.len() {
        let Some(tag) = decoded.tags.get(idx + 1) else {
            continue;
        };
        if tag.is_keep() {
            continue;
        }
        let conf = decoded.tag_confidences.get(idx + 1).copied().unwrap_or(0.5);
        if let Some((start, end, replacement)) =
            span_and_replacement_for_tag(sent_text, &tokens, idx, tag)
        {
            findings.push(build_model_finding(
                start,
                end,
                replacement,
                tag,
                conf,
                is_pt,
            ));
        }
    }
    findings
}

fn quantize_scalar_i8(value: f32, scale: f32) -> i8 {
    if scale <= 1e-12 || !value.is_finite() {
        return 0;
    }
    let scaled = (value / scale).round().clamp(-127.0, 127.0);
    scaled as i8
}

fn select_top_features(teacher: &CompactGectorTagger, max_features: usize) -> BTreeSet<String> {
    let mut scored: Vec<(f32, &String)> = teacher
        .edit_weights
        .iter()
        .map(|(feat, weights)| {
            let edit_energy: f32 = weights.iter().map(|w| w * w).sum();
            let det_w = teacher.detect_weights.get(feat).copied().unwrap_or(0.0);
            (edit_energy + det_w * det_w, feat)
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(b.1)));
    scored
        .into_iter()
        .take(max_features)
        .map(|(_, feat)| feat.clone())
        .collect()
}

fn span_and_replacement_for_tag(
    sent_text: &str,
    tokens: &[GectorToken],
    idx: usize,
    tag: &GectorEditTag,
) -> Option<(usize, usize, String)> {
    let tok = tokens.get(idx)?;
    match tag {
        GectorEditTag::Keep => None,
        GectorEditTag::Replace(rep) => Some((tok.byte_start, tok.byte_end, rep.clone())),
        GectorEditTag::Transform(tr) => {
            let rep = tr.apply(&tok.text)?;
            Some((tok.byte_start, tok.byte_end, rep))
        }
        GectorEditTag::Delete => {
            // Remove leading whitespace before the deleted token if present so spacing stays clean.
            let mut start = tok.byte_start;
            if start > 0 && sent_text.as_bytes().get(start - 1) == Some(&b' ') {
                start -= 1;
            }
            Some((start, tok.byte_end, String::new()))
        }
        GectorEditTag::Append(ins) => {
            let is_punct = matches!(ins.as_str(), "." | "," | ";" | ":" | "!" | "?" | ")");
            let rep = if is_punct {
                format!("{}{ins}", tok.text)
            } else {
                format!("{} {ins}", tok.text)
            };
            Some((tok.byte_start, tok.byte_end, rep))
        }
    }
}

fn build_model_finding(
    rel_start: usize,
    rel_end: usize,
    replacement: String,
    tag: &GectorEditTag,
    confidence_prob: f32,
    is_pt: bool,
) -> RawFinding {
    let confidence = if confidence_prob >= 0.80 {
        Confidence::High
    } else if confidence_prob >= 0.55 {
        Confidence::Medium
    } else {
        Confidence::Low
    };
    let (title, explanation) = explain_model_edit(tag, &replacement, is_pt);
    RawFinding {
        rule_id: "model.gector",
        category: IssueCategory::SpellingAndGrammar,
        severity: Severity::Warning,
        confidence,
        rel_start,
        rel_end,
        title,
        explanation,
        replacements: vec![Replacement::new(replacement)],
    }
}

fn explain_model_edit(tag: &GectorEditTag, replacement: &str, is_pt: bool) -> (String, String) {
    match tag {
        GectorEditTag::Delete => {
            if is_pt {
                (
                    "Palavra repetida ou sobrando".to_owned(),
                    "O modelo local de edição sugere remover este termo para corrigir a frase."
                        .to_owned(),
                )
            } else {
                (
                    "Redundant word".to_owned(),
                    "The local edit-tagging model suggests removing this repeated or extraneous token."
                        .to_owned(),
                )
            }
        }
        GectorEditTag::Transform(_) => {
            if is_pt {
                (
                    "Flexão ou maiúscula".to_owned(),
                    format!("Ajuste morfológico ou de capitalização sugerido: `{replacement}`."),
                )
            } else {
                (
                    "Casing or inflection".to_owned(),
                    format!("Suggested casing or morphological adjustment: `{replacement}`."),
                )
            }
        }
        GectorEditTag::Append(_) => {
            if is_pt {
                (
                    "Termo ou pontuação ausente".to_owned(),
                    format!("Inserir complemento sugerido pelo modelo local: `{replacement}`."),
                )
            } else {
                (
                    "Missing token or punctuation".to_owned(),
                    format!("Insert suggested token or punctuation: `{replacement}`."),
                )
            }
        }
        GectorEditTag::Replace(_) | GectorEditTag::Keep => {
            if is_pt {
                (
                    "Correção contextual (modelo local)".to_owned(),
                    format!("Substituir por `{replacement}` conforme o contexto da sentença."),
                )
            } else {
                (
                    "Contextual correction (local model)".to_owned(),
                    format!("Replace with `{replacement}` based on sentence context."),
                )
            }
        }
    }
}

fn build_tag_vocab(train_samples: &[&SyntheticSample]) -> Vec<String> {
    let mut extras = BTreeSet::new();
    for sample in train_samples {
        for pass in &sample.passes {
            for tag in &pass.tags {
                let label = tag.as_label();
                if label != "$KEEP" && label != "$DELETE" {
                    extras.insert(label);
                }
            }
        }
    }
    let mut vocab = Vec::with_capacity(2 + extras.len());
    vocab.push("$KEEP".to_owned());
    vocab.push("$DELETE".to_owned());
    vocab.extend(extras);
    vocab
}

fn extract_token_features(lang: &str, tokens: &[String], slot: usize) -> Vec<String> {
    let lang_code = if lang.starts_with("pt") { "pt" } else { "en" };
    let mut feats = Vec::with_capacity(14);
    feats.push(format!("lang={lang_code}"));

    if slot == 0 {
        feats.push("pos=start".to_owned());
        if let Some(first) = tokens.first() {
            feats.push(format!("next={}", first.to_lowercase()));
            feats.push(format!("lang={lang_code}|start|{}", first.to_lowercase()));
        }
        return feats;
    }

    let idx = slot - 1;
    let Some(tok) = tokens.get(idx) else {
        return feats;
    };
    let lower = tok.to_lowercase();
    feats.push(format!("w0={lower}"));
    feats.push(format!("lang={lang_code}|w0={lower}"));
    if tok != &lower {
        feats.push(format!("s0={tok}"));
    }
    if idx == 0 {
        feats.push("pos=first".to_owned());
        if tok.chars().next().is_some_and(char::is_lowercase) {
            feats.push("first_lower=1".to_owned());
        }
    }
    if idx + 1 == tokens.len() {
        feats.push("pos=last".to_owned());
    }
    if let Some(prev) = idx.checked_sub(1).and_then(|p| tokens.get(p)) {
        let p_low = prev.to_lowercase();
        feats.push(format!("p1={p_low}|w0={lower}"));
        if p_low == lower {
            feats.push("dup_prev=1".to_owned());
        }
    }
    if let Some(next) = tokens.get(idx + 1) {
        let n_low = next.to_lowercase();
        feats.push(format!("w0={lower}|n1={n_low}"));
        if n_low == lower {
            feats.push("dup_next=1".to_owned());
        }
    }
    let chars: Vec<char> = lower.chars().collect();
    if chars.len() >= 4 {
        let suf: String = chars[chars.len() - 2..].iter().collect();
        feats.push(format!("suf2={suf}"));
    }
    if lower.contains('\'') {
        feats.push("has_apos=1".to_owned());
    }
    feats
}

fn is_better_calibration(
    cand_m: EditF05Metrics,
    cand_cfg: GectorCalibrationConfig,
    best_m: EditF05Metrics,
    best_cfg: GectorCalibrationConfig,
) -> bool {
    const EPS: f64 = 1e-6;
    if cand_m.f05 > best_m.f05 + EPS {
        return true;
    }
    if (cand_m.f05 - best_m.f05).abs() <= EPS {
        if cand_m.precision > best_m.precision + EPS {
            return true;
        }
        if (cand_m.precision - best_m.precision).abs() <= EPS
            && cand_cfg.keep_bias > best_cfg.keep_bias
        {
            return true;
        }
    }
    false
}

fn fnv_extend(mut hash: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}
