//! The command registry.

mod ai;
mod dataset;
mod doc;
mod model;
mod overlay;
mod review;
mod style;
mod translate;

use std::collections::HashMap;
use std::sync::OnceLock;

use grammarcraft_core::TextStats;
use serde_json::{Value, json};

use crate::{CmdResult, Session};

pub(crate) use review::{clarity_tone_report_json, detect_auto_language, report_json_with_options};

/// A registered command.
#[derive(Clone)]
pub struct CommandSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub location: &'static str,
    pub shortcut: &'static str,
    pub params: &'static str,
    pub mutates: bool,
    pub enabled: fn(&Session) -> Option<&'static str>,
    pub run: fn(&mut Session, &Value) -> CmdResult,
}

fn always(_: &Session) -> Option<&'static str> {
    None
}

impl CommandSpec {
    pub const fn new(
        id: &'static str,
        label: &'static str,
        location: &'static str,
        run: fn(&mut Session, &Value) -> CmdResult,
    ) -> Self {
        CommandSpec {
            id,
            label,
            location,
            shortcut: "",
            params: "{}",
            mutates: true,
            enabled: always,
            run,
        }
    }

    pub const fn key(mut self, shortcut: &'static str) -> Self {
        self.shortcut = shortcut;
        self
    }

    pub const fn params(mut self, params: &'static str) -> Self {
        self.params = params;
        self
    }

    /// Marks a command that does not change the document or session state.
    pub const fn pure(mut self) -> Self {
        self.mutates = false;
        self
    }

    pub const fn when(mut self, enabled: fn(&Session) -> Option<&'static str>) -> Self {
        self.enabled = enabled;
        self
    }
}

/// All commands by id.
pub struct Registry {
    specs: Vec<CommandSpec>,
    by_id: HashMap<&'static str, usize>,
}

impl Registry {
    pub fn new(specs: Vec<CommandSpec>) -> Self {
        let mut by_id = HashMap::new();
        for (index, spec) in specs.iter().enumerate() {
            by_id.entry(spec.id).or_insert(index);
        }
        Registry { specs, by_id }
    }

    pub fn get(&self, id: &str) -> Option<&CommandSpec> {
        self.by_id.get(id).and_then(|index| self.specs.get(*index))
    }

    pub fn all(&self) -> &[CommandSpec] {
        &self.specs
    }

    pub fn describe(&self) -> Value {
        Value::Array(
            self.specs
                .iter()
                .map(|spec| {
                    json!({
                        "id": spec.id,
                        "label": spec.label,
                        "location": spec.location,
                        "shortcut": spec.shortcut,
                        "params": spec.params,
                        "mutates": spec.mutates,
                    })
                })
                .collect(),
        )
    }
}

pub fn registry() -> &'static Registry {
    static REGISTRY: OnceLock<Registry> = OnceLock::new();
    REGISTRY.get_or_init(|| Registry::new(specs()))
}

fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("doc.set_text", "Set Document Text", "Document › Edit", doc::doc_set_text)
            .key("Mod+Shift+V")
            .params(r#"{"text": string}"#),
        CommandSpec::new("doc.get", "Get Document", "Document › View", doc::doc_get)
            .params("{}")
            .pure(),
        CommandSpec::new("doc.clear", "Clear Document", "Document › Edit", doc::doc_clear)
            .params("{}")
            .when(|session| {
                session
                    .doc()
                    .is_empty()
                    .then_some("the document is already empty")
            }),
        CommandSpec::new("doc.save", "Save Document", "Document › File", doc::doc_save)
            .key("Mod+S")
            .params(r#"{"path": string}"#)
            .pure(),
        CommandSpec::new("doc.open", "Open Document", "Document › File", doc::doc_open)
            .key("Mod+O")
            .params(r#"{"path": string}"#),
        CommandSpec::new("history.undo", "Undo", "Document › Edit", doc::history_undo)
            .key("Mod+Z")
            .params("{}")
            .when(|session| (!session.can_undo()).then_some("nothing to undo")),
        CommandSpec::new("history.redo", "Redo", "Document › Edit", doc::history_redo)
            .key("Mod+Shift+Z")
            .params("{}")
            .when(|session| (!session.can_redo()).then_some("nothing to redo")),
        CommandSpec::new("goals.set", "Set Writing Goals", "Goals › Configure", doc::goals_set)
            .params(r#"{"audience"?: string, "formality"?: string, "context"?: string, "purpose"?: string, "language"?: string, "inclusive_language"?: boolean}"#),
        CommandSpec::new("stats.measure", "Measure Text Stats", "Review › Metrics", doc::stats_measure)
            .params("{}")
            .pure(),
        CommandSpec::new("review.check", "Check Document", "Review › Proofing", review::review_check)
            .key("F7")
            .params(r#"{"language"?: string}"#)
            .pure(),
        CommandSpec::new("review.apply", "Apply Suggestion", "Review › Proofing", review::review_apply)
            .params(r#"{"issue_id": number, "replacement_index"?: number, "text"?: string}"#),
        CommandSpec::new("review.apply_all", "Apply All Top Suggestions", "Review › Proofing", review::review_apply_all)
            .params(r#"{"category"?: string}"#)
            .when(require_non_empty_doc),
        CommandSpec::new("review.dismiss", "Dismiss Issue", "Review › Proofing", review::review_dismiss)
            .params(r#"{"issue_id": number}"#),
        CommandSpec::new("dict.add", "Add to Dictionary", "Review › Dictionary", style::dict_add)
            .params(r#"{"word": string, "case_sensitive"?: boolean}"#),
        CommandSpec::new("dict.remove", "Remove from Dictionary", "Review › Dictionary", style::dict_remove)
            .params(r#"{"word": string}"#),
        CommandSpec::new("dict.import", "Import Custom Dictionary", "Review › Dictionary", style::dict_import)
            .params(r#"{"path": string}"#),
        CommandSpec::new("dict.export", "Export Custom Dictionary", "Review › Dictionary", style::dict_export)
            .params(r#"{"path": string, "encoding"?: "utf8"|"utf16le"}"#)
            .pure(),
        CommandSpec::new("style.add_rule", "Add Style Rule", "Style Guide › Rules", style::style_add_rule)
            .params(r#"{"id": string, "kind": "preferred_term"|"brand_casing"|"pattern", ...}"#),
        CommandSpec::new("style.remove_rule", "Remove Style Rule", "Style Guide › Rules", style::style_remove_rule)
            .params(r#"{"id": string}"#),
        CommandSpec::new("style.list", "List Style Rules", "Style Guide › Rules", style::style_list)
            .params("{}")
            .pure(),
        CommandSpec::new("style.export", "Export Style Guide", "Style Guide › I/O", style::style_export)
            .params(r#"{"path"?: string}"#)
            .pure(),
        CommandSpec::new("style.import", "Import Style Guide", "Style Guide › I/O", style::style_import)
            .params(r#"{"path"?: string, "json"?: string}"#),
        CommandSpec::new("style.preset", "Apply Style Guide Preset", "Style Guide › Presets", style::style_preset)
            .params(r#"{"preset": "academic"|"technical"|"marketing"|"concise"}"#),
        CommandSpec::new("snippet.add", "Add Snippet", "Snippets › Library", style::snippet_add)
            .params(r#"{"prefix": string, "title": string, "body": string}"#),
        CommandSpec::new("snippet.remove", "Remove Snippet", "Snippets › Library", style::snippet_remove)
            .params(r#"{"prefix": string}"#),
        CommandSpec::new("snippet.expand", "Expand Snippet", "Snippets › Library", style::snippet_expand)
            .params(r#"{"prefix": string, "values"?: object}"#)
            .pure(),
        CommandSpec::new("snippet.list", "List Snippets", "Snippets › Library", style::snippet_list)
            .params("{}")
            .pure(),
        CommandSpec::new("ai.status", "AI Assistant Status", "AI › Assist", ai::ai_status)
            .params("{}")
            .pure(),
        CommandSpec::new("ai.models", "List Local ONNX Models", "AI › Models", ai::ai_models)
            .params("{}")
            .pure(),
        CommandSpec::new("ai.selectModel", "Select Local Model Profile", "AI › Models", ai::ai_select_model)
            .params(r#"{"profile": string}"#),
        CommandSpec::new("ai.installModel", "Install Local ONNX Model", "AI › Models", ai::ai_install_model)
            .params(r#"{"model_id": string}"#),
        CommandSpec::new("ai.consent", "Configure AI Consent", "AI › Privacy", ai::ai_consent)
            .params(r#"{"granted": boolean, "locality"?: "local"|"cloud", "endpoint"?: string}"#),
        CommandSpec::new("ai.rewrite", "AI Rewrite", "AI › Assist", ai::ai_rewrite)
            .params(r#"{"instruction"?: string}"#)
            .when(require_non_empty_doc),
        CommandSpec::new("ai.adjustTone", "AI Adjust Tone", "AI › Assist", ai::ai_adjust_tone)
            .params(r#"{"tone"?: string}"#)
            .when(require_non_empty_doc),
        CommandSpec::new("ai.summarize", "AI Summarize", "AI › Assist", ai::ai_summarize)
            .params(r#"{"max_sentences"?: number}"#)
            .when(require_non_empty_doc),
        CommandSpec::new("ai.expand", "AI Expand", "AI › Assist", ai::ai_expand)
            .params(r#"{"instruction"?: string}"#)
            .when(require_non_empty_doc),
        CommandSpec::new("ai.draft", "AI Draft", "AI › Assist", ai::ai_draft)
            .params(r#"{"prompt": string}"#),
        CommandSpec::new("ai.applyResult", "Apply AI Proposal", "AI › Assist", ai::ai_apply_result)
            .params(r#"{"proposal_id"?: number}"#)
            .when(|session| (!session.has_pending_ai_proposal()).then_some("no pending AI proposal")),
        CommandSpec::new("ai.discardResult", "Discard AI Proposal", "AI › Assist", ai::ai_discard_result)
            .params("{}")
            .when(|session| (!session.has_pending_ai_proposal()).then_some("no pending AI proposal")),
        CommandSpec::new("similarity.check", "Check Local Similarity", "Review › Similarity", style::similarity_check)
            .params(r#"{"directory": string}"#)
            .when(require_non_empty_doc)
            .pure(),
        CommandSpec::new("citations.validate", "Validate Citations", "Citations › BibTeX", style::citations_validate)
            .params(r#"{"bibtex": string}"#)
            .pure(),
        CommandSpec::new("citations.format", "Format Citations", "Citations › BibTeX", style::citations_format)
            .params(r#"{"bibtex": string, "style": string}"#)
            .pure(),
        CommandSpec::new("translate.configure", "Configure Live Translation", "Review › Translate", translate::translate_configure)
            .params(r#"{"enabled"?: boolean, "source_lang"?: string|null, "target_lang"?: string}"#),
        CommandSpec::new("translate.live", "Live Translate", "Review › Translate", translate::translate_live)
            .params(r#"{"text"?: string, "apply"?: boolean}"#),
        CommandSpec::new("translate.status", "Live Translation Status", "Review › Translate", translate::translate_status)
            .params("{}")
            .pure(),
        CommandSpec::new("overlay.status", "OS Overlay Bridge Status", "Overlay › Bridge", overlay::overlay_status)
            .params("{}")
            .pure(),
        CommandSpec::new("overlay.capture", "Capture External OS Selection", "Overlay › Bridge", overlay::overlay_capture)
            .params(r#"{"auto_translate"?: boolean}"#),
        CommandSpec::new("overlay.apply", "Replace External OS Selection", "Overlay › Bridge", overlay::overlay_apply)
            .params(r#"{"apply_all"?: boolean}"#)
            .when(require_non_empty_doc),
        CommandSpec::new("dataset.generate", "Generate Clean-Room Synthetic GEC Dataset", "Dataset › Phase 2", dataset::dataset_generate)
            .params(r#"{"lang"?: "pt-BR"|"en-US"|"all", "seed"?: number, "variants"?: number, "clean_keep_percent"?: number, "include_samples"?: boolean}"#)
            .pure(),
        CommandSpec::new("dataset.tag", "Extract GECToR Edit Tags", "Dataset › Phase 2", dataset::dataset_tag)
            .params(r#"{"src": string, "tgt": string}"#)
            .pure(),
        CommandSpec::new("dataset.eval_frozen", "Evaluate Baseline on Frozen Split (F0.5)", "Dataset › Phase 2", dataset::dataset_eval_frozen)
            .params(r#"{"lang"?: "pt-BR"|"en-US"|"all", "seed"?: number}"#)
            .pure(),
        CommandSpec::new("model.train_calibrate", "Train & Calibrate Local GECToR Model", "AI › Local GECToR", model::model_train_calibrate)
            .params(r#"{"lang"?: "pt-BR"|"en-US"|"all", "seed"?: number, "variants"?: number, "activate"?: boolean}"#),
        CommandSpec::new("model.quantize", "Distill & Quantize Local GECToR Model (INT8)", "AI › Local GECToR", model::model_quantize)
            .params(r#"{"lang"?: "pt-BR"|"en-US"|"all", "seed"?: number, "variants"?: number, "max_features"?: number, "min_weight_abs"?: number, "activate"?: boolean}"#),
        CommandSpec::new("model.benchmark_latency", "Benchmark Local CPU Latency & Cache (p50/p95)", "AI › Local GECToR", model::model_benchmark_latency)
            .params(r#"{"lang"?: "pt-BR"|"en-US"|"all", "seed"?: number, "iterations"?: number, "budget_ms"?: number, "quantized"?: boolean}"#)
            .pure(),
        CommandSpec::new("model.infer", "Run Iterative Local GECToR Inference", "AI › Local GECToR", model::model_infer)
            .params(r#"{"text": string, "lang"?: string, "keep_bias"?: number, "min_error_prob"?: number, "max_iterations"?: number}"#)
            .pure(),
        CommandSpec::new("review.clarity_tone", "Analyze Clarity & Tone (Optional Off-Hot-Path)", "Review › Clarity & Tone", review::review_clarity_tone)
            .params(r#"{"text"?: string, "lang"?: string, "include_clarity"?: boolean, "include_tone"?: boolean, "include_inclusive_formality"?: boolean, "include_regional_variants"?: boolean, "offset"?: number, "char_offset"?: number}"#)
            .pure(),
        CommandSpec::new("review.rewrite", "Rewrite", "Review", review::review_rewrite)
            .params(r#"{"text?":"string","lang?":"string","language?":"string"}"#)
            .pure(),
    ]
}

fn require_non_empty_doc(session: &Session) -> Option<&'static str> {
    session.doc().is_empty().then_some("the document is empty")
}

pub(super) fn stats_json(stats: TextStats) -> Value {
    json!({
        "bytes": stats.bytes,
        "chars": stats.chars,
        "words": stats.words,
        "sentences": stats.sentences,
        "paragraphs": stats.paragraphs,
    })
}

/// Parameter helpers.
pub mod p {
    use serde_json::Value;

    use crate::CmdError;

    pub fn require_object(value: &Value) -> Result<(), CmdError> {
        if value.is_object() {
            Ok(())
        } else {
            Err(CmdError::Params(
                "parameters must be a JSON object".to_owned(),
            ))
        }
    }

    pub fn require_object_or_empty(value: &Value) -> Result<(), CmdError> {
        require_object(value)
    }

    pub fn str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
        value.get(key).and_then(Value::as_str)
    }

    pub fn req_str<'a>(value: &'a Value, key: &str) -> Result<&'a str, CmdError> {
        str(value, key).ok_or_else(|| CmdError::Params(format!("`{key}` (string) is required")))
    }

    pub fn opt_str<'a>(value: &'a Value, key: &str) -> Result<Option<&'a str>, CmdError> {
        let Some(raw) = value.get(key) else {
            return Ok(None);
        };
        if raw.is_null() {
            return Ok(None);
        }
        raw.as_str()
            .map(Some)
            .ok_or_else(|| CmdError::Params(format!("`{key}` must be a string")))
    }

    pub fn opt_bool(value: &Value, key: &str) -> Result<Option<bool>, CmdError> {
        let Some(raw) = value.get(key) else {
            return Ok(None);
        };
        if raw.is_null() {
            return Ok(None);
        }
        raw.as_bool()
            .map(Some)
            .ok_or_else(|| CmdError::Params(format!("`{key}` must be a boolean")))
    }

    pub fn u64(value: &Value, key: &str) -> Option<u64> {
        let raw = value.get(key)?;
        raw.as_u64().or_else(|| {
            let float = raw.as_f64()?;
            (float.is_finite() && float >= 0.0 && float.fract() == 0.0 && float <= u64::MAX as f64)
                .then_some(float as u64)
        })
    }

    pub fn opt_u64(value: &Value, key: &str) -> Result<Option<u64>, CmdError> {
        let Some(raw) = value.get(key) else {
            return Ok(None);
        };
        if raw.is_null() {
            return Ok(None);
        }
        u64(value, key)
            .map(Some)
            .ok_or_else(|| CmdError::Params(format!("`{key}` must be a non-negative integer")))
    }

    pub fn req_u64(value: &Value, key: &str) -> Result<u64, CmdError> {
        u64(value, key)
            .ok_or_else(|| CmdError::Params(format!("`{key}` (non-negative integer) is required")))
    }

    pub fn opt_f64(value: &Value, key: &str) -> Result<Option<f64>, CmdError> {
        let Some(raw) = value.get(key) else {
            return Ok(None);
        };
        if raw.is_null() {
            return Ok(None);
        }
        raw.as_f64()
            .filter(|v| v.is_finite())
            .map(Some)
            .ok_or_else(|| CmdError::Params(format!("`{key}` must be a finite number")))
    }
}
