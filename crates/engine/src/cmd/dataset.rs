//! Synthetic GEC dataset generation, tagging, and frozen-split evaluation handlers.

use serde_json::Value;

use super::p;
use crate::{CmdResult, Session};

pub(super) fn dataset_generate(_session: &mut Session, params: &Value) -> CmdResult {
    p::require_object_or_empty(params)?;
    let filter = crate::dataset::parse_language_filter(p::opt_str(params, "lang")?)?;
    let defaults = grammarcraft_rules::synthetic::CorruptionConfig::default();
    let seed = p::opt_u64(params, "seed")?.unwrap_or(defaults.seed);
    let variants = p::opt_u64(params, "variants")?
        .and_then(|v| usize::try_from(v).ok())
        .unwrap_or(defaults.variants_per_sentence)
        .clamp(1, 8);
    let clean_keep_percent = p::opt_u64(params, "clean_keep_percent")?
        .and_then(|v| u8::try_from(v).ok())
        .unwrap_or(defaults.clean_keep_percent)
        .min(50);
    let include_samples = p::opt_bool(params, "include_samples")?.unwrap_or(false);
    let config = grammarcraft_rules::synthetic::CorruptionConfig {
        seed,
        variants_per_sentence: variants,
        clean_keep_percent,
        max_corruptions_per_sample: defaults.max_corruptions_per_sample,
        language_filter: filter,
    };
    let dataset = crate::dataset::generate_dataset_report(&config, None);
    Ok(crate::dataset::dataset_report_json(
        &dataset,
        include_samples,
    ))
}

pub(super) fn dataset_tag(_session: &mut Session, params: &Value) -> CmdResult {
    p::require_object(params)?;
    let src = p::req_str(params, "src")?;
    let tgt = p::req_str(params, "tgt")?;
    crate::dataset::tag_pair_json(src, tgt)
}

pub(super) fn dataset_eval_frozen(_session: &mut Session, params: &Value) -> CmdResult {
    p::require_object_or_empty(params)?;
    let filter = crate::dataset::parse_language_filter(p::opt_str(params, "lang")?)?;
    let seed = p::opt_u64(params, "seed")?
        .unwrap_or(grammarcraft_rules::synthetic::CorruptionConfig::default().seed);
    Ok(crate::dataset::eval_frozen_json(filter, seed))
}
