//! Engine dataset & Phase 2 pipeline helpers: permissive license enforcement,
//! synthetic error corpus generation, GECToR JSONL export, and frozen F0.5 evaluation.

use std::fmt::Write as _;

use grammarcraft_core::MAX_DOCUMENT_BYTES;
use grammarcraft_rules::AnalysisEngine;
use grammarcraft_rules::edit_tags::{extract_edit_spans, extract_edit_tags};
pub use grammarcraft_rules::synthetic::CorruptionConfig;
use grammarcraft_rules::synthetic::{
    LanguageFilter, SeedSentence, SyntheticDataset, SyntheticSample, builtin_seed_sentences,
    evaluate_baseline_on_frozen, generate_synthetic_dataset,
};
use serde_json::{Map, Value, json};

use crate::CmdError;

const DATASET_SPDX_ALLOWLIST: &[&str] = &[
    "MIT",
    "Apache-2.0",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "ISC",
    "CC0-1.0",
    "Unlicense",
    "CC-BY-4.0",
    "CC-BY-SA-4.0",
    "CDLA-Permissive-2.0",
    "MIT OR Apache-2.0",
    "Apache-2.0 OR MIT",
];

const MAX_CORPUS_LINES: usize = 10_000;

/// Validates that an ingested corpus uses an allowed permissive or ShareAlike SPDX license
/// and rejects NC/copyleft source-code licenses (`GPL`, `AGPL`, `LGPL`, `*-NC*`).
pub fn validate_dataset_license(raw: &str) -> Result<String, CmdError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CmdError::Params(
            "dataset corpus license must not be empty".to_owned(),
        ));
    }
    let upper = trimmed.to_ascii_uppercase();
    if upper.contains("NC") || upper.contains("GPL") {
        return Err(CmdError::Params(format!(
            "rejected non-commercial or copyleft dataset license `{trimmed}`"
        )));
    }
    if DATASET_SPDX_ALLOWLIST
        .iter()
        .any(|allowed| allowed.eq_ignore_ascii_case(trimmed))
    {
        return Ok(trimmed.to_owned());
    }
    Err(CmdError::Params(format!(
        "dataset license `{trimmed}` is not on the clean-room permissive allowlist"
    )))
}

/// Parses clean sentences (one per line, ignoring empty lines and `#` comments) after checking license.
pub fn parse_corpus_lines(
    raw: &str,
    lang: &str,
    license: &str,
) -> Result<Vec<SeedSentence>, CmdError> {
    if raw.len() > MAX_DOCUMENT_BYTES {
        return Err(CmdError::Params(format!(
            "corpus input exceeds MAX_DOCUMENT_BYTES ({MAX_DOCUMENT_BYTES})"
        )));
    }
    let checked_license = validate_dataset_license(license)?;
    let normalized_lang = parse_language_tag(lang)?;
    let mut out = Vec::new();
    for (idx, line) in raw.lines().enumerate() {
        if out.len() >= MAX_CORPUS_LINES {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        out.push(SeedSentence {
            id: format!("ext-{normalized_lang}-{idx:05}"),
            lang: normalized_lang.clone(),
            register: "corpus".to_owned(),
            license: checked_license.clone(),
            text: trimmed.to_owned(),
        });
    }
    if out.is_empty() {
        return Err(CmdError::Params(
            "corpus contains zero non-empty sentences".to_owned(),
        ));
    }
    Ok(out)
}

fn parse_language_tag(raw: &str) -> Result<String, CmdError> {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("pt") || trimmed.eq_ignore_ascii_case("pt-BR") {
        Ok("pt-BR".to_owned())
    } else if trimmed.eq_ignore_ascii_case("en") || trimmed.eq_ignore_ascii_case("en-US") {
        Ok("en-US".to_owned())
    } else {
        Err(CmdError::Params(format!(
            "unsupported Phase 2 dataset language `{trimmed}` (expected `pt-BR` or `en-US`)"
        )))
    }
}

pub fn parse_language_filter(raw: Option<&str>) -> Result<LanguageFilter, CmdError> {
    match raw {
        None => Ok(LanguageFilter::All),
        Some(tag) => LanguageFilter::parse(tag).ok_or_else(|| {
            CmdError::Params(format!(
                "unsupported dataset filter `{tag}` (expected `pt-BR`, `en-US`, or `all`)"
            ))
        }),
    }
}

/// Builds a synthetic dataset from custom seeds (or built-in clean seeds) and serializes summary/samples.
pub fn generate_dataset_report(
    config: &CorruptionConfig,
    custom_seeds: Option<Vec<SeedSentence>>,
) -> SyntheticDataset {
    let seeds = custom_seeds.unwrap_or_else(builtin_seed_sentences);
    generate_synthetic_dataset(&seeds, config)
}

pub fn dataset_report_json(dataset: &SyntheticDataset, include_samples: bool) -> Value {
    let samples_json: Value = if include_samples {
        Value::Array(dataset.samples.iter().map(sample_to_json).collect())
    } else {
        Value::Null
    };
    let total_error_ops: usize = dataset.summary.counts_by_kind.values().sum();
    let mut share_pct = Map::new();
    for (kind, count) in &dataset.summary.counts_by_kind {
        let pct = if total_error_ops == 0 {
            0.0
        } else {
            ((*count as f64) * 10_000.0 / (total_error_ops as f64)).round() / 100.0
        };
        share_pct.insert(kind.clone(), json!(pct));
    }
    json!({
        "seed": dataset.seed,
        "frozen_manifest_digest": dataset.frozen_manifest_digest,
        "summary": {
            "total_samples": dataset.summary.total_samples,
            "clean_keep_samples": dataset.summary.clean_keep_samples,
            "round_trip_failures": dataset.summary.round_trip_failures,
            "edit_tag_vocab_size": dataset.summary.edit_tag_vocab_size,
            "counts_by_kind": dataset.summary.counts_by_kind,
            "share_percent_by_kind": share_pct,
            "counts_by_split": dataset.summary.counts_by_split,
            "counts_by_lang": dataset.summary.counts_by_lang,
        },
        "samples": samples_json,
    })
}

/// Serializes every sample in `dataset` into standard GECToR JSONL (`\n`-delimited records).
pub fn dataset_to_jsonl(dataset: &SyntheticDataset) -> Result<String, CmdError> {
    let mut out = String::new();
    for sample in &dataset.samples {
        let line = serde_json::to_string(&sample_to_json(sample)).map_err(|err| {
            CmdError::Failed(format!(
                "failed serializing dataset sample `{}`: {err}",
                sample.id
            ))
        })?;
        let _ = writeln!(out, "{line}");
    }
    Ok(out)
}

fn sample_to_json(sample: &SyntheticSample) -> Value {
    let kinds: Vec<&str> = sample.error_kinds.iter().map(|k| k.as_str()).collect();
    let passes: Vec<Value> = sample
        .passes
        .iter()
        .map(|pass| {
            let labels: Vec<String> = pass.tags.iter().map(|t| t.as_label()).collect();
            json!({
                "source_tokens": pass.source_tokens,
                "tags": labels,
            })
        })
        .collect();
    json!({
        "id": sample.id,
        "lang": sample.lang,
        "split": sample.split.as_str(),
        "license": sample.license,
        "src": sample.corrupted_text,
        "tgt": sample.clean_text,
        "error_kinds": kinds,
        "tokens": sample.source_tokens,
        "tags": sample.first_pass_tags,
        "passes": passes,
        "exact_round_trip": sample.exact_round_trip,
    })
}

/// Extracts GECToR edit tags and minimal edit spans for an arbitrary `(src, tgt)` sentence pair.
pub fn tag_pair_json(src: &str, tgt: &str) -> Result<Value, CmdError> {
    if src.len() > MAX_DOCUMENT_BYTES || tgt.len() > MAX_DOCUMENT_BYTES {
        return Err(CmdError::Params(format!(
            "dataset.tag inputs must not exceed MAX_DOCUMENT_BYTES ({MAX_DOCUMENT_BYTES})"
        )));
    }
    let alignment = extract_edit_tags(src, tgt);
    let spans: Vec<Value> = extract_edit_spans(src, tgt)
        .into_iter()
        .map(|sp| {
            json!({
                "start_tok": sp.start_tok,
                "end_tok": sp.end_tok,
                "replacement": sp.replacement,
            })
        })
        .collect();
    let passes: Vec<Value> = alignment
        .passes
        .iter()
        .map(|pass| {
            let labels: Vec<String> = pass.tags.iter().map(|t| t.as_label()).collect();
            json!({
                "source_tokens": pass.source_tokens,
                "tags": labels,
            })
        })
        .collect();
    Ok(json!({
        "src": src,
        "tgt": tgt,
        "source_tokens": alignment.source_tokens,
        "target_tokens": alignment.target_tokens,
        "first_pass_tags": alignment
            .passes
            .first()
            .map(|p| p.tags.iter().map(|t| t.as_label()).collect::<Vec<_>>())
            .unwrap_or_default(),
        "passes": passes,
        "reconstructed": alignment.reconstructed,
        "exact_match": alignment.exact_match,
        "edit_spans": spans,
    }))
}

/// Evaluates the Phase 1 deterministic fast engine against the frozen Phase 2 test split using F0.5.
pub fn eval_frozen_json(filter: LanguageFilter, seed: u64) -> Value {
    let config = CorruptionConfig {
        seed,
        variants_per_sentence: 3,
        clean_keep_percent: 0,
        max_corruptions_per_sample: 2,
        language_filter: filter,
    };
    let dataset = generate_dataset_report(&config, None);
    let mut engine = AnalysisEngine::new();
    let eval = evaluate_baseline_on_frozen(&mut engine, &dataset);
    let by_lang: Map<String, Value> = eval
        .by_language
        .into_iter()
        .map(|(lang, m)| {
            (
                lang,
                json!({
                    "tp": m.tp,
                    "fp": m.fp,
                    "fn": m.fn_count,
                    "precision": (m.precision * 10_000.0).round() / 10_000.0,
                    "recall": (m.recall * 10_000.0).round() / 10_000.0,
                    "f05": (m.f05 * 10_000.0).round() / 10_000.0,
                }),
            )
        })
        .collect();

    json!({
        "frozen_manifest_digest": eval.frozen_manifest_digest,
        "evaluated_samples": eval.evaluated_samples,
        "overall": {
            "tp": eval.overall.tp,
            "fp": eval.overall.fp,
            "fn": eval.overall.fn_count,
            "precision": (eval.overall.precision * 10_000.0).round() / 10_000.0,
            "recall": (eval.overall.recall * 10_000.0).round() / 10_000.0,
            "f05": (eval.overall.f05 * 10_000.0).round() / 10_000.0,
        },
        "by_language": by_lang,
    })
}
