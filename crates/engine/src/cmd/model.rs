//! Local GECToR training, quantization, latency benchmarking, and inference handlers.

use serde_json::{Value, json};

use super::p;
use crate::{CmdError, CmdResult, Session};

pub(super) fn model_train_calibrate(session: &mut Session, params: &Value) -> CmdResult {
    p::require_object_or_empty(params)?;
    let filter = crate::dataset::parse_language_filter(p::opt_str(params, "lang")?)?;
    let defaults = grammarcraft_rules::synthetic::CorruptionConfig::default();
    let seed = p::opt_u64(params, "seed")?.unwrap_or(defaults.seed);
    let variants = p::opt_u64(params, "variants")?
        .and_then(|v| usize::try_from(v).ok())
        .unwrap_or(defaults.variants_per_sentence)
        .clamp(1, 6);
    let activate = p::opt_bool(params, "activate")?.unwrap_or(false);
    let (tagger, _artifact, mut report) =
        crate::gector_onnx::train_calibrate_and_eval(filter, seed, variants);
    if activate {
        session.set_gector_tagger(Some(tagger));
        session.ai.selected_profile = crate::LocalModelProfile::GectorCompactInt8;
    }
    if let Some(obj) = report.as_object_mut() {
        obj.insert("activated".to_owned(), json!(activate));
    }
    Ok(report)
}

pub(super) fn model_quantize(session: &mut Session, params: &Value) -> CmdResult {
    p::require_object_or_empty(params)?;
    let filter = crate::dataset::parse_language_filter(p::opt_str(params, "lang")?)?;
    let defaults = grammarcraft_rules::synthetic::CorruptionConfig::default();
    let seed = p::opt_u64(params, "seed")?.unwrap_or(defaults.seed);
    let variants = p::opt_u64(params, "variants")?
        .and_then(|v| usize::try_from(v).ok())
        .unwrap_or(defaults.variants_per_sentence)
        .clamp(1, 6);
    let max_features = p::opt_u64(params, "max_features")?
        .and_then(|v| usize::try_from(v).ok())
        .unwrap_or(640)
        .clamp(32, 4_096);
    let min_weight_abs = p::opt_f64(params, "min_weight_abs")?.unwrap_or(0.01);
    if !min_weight_abs.is_finite() || min_weight_abs < 0.0 {
        return Err(CmdError::Params(
            "`min_weight_abs` must be a finite non-negative number".to_owned(),
        ));
    }
    let activate = p::opt_bool(params, "activate")?.unwrap_or(false);
    let (quantized, _artifact, mut report) = crate::gector_onnx::distill_and_quantize_report(
        filter,
        seed,
        variants,
        max_features,
        min_weight_abs as f32,
    );
    if activate {
        session.set_quantized_gector_tagger(Some(quantized));
        session.ai.selected_profile = crate::LocalModelProfile::GectorCompactInt8;
    }
    if let Some(obj) = report.as_object_mut() {
        obj.insert("activated".to_owned(), json!(activate));
    }
    Ok(report)
}

pub(super) fn model_benchmark_latency(_session: &mut Session, params: &Value) -> CmdResult {
    p::require_object_or_empty(params)?;
    let filter = crate::dataset::parse_language_filter(p::opt_str(params, "lang")?)?;
    let defaults = grammarcraft_rules::synthetic::CorruptionConfig::default();
    let seed = p::opt_u64(params, "seed")?.unwrap_or(defaults.seed);
    let iterations = p::opt_u64(params, "iterations")?
        .and_then(|v| usize::try_from(v).ok())
        .unwrap_or(60)
        .clamp(5, 2_000);
    let budget_ms = p::opt_f64(params, "budget_ms")?.unwrap_or(300.0);
    if !budget_ms.is_finite() || budget_ms <= 0.0 {
        return Err(CmdError::Params(
            "`budget_ms` must be a finite positive number".to_owned(),
        ));
    }
    let quantized = p::opt_bool(params, "quantized")?.unwrap_or(true);
    Ok(crate::gector_onnx::benchmark_latency_report(
        filter, seed, iterations, budget_ms, quantized,
    ))
}

pub(super) fn model_infer(session: &mut Session, params: &Value) -> CmdResult {
    p::require_object(params)?;
    let text = p::req_str(params, "text")?;
    let lang = p::opt_str(params, "lang")?.unwrap_or_else(|| session.language_tag());
    let kb_override = p::opt_f64(params, "keep_bias")?;
    let mep_override = p::opt_f64(params, "min_error_prob")?;
    let iters_override = p::opt_u64(params, "max_iterations")?;

    let apply_overrides = |mut cfg: grammarcraft_rules::gector_model::GectorCalibrationConfig| {
        if let Some(kb) = kb_override {
            cfg.keep_bias = (kb as f32).clamp(-1.0, 1.0);
        }
        if let Some(mep) = mep_override {
            cfg.min_error_prob = (mep as f32).clamp(0.0, 1.0);
        }
        if let Some(iters) = iters_override {
            cfg.max_iterations = usize::try_from(iters).unwrap_or(3).clamp(1, 3);
        }
        cfg
    };

    if let Some(tagger) = session.quantized_gector_tagger() {
        let cfg = apply_overrides(tagger.calibration);
        return crate::gector_onnx::infer_quantized_to_json(tagger, text, lang, Some(cfg));
    }
    if let Some(tagger) = session.gector_tagger() {
        let cfg = apply_overrides(tagger.calibration);
        return crate::gector_onnx::infer_to_json(tagger, text, lang, Some(cfg));
    }
    Err(CmdError::Failed(
        "no local GECToR model active; run `model.train_calibrate` or `model.quantize` with `activate: true` first"
            .to_owned(),
    ))
}
