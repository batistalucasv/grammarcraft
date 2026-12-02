//! The command registry.

use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;

use grammarcraft_core::{
    AiLocalityMode, AiMode, Audience, CitationStyle, Context, CoreError, Formality,
    IgnoredIssueKey, Issue, IssueCategory, IssueId, MAX_DOCUMENT_BYTES, Purpose, StyleGuide,
    StyleRule, StyleRuleKind, TextStats, WritingGoals, format_bibliography, parse_bibtex_entries,
    validate_citations, validate_lang_tag,
};
use grammarcraft_rules::{AnalysisReport, check_local_similarity, validate_style_rule};
use serde_json::{Value, json};

use crate::{CmdError, CmdResult, Session, io, translate};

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
        CommandSpec::new("doc.set_text", "Set Document Text", "Document › Edit", doc_set_text)
            .key("Mod+Shift+V")
            .params(r#"{"text": string}"#),
        CommandSpec::new("doc.get", "Get Document", "Document › View", doc_get)
            .params("{}")
            .pure(),
        CommandSpec::new("doc.clear", "Clear Document", "Document › Edit", doc_clear)
            .params("{}")
            .when(|session| {
                session
                    .doc()
                    .is_empty()
                    .then_some("the document is already empty")
            }),
        CommandSpec::new("doc.save", "Save Document", "Document › File", doc_save)
            .key("Mod+S")
            .params(r#"{"path": string}"#)
            .pure(),
        CommandSpec::new("doc.open", "Open Document", "Document › File", doc_open)
            .key("Mod+O")
            .params(r#"{"path": string}"#),
        CommandSpec::new("history.undo", "Undo", "Document › Edit", history_undo)
            .key("Mod+Z")
            .params("{}")
            .when(|session| (!session.can_undo()).then_some("nothing to undo")),
        CommandSpec::new("history.redo", "Redo", "Document › Edit", history_redo)
            .key("Mod+Shift+Z")
            .params("{}")
            .when(|session| (!session.can_redo()).then_some("nothing to redo")),
        CommandSpec::new("goals.set", "Set Writing Goals", "Goals › Configure", goals_set)
            .params(r#"{"audience"?: string, "formality"?: string, "context"?: string, "purpose"?: string, "language"?: string, "inclusive_language"?: boolean}"#),
        CommandSpec::new("stats.measure", "Measure Text Stats", "Review › Metrics", stats_measure)
            .params("{}")
            .pure(),
        CommandSpec::new("review.check", "Check Document", "Review › Proofing", review_check)
            .key("F7")
            .params(r#"{"language"?: string}"#)
            .pure(),
        CommandSpec::new("review.apply", "Apply Suggestion", "Review › Proofing", review_apply)
            .params(r#"{"issue_id": number, "replacement_index"?: number, "text"?: string}"#),
        CommandSpec::new("review.apply_all", "Apply All Top Suggestions", "Review › Proofing", review_apply_all)
            .params(r#"{"category"?: string}"#)
            .when(require_non_empty_doc),
        CommandSpec::new("review.dismiss", "Dismiss Issue", "Review › Proofing", review_dismiss)
            .params(r#"{"issue_id": number}"#),
        CommandSpec::new("dict.add", "Add to Dictionary", "Review › Dictionary", dict_add)
            .params(r#"{"word": string, "case_sensitive"?: boolean}"#),
        CommandSpec::new("dict.remove", "Remove from Dictionary", "Review › Dictionary", dict_remove)
            .params(r#"{"word": string}"#),
        CommandSpec::new("dict.import", "Import Custom Dictionary", "Review › Dictionary", dict_import)
            .params(r#"{"path": string}"#),
        CommandSpec::new("dict.export", "Export Custom Dictionary", "Review › Dictionary", dict_export)
            .params(r#"{"path": string, "encoding"?: "utf8"|"utf16le"}"#)
            .pure(),
        CommandSpec::new("style.add_rule", "Add Style Rule", "Style Guide › Rules", style_add_rule)
            .params(r#"{"id": string, "kind": "preferred_term"|"brand_casing"|"pattern", ...}"#),
        CommandSpec::new("style.remove_rule", "Remove Style Rule", "Style Guide › Rules", style_remove_rule)
            .params(r#"{"id": string}"#),
        CommandSpec::new("style.list", "List Style Rules", "Style Guide › Rules", style_list)
            .params("{}")
            .pure(),
        CommandSpec::new("style.export", "Export Style Guide", "Style Guide › I/O", style_export)
            .params(r#"{"path"?: string}"#)
            .pure(),
        CommandSpec::new("style.import", "Import Style Guide", "Style Guide › I/O", style_import)
            .params(r#"{"path"?: string, "json"?: string}"#),
        CommandSpec::new("style.preset", "Apply Style Guide Preset", "Style Guide › Presets", style_preset)
            .params(r#"{"preset": "academic"|"technical"|"marketing"|"concise"}"#),
        CommandSpec::new("snippet.add", "Add Snippet", "Snippets › Library", snippet_add)
            .params(r#"{"prefix": string, "title": string, "body": string}"#),
        CommandSpec::new("snippet.remove", "Remove Snippet", "Snippets › Library", snippet_remove)
            .params(r#"{"prefix": string}"#),
        CommandSpec::new("snippet.expand", "Expand Snippet", "Snippets › Library", snippet_expand)
            .params(r#"{"prefix": string, "values"?: object}"#)
            .pure(),
        CommandSpec::new("snippet.list", "List Snippets", "Snippets › Library", snippet_list)
            .params("{}")
            .pure(),
        CommandSpec::new("ai.status", "AI Assistant Status", "AI › Assist", ai_status)
            .params("{}")
            .pure(),
        CommandSpec::new("ai.models", "List Local ONNX Models", "AI › Models", ai_models)
            .params("{}")
            .pure(),
        CommandSpec::new("ai.selectModel", "Select Local Model Profile", "AI › Models", ai_select_model)
            .params(r#"{"profile": string}"#),
        CommandSpec::new("ai.installModel", "Install Local ONNX Model", "AI › Models", ai_install_model)
            .params(r#"{"model_id": string}"#),
        CommandSpec::new("ai.consent", "Configure AI Consent", "AI › Privacy", ai_consent)
            .params(r#"{"granted": boolean, "locality"?: "local"|"cloud", "endpoint"?: string}"#),
        CommandSpec::new("ai.rewrite", "AI Rewrite", "AI › Assist", ai_rewrite)
            .params(r#"{"instruction"?: string}"#)
            .when(require_non_empty_doc),
        CommandSpec::new("ai.adjustTone", "AI Adjust Tone", "AI › Assist", ai_adjust_tone)
            .params(r#"{"tone"?: string}"#)
            .when(require_non_empty_doc),
        CommandSpec::new("ai.summarize", "AI Summarize", "AI › Assist", ai_summarize)
            .params(r#"{"max_sentences"?: number}"#)
            .when(require_non_empty_doc),
        CommandSpec::new("ai.expand", "AI Expand", "AI › Assist", ai_expand)
            .params(r#"{"instruction"?: string}"#)
            .when(require_non_empty_doc),
        CommandSpec::new("ai.draft", "AI Draft", "AI › Assist", ai_draft)
            .params(r#"{"prompt": string}"#),
        CommandSpec::new("ai.applyResult", "Apply AI Proposal", "AI › Assist", ai_apply_result)
            .params(r#"{"proposal_id"?: number}"#)
            .when(|session| (!session.has_pending_ai_proposal()).then_some("no pending AI proposal")),
        CommandSpec::new("ai.discardResult", "Discard AI Proposal", "AI › Assist", ai_discard_result)
            .params("{}")
            .when(|session| (!session.has_pending_ai_proposal()).then_some("no pending AI proposal")),
        CommandSpec::new("similarity.check", "Check Local Similarity", "Review › Similarity", similarity_check)
            .params(r#"{"directory": string}"#)
            .when(require_non_empty_doc)
            .pure(),
        CommandSpec::new("citations.validate", "Validate Citations", "Citations › BibTeX", citations_validate)
            .params(r#"{"bibtex": string}"#)
            .pure(),
        CommandSpec::new("citations.format", "Format Citations", "Citations › BibTeX", citations_format)
            .params(r#"{"bibtex": string, "style": string}"#)
            .pure(),
        CommandSpec::new("translate.configure", "Configure Live Translation", "Review › Translate", translate_configure)
            .params(r#"{"enabled"?: boolean, "source_lang"?: string|null, "target_lang"?: string}"#),
        CommandSpec::new("translate.live", "Live Translate", "Review › Translate", translate_live)
            .params(r#"{"text"?: string, "apply"?: boolean}"#),
        CommandSpec::new("translate.status", "Live Translation Status", "Review › Translate", translate_status)
            .params("{}")
            .pure(),
        CommandSpec::new("overlay.status", "OS Overlay Bridge Status", "Overlay › Bridge", overlay_status)
            .params("{}")
            .pure(),
        CommandSpec::new("overlay.capture", "Capture External OS Selection", "Overlay › Bridge", overlay_capture)
            .params(r#"{"auto_translate"?: boolean}"#),
        CommandSpec::new("overlay.apply", "Replace External OS Selection", "Overlay › Bridge", overlay_apply)
            .params(r#"{"apply_all"?: boolean}"#)
            .when(require_non_empty_doc),
        CommandSpec::new("dataset.generate", "Generate Clean-Room Synthetic GEC Dataset", "Dataset › Phase 2", dataset_generate)
            .params(r#"{"lang"?: "pt-BR"|"en-US"|"all", "seed"?: number, "variants"?: number, "clean_keep_percent"?: number, "include_samples"?: boolean}"#)
            .pure(),
        CommandSpec::new("dataset.tag", "Extract GECToR Edit Tags", "Dataset › Phase 2", dataset_tag)
            .params(r#"{"src": string, "tgt": string}"#)
            .pure(),
        CommandSpec::new("dataset.eval_frozen", "Evaluate Baseline on Frozen Split (F0.5)", "Dataset › Phase 2", dataset_eval_frozen)
            .params(r#"{"lang"?: "pt-BR"|"en-US"|"all", "seed"?: number}"#)
            .pure(),
        CommandSpec::new("model.train_calibrate", "Train & Calibrate Local GECToR Model", "AI › Local GECToR", model_train_calibrate)
            .params(r#"{"lang"?: "pt-BR"|"en-US"|"all", "seed"?: number, "variants"?: number, "activate"?: boolean}"#),
        CommandSpec::new("model.quantize", "Distill & Quantize Local GECToR Model (INT8)", "AI › Local GECToR", model_quantize)
            .params(r#"{"lang"?: "pt-BR"|"en-US"|"all", "seed"?: number, "variants"?: number, "max_features"?: number, "min_weight_abs"?: number, "activate"?: boolean}"#),
        CommandSpec::new("model.benchmark_latency", "Benchmark Local CPU Latency & Cache (p50/p95)", "AI › Local GECToR", model_benchmark_latency)
            .params(r#"{"lang"?: "pt-BR"|"en-US"|"all", "seed"?: number, "iterations"?: number, "budget_ms"?: number, "quantized"?: boolean}"#)
            .pure(),
        CommandSpec::new("model.infer", "Run Iterative Local GECToR Inference", "AI › Local GECToR", model_infer)
            .params(r#"{"text": string, "lang"?: string, "keep_bias"?: number, "min_error_prob"?: number, "max_iterations"?: number}"#)
            .pure(),
        CommandSpec::new("review.clarity_tone", "Analyze Clarity & Tone (Optional Off-Hot-Path)", "Review › Clarity & Tone", review_clarity_tone)
            .params(r#"{"text"?: string, "lang"?: string, "include_clarity"?: boolean, "include_tone"?: boolean, "include_inclusive_formality"?: boolean, "include_regional_variants"?: boolean, "offset"?: number, "char_offset"?: number}"#)
            .pure(),
        CommandSpec::new("review.rewrite", "Rewrite", "Review", review_rewrite)
            .params(r#"{"text?":"string","lang?":"string","language?":"string"}"#)
            .pure(),
    ]
}

fn require_non_empty_doc(session: &Session) -> Option<&'static str> {
    session.doc().is_empty().then_some("the document is empty")
}

fn doc_set_text(session: &mut Session, params: &Value) -> CmdResult {
    let text = p::req_str(params, "text")?;
    let mut candidate = session.doc.clone();
    let stats = candidate.set_text(text)?;
    session.commit_full_text(candidate);
    Ok(stats_json(stats))
}

fn doc_get(session: &mut Session, _params: &Value) -> CmdResult {
    Ok(json!({
        "text": session.doc().text(),
        "language": session.language_tag(),
        "goals": goals_json(session.goals()),
        "stats": stats_json(session.doc().stats()),
        "undo_depth": session.undo_len(),
        "redo_depth": session.redo_len(),
        "style_rules": session.style_guide().len(),
        "snippets": session.snippets().len(),
    }))
}

fn doc_clear(session: &mut Session, _params: &Value) -> CmdResult {
    session.push_undo();
    let cleared = session.doc.clear();
    session.rich_docx = None;
    session.invalidate_report();
    Ok(json!({ "cleared_bytes": cleared }))
}

fn doc_save(session: &mut Session, params: &Value) -> CmdResult {
    let path = p::req_str(params, "path")?;
    let format = io::save_document(path, session)?;
    Ok(json!({ "path": path, "format": format, "bytes": session.doc.len_bytes() }))
}

fn doc_open(session: &mut Session, params: &Value) -> CmdResult {
    let path = p::req_str(params, "path")?;
    let loaded = io::open_document(path)?;
    session.push_undo();
    session.doc = loaded.doc;
    session.rich_docx = loaded.rich_docx;
    session.language_tag = loaded.language;
    session.goals = loaded.goals;
    session.personal_dict = loaded.personal_dict;
    session.style_guide = loaded.style_guide;
    session.snippets = loaded.snippets;
    session.ignored.clear();
    session.invalidate_report();
    Ok(json!({
        "path": path,
        "format": loaded.format,
        "language": session.language_tag(),
        "stats": stats_json(session.doc.stats()),
    }))
}

fn history_undo(session: &mut Session, _params: &Value) -> CmdResult {
    session.undo()?;
    Ok(json!({
        "text": session.doc.text(),
        "stats": stats_json(session.doc.stats()),
        "undo_depth": session.undo_len(),
        "redo_depth": session.redo_len(),
    }))
}

fn history_redo(session: &mut Session, _params: &Value) -> CmdResult {
    session.redo()?;
    Ok(json!({
        "text": session.doc.text(),
        "stats": stats_json(session.doc.stats()),
        "undo_depth": session.undo_len(),
        "redo_depth": session.redo_len(),
    }))
}

fn goals_set(session: &mut Session, params: &Value) -> CmdResult {
    p::require_object(params)?;
    let mut next = *session.goals();
    if let Some(raw) = p::opt_str(params, "audience")? {
        next.audience = Audience::parse(raw)?;
    }
    if let Some(raw) = p::opt_str(params, "formality")? {
        next.formality = Formality::parse(raw)?;
    }
    if let Some(raw) = p::opt_str(params, "context")? {
        next.context = Context::parse(raw)?;
    }
    if let Some(raw) = p::opt_str(params, "purpose")? {
        next.purpose = Purpose::parse(raw)?;
    }
    if let Some(inclusive) = p::opt_bool(params, "inclusive_language")? {
        next.inclusive_language = inclusive;
    }
    let next_lang = match p::opt_str(params, "language")? {
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() || trimmed.len() > 32 {
                return Err(CmdError::Params(
                    "`language` must be 1..=32 bytes".to_owned(),
                ));
            }
            Some(trimmed.to_owned())
        }
        None => None,
    };
    session.push_undo();
    session.goals = next;
    if let Some(lang) = next_lang {
        session.language_tag = lang;
    }
    session.invalidate_report();
    Ok(goals_json_with_lang(
        session.goals(),
        session.language_tag(),
    ))
}

fn stats_measure(session: &mut Session, _params: &Value) -> CmdResult {
    Ok(stats_json(session.doc().stats()))
}

pub(crate) fn detect_auto_language(text: &str) -> &'static str {
    let lower = text.to_lowercase();
    let pt_chars = ['ç', 'ã', 'õ', 'ê', 'â', 'ô', 'à'];
    let es_chars = ['ñ', '¿', '¡'];
    let mut pt_score = lower.chars().filter(|c| pt_chars.contains(c)).count() * 2;
    let mut es_score = lower.chars().filter(|c| es_chars.contains(c)).count() * 3;
    for word in lower.split(|c: char| !c.is_alphabetic()) {
        match word {
            "não" | "nao" | "você" | "voce" | "vocês" | "voces" | "para" | "com" | "sem"
            | "mais" | "mas" | "anos" | "ficou" | "vez" | "claro" | "obrigado" | "obrigada"
            | "olá" | "hoje" | "tudo" | "bem" | "projeto" | "documento" | "documentos"
            | "reunião" | "reuniao" | "como" | "nós" | "nos" | "estamos" | "estou" | "estão"
            | "estao" | "aqui" | "fazendo" | "oque" | "isso" | "esse" | "essa" | "muito"
            | "também" | "tambem" | "então" | "entao" | "quando" | "foram" | "ontem" | "tarde"
            | "enviados" | "vai" | "vamos" | "amanhã" | "amanha" | "revisar" | "relatório"
            | "relatorio" | "contrato" | "porque" | "uma" | "uns" | "umas" | "dos" | "das"
            | "na" | "nas" | "ao" | "aos" | "pelo" | "pela" | "pelos" | "pelas" | "ela" | "ele"
            | "eles" | "elas" | "foi" | "que" | "seu" | "sua" | "seus" | "suas" | "meu"
            | "minha" | "sempre" | "nunca" | "agora" | "depois" | "antes" | "escola"
            | "trabalho" | "chegou" | "aluno" | "alunos" | "atrasado" | "em" | "por" | "sobre"
            | "entre" | "desde" | "até" | "ate" | "ainda" | "tem" | "têm" | "tenho" | "fazer"
            | "feito" | "pode" | "podem" | "preciso" | "precisa" | "precisamos" => pt_score += 2,
            "está" | "pero" | "muy" | "años" | "gracias" | "hola" | "cambios" | "conclusión"
            | "evaluación" | "hacia" | "afuera" => es_score += 2,
            _ => {}
        }
    }
    if pt_score > es_score && pt_score >= 2 {
        "pt-BR"
    } else if es_score > pt_score && es_score >= 2 {
        "es-ES"
    } else {
        "en-US"
    }
}

fn review_check(session: &mut Session, params: &Value) -> CmdResult {
    p::require_object_or_empty(params)?;
    let raw_lang = match p::opt_str(params, "language")? {
        Some(v) => Some(v),
        None => p::opt_str(params, "lang")?,
    };
    let lang_override = match raw_lang {
        Some(v) if v.eq_ignore_ascii_case("auto") => {
            Some(detect_auto_language(session.doc().text()))
        }
        other => other,
    };
    let fast_only = params
        .get("fast_only")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let categories_filter = parse_category_filter(params)?;
    session.check_delta_json(
        None,
        lang_override,
        fast_only,
        0,
        0,
        categories_filter.as_deref(),
    )
}

fn parse_category_filter(params: &Value) -> Result<Option<Vec<IssueCategory>>, CmdError> {
    let Some(raw) = params.get("categories") else {
        return Ok(None);
    };
    let arr = raw
        .as_array()
        .ok_or_else(|| CmdError::Params("`categories` must be an array of strings".to_owned()))?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let s = item
            .as_str()
            .ok_or_else(|| CmdError::Params("`categories` items must be strings".to_owned()))?;
        let cat = IssueCategory::parse(s)
            .ok_or_else(|| CmdError::Params(format!("unknown category `{s}`")))?;
        out.push(cat);
    }
    Ok(Some(out))
}

fn review_apply(session: &mut Session, params: &Value) -> CmdResult {
    let raw_id = p::req_u64(params, "issue_id")?;
    let target_id = IssueId::from_raw(raw_id);
    let explicit_text = p::opt_str(params, "text")?.map(ToOwned::to_owned);
    let rep_index = p::opt_u64(params, "replacement_index")?;

    let issue = {
        let (report, _) = session.analyze(None)?;
        report
            .issues
            .iter()
            .find(|issue| issue.id == target_id)
            .cloned()
            .ok_or(CoreError::UnknownIssue(target_id))?
    };

    let replacement = resolve_replacement(&issue, explicit_text, rep_index)?;
    let mut candidate = session.doc.clone();
    let stats = candidate.replace_span(issue.span, &replacement)?;
    session.commit_span_replace(
        candidate,
        issue.span.start(),
        issue.span.end(),
        &replacement,
    );
    Ok(json!({
        "applied_issue_id": raw_id,
        "replacement": replacement,
        "stats": stats_json(stats),
    }))
}

fn resolve_replacement(
    issue: &Issue,
    explicit_text: Option<String>,
    rep_index: Option<u64>,
) -> Result<String, CmdError> {
    if let Some(text) = explicit_text {
        return Ok(text);
    }
    let idx = rep_index.unwrap_or(0);
    let idx_usize = usize::try_from(idx)
        .map_err(|_| CmdError::Params("`replacement_index` out of range".to_owned()))?;
    issue
        .replacements
        .get(idx_usize)
        .map(|r| r.text.clone())
        .ok_or_else(|| {
            CmdError::Params(format!(
                "issue {} has no replacement at index {idx}",
                issue.id
            ))
        })
}

fn review_apply_all(session: &mut Session, params: &Value) -> CmdResult {
    p::require_object(params)?;
    let category_filter = p::opt_str(params, "category")?
        .map(|raw| {
            IssueCategory::parse(raw)
                .ok_or_else(|| CmdError::Params(format!("unknown issue category `{raw}`")))
        })
        .transpose()?;

    let mut chosen: Vec<(Issue, String)> = {
        let (report, _) = session.analyze(None)?;
        let mut sorted: Vec<Issue> = report
            .issues
            .iter()
            .filter(|issue| category_filter.is_none_or(|cat| issue.category == cat))
            .filter(|issue| !issue.replacements.is_empty())
            .cloned()
            .collect();
        sorted.sort_by_key(|issue| (issue.span.start(), issue.span.end()));

        let mut non_overlapping = Vec::new();
        let mut last_end = 0usize;
        for issue in sorted {
            if issue.span.start() < last_end {
                continue;
            }
            if let Some(first) = issue.replacements.first() {
                let replacement = first.text.clone();
                last_end = issue.span.end();
                non_overlapping.push((issue, replacement));
            }
        }
        non_overlapping
    };

    if chosen.is_empty() {
        return Ok(json!({
            "applied_count": 0,
            "applied_issue_ids": [],
            "stats": stats_json(session.doc.stats()),
        }));
    }

    let applied_ids: Vec<u64> = chosen.iter().map(|(issue, _)| issue.id.get()).collect();
    chosen.reverse();
    let mut candidate = session.doc.clone();
    let mut next_docx = session.rich_docx.clone();
    let mut stats = candidate.stats();
    for (issue, replacement) in &chosen {
        let before = next_docx.as_ref().map(|_| candidate.text().to_owned());
        stats = candidate.replace_span(issue.span, replacement)?;
        if let (Some(word_doc), Some(before_text)) = (next_docx.as_mut(), before.as_deref()) {
            crate::docx_sync::sync_span_replace(
                word_doc,
                before_text,
                issue.span.start(),
                issue.span.end(),
                replacement,
            );
        }
    }

    session.push_undo();
    session.doc = candidate;
    session.rich_docx = next_docx;
    session.invalidate_report();
    Ok(json!({
        "applied_count": applied_ids.len(),
        "applied_issue_ids": applied_ids,
        "stats": stats_json(stats),
    }))
}

fn review_dismiss(session: &mut Session, params: &Value) -> CmdResult {
    let raw_id = p::req_u64(params, "issue_id")?;
    let target_id = IssueId::from_raw(raw_id);
    let key = {
        let (report, text) = session.analyze(None)?;
        let issue = report
            .issues
            .iter()
            .find(|issue| issue.id == target_id)
            .ok_or(CoreError::UnknownIssue(target_id))?;
        let snippet = issue.span.slice(text)?;
        IgnoredIssueKey::new(issue.rule_id.clone(), issue.span.start(), snippet)?
    };
    session.push_undo();
    let added = session.ignored.ignore(key)?;
    session.invalidate_report();
    Ok(json!({
        "dismissed_issue_id": raw_id,
        "added": added,
        "ignored_count": session.ignored.len(),
    }))
}

fn dict_add(session: &mut Session, params: &Value) -> CmdResult {
    let word = p::req_str(params, "word")?;
    let case_sensitive = p::opt_bool(params, "case_sensitive")?.unwrap_or(false);
    let mut candidate = session.personal_dict.clone();
    let added = candidate.add_with_case(word, case_sensitive)?;
    session.push_undo();
    session.personal_dict = candidate;
    session.invalidate_report();
    Ok(json!({
        "word": word.trim(),
        "case_sensitive": case_sensitive,
        "added": added,
        "count": session.personal_dict.len(),
    }))
}

fn dict_remove(session: &mut Session, params: &Value) -> CmdResult {
    let word = p::req_str(params, "word")?;
    let mut candidate = session.personal_dict.clone();
    let removed = candidate.remove(word)?;
    if removed {
        session.push_undo();
        session.personal_dict = candidate;
        session.invalidate_report();
    }
    Ok(json!({
        "word": word.trim(),
        "removed": removed,
        "count": session.personal_dict.len(),
    }))
}

fn dict_import(session: &mut Session, params: &Value) -> CmdResult {
    let path = p::req_str(params, "path")?;
    let imported = io::import_custom_dictionary(path)?;
    let mut candidate = session.personal_dict.clone();
    let added = candidate.merge(&imported)?;
    session.push_undo();
    session.personal_dict = candidate;
    session.invalidate_report();
    Ok(json!({
        "path": path,
        "imported": imported.len(),
        "added": added,
        "count": session.personal_dict.len(),
    }))
}

fn dict_export(session: &mut Session, params: &Value) -> CmdResult {
    let path = p::req_str(params, "path")?;
    let encoding = p::opt_str(params, "encoding")?.unwrap_or("utf8");
    let utf16le = match encoding {
        "utf8" | "utf-8" => false,
        "utf16le" | "utf-16le" => true,
        other => {
            return Err(CmdError::Params(format!(
                "unsupported `encoding` `{other}` (expected `utf8` or `utf16le`)"
            )));
        }
    };
    let bytes = io::export_custom_dictionary(path, &session.personal_dict, utf16le)?;
    Ok(json!({
        "path": path,
        "encoding": if utf16le { "utf16le" } else { "utf8" },
        "bytes": bytes,
        "count": session.personal_dict.len(),
    }))
}

fn style_add_rule(session: &mut Session, params: &Value) -> CmdResult {
    let id = p::req_str(params, "id")?;
    let kind_tag = p::req_str(params, "kind")?;
    let kind = parse_style_kind(kind_tag, params)?;
    let rule = StyleRule::new(id, kind)?;
    validate_style_rule(&rule)?;

    let mut candidate = session.style_guide.clone();
    let added = candidate.add_rule(rule)?;
    if added {
        session.push_undo();
        session.style_guide = candidate;
        session.invalidate_report();
    }
    Ok(json!({
        "id": id.trim(),
        "added": added,
        "count": session.style_guide.len(),
    }))
}

fn parse_style_kind(kind_tag: &str, params: &Value) -> Result<StyleRuleKind, CmdError> {
    match kind_tag {
        "preferred_term" => Ok(StyleRuleKind::PreferredTerm {
            discouraged: p::req_str(params, "discouraged")?.to_owned(),
            preferred: p::req_str(params, "preferred")?.to_owned(),
            rationale: p::req_str(params, "rationale")?.to_owned(),
        }),
        "brand_casing" => Ok(StyleRuleKind::BrandCasing {
            exact: p::req_str(params, "exact")?.to_owned(),
            rationale: p::req_str(params, "rationale")?.to_owned(),
        }),
        "pattern" => Ok(StyleRuleKind::PatternRule {
            pattern: p::req_str(params, "pattern")?.to_owned(),
            replacement: p::opt_str(params, "replacement")?.map(ToOwned::to_owned),
            rationale: p::req_str(params, "rationale")?.to_owned(),
        }),
        other => Err(CmdError::Params(format!(
            "unsupported `kind` `{other}` (expected `preferred_term`, `brand_casing`, or `pattern`)"
        ))),
    }
}

fn style_remove_rule(session: &mut Session, params: &Value) -> CmdResult {
    let id = p::req_str(params, "id")?;
    let mut candidate = session.style_guide.clone();
    let removed = candidate.remove_rule(id)?;
    if removed {
        session.push_undo();
        session.style_guide = candidate;
        session.invalidate_report();
    }
    Ok(json!({
        "id": id.trim(),
        "removed": removed,
        "count": session.style_guide.len(),
    }))
}

fn style_list(session: &mut Session, _params: &Value) -> CmdResult {
    let rules = serde_json::to_value(session.style_guide().rules())
        .map_err(|e| CmdError::Failed(format!("failed to serialize style rules: {e}")))?;
    Ok(json!({
        "rules": rules,
        "count": session.style_guide().len(),
    }))
}

fn style_export(session: &mut Session, params: &Value) -> CmdResult {
    p::require_object_or_empty(params)?;
    let path = p::opt_str(params, "path")?;
    let count = session.style_guide().len();
    match path {
        Some(path) => {
            let (json_text, bytes) = io::export_style_guide_file(path, session.style_guide())?;
            Ok(json!({
                "path": path,
                "bytes": bytes,
                "count": count,
                "json": json_text,
            }))
        }
        None => {
            let json_text = io::serialize_style_guide_json(session.style_guide())?;
            let bytes = json_text.len();
            Ok(json!({
                "bytes": bytes,
                "count": count,
                "json": json_text,
            }))
        }
    }
}

fn style_import(session: &mut Session, params: &Value) -> CmdResult {
    p::require_object(params)?;
    let path = p::opt_str(params, "path")?;
    let raw_json = p::opt_str(params, "json")?;
    let (imported, source, imported_path) = match (path, raw_json) {
        (Some(path), None) => (io::import_style_guide_file(path)?, "path", Some(path)),
        (None, Some(raw)) => (io::parse_style_guide_json(raw)?, "json", None),
        (Some(_), Some(_)) => {
            return Err(CmdError::Params(
                "provide either `path` or `json`, not both".to_owned(),
            ));
        }
        (None, None) => {
            return Err(CmdError::Params(
                "either `path` or `json` is required".to_owned(),
            ));
        }
    };
    let imported_count = imported.len();
    session.push_undo();
    session.style_guide = imported;
    session.invalidate_report();

    let mut result = json!({
        "imported": imported_count,
        "count": session.style_guide.len(),
        "source": source,
    });
    if let Some(p) = imported_path
        && let Some(obj) = result.as_object_mut()
    {
        obj.insert("path".to_owned(), Value::String(p.to_owned()));
    }
    Ok(result)
}

fn style_preset(session: &mut Session, params: &Value) -> CmdResult {
    p::require_object(params)?;
    let raw_preset = p::req_str(params, "preset")?;
    let (preset_name, guide) = build_preset_style_guide(raw_preset)?;
    session.push_undo();
    session.style_guide = guide;
    session.invalidate_report();
    let rules = serde_json::to_value(session.style_guide.rules())
        .map_err(|e| CmdError::Failed(format!("failed to serialize style rules: {e}")))?;
    Ok(json!({
        "preset": preset_name,
        "count": session.style_guide.len(),
        "rules": rules,
    }))
}

#[derive(Clone, Copy)]
enum PresetRuleSpec {
    Preferred {
        id: &'static str,
        discouraged: &'static str,
        preferred: &'static str,
        rationale: &'static str,
    },
    Brand {
        id: &'static str,
        exact: &'static str,
        rationale: &'static str,
    },
}

const ACADEMIC_PRESET_RULES: &[PresetRuleSpec] = &[
    PresetRuleSpec::Preferred {
        id: "academic-no-contraction-dont",
        discouraged: "don't",
        preferred: "do not",
        rationale: "Academic style prefers uncontracted verb forms.",
    },
    PresetRuleSpec::Preferred {
        id: "academic-no-contraction-cant",
        discouraged: "can't",
        preferred: "cannot",
        rationale: "Academic style prefers uncontracted verb forms.",
    },
    PresetRuleSpec::Preferred {
        id: "academic-no-contraction-wont",
        discouraged: "won't",
        preferred: "will not",
        rationale: "Academic style prefers uncontracted verb forms.",
    },
    PresetRuleSpec::Preferred {
        id: "academic-prefer-numerous",
        discouraged: "a lot of",
        preferred: "numerous",
        rationale: "Use precise academic quantifiers instead of informal phrasing.",
    },
    PresetRuleSpec::Preferred {
        id: "academic-prefer-demonstrates",
        discouraged: "shows that",
        preferred: "demonstrates that",
        rationale: "Use formal scholarly verbs when presenting evidence.",
    },
    PresetRuleSpec::Preferred {
        id: "academic-prefer-children",
        discouraged: "kids",
        preferred: "children",
        rationale: "Prefer formal terminology in academic writing.",
    },
];

const TECHNICAL_PRESET_RULES: &[PresetRuleSpec] = &[
    PresetRuleSpec::Preferred {
        id: "tech-prefer-use",
        discouraged: "utilize",
        preferred: "use",
        rationale: "Technical documentation prefers plain, direct verbs.",
    },
    PresetRuleSpec::Preferred {
        id: "tech-prefer-before",
        discouraged: "prior to",
        preferred: "before",
        rationale: "Prefer simple prepositions in technical instructions.",
    },
    PresetRuleSpec::Preferred {
        id: "tech-prefer-to",
        discouraged: "in order to",
        preferred: "to",
        rationale: "Keep procedural steps concise.",
    },
    PresetRuleSpec::Brand {
        id: "tech-casing-json",
        exact: "JSON",
        rationale: "Use uppercase for the JSON format acronym.",
    },
    PresetRuleSpec::Brand {
        id: "tech-casing-api",
        exact: "API",
        rationale: "Use uppercase for the API acronym.",
    },
    PresetRuleSpec::Brand {
        id: "tech-casing-http",
        exact: "HTTP",
        rationale: "Use uppercase for the HTTP protocol acronym.",
    },
];

const MARKETING_PRESET_RULES: &[PresetRuleSpec] = &[
    PresetRuleSpec::Preferred {
        id: "mkt-prefer-help",
        discouraged: "assist",
        preferred: "help",
        rationale: "Use warm, customer-friendly verbs in marketing copy.",
    },
    PresetRuleSpec::Preferred {
        id: "mkt-prefer-buy",
        discouraged: "purchase",
        preferred: "buy",
        rationale: "Prefer conversational action verbs for readers.",
    },
    PresetRuleSpec::Preferred {
        id: "mkt-prefer-get",
        discouraged: "obtain",
        preferred: "get",
        rationale: "Keep calls to action direct and approachable.",
    },
    PresetRuleSpec::Preferred {
        id: "mkt-prefer-start",
        discouraged: "commence",
        preferred: "start",
        rationale: "Use energetic, everyday language.",
    },
    PresetRuleSpec::Preferred {
        id: "mkt-prefer-free",
        discouraged: "complimentary",
        preferred: "free",
        rationale: "Communicate value clearly without formal jargon.",
    },
];

const CONCISE_PRESET_RULES: &[PresetRuleSpec] = &[
    PresetRuleSpec::Preferred {
        id: "concise-because",
        discouraged: "due to the fact that",
        preferred: "because",
        rationale: "Replace wordy connective phrases with a single word.",
    },
    PresetRuleSpec::Preferred {
        id: "concise-if",
        discouraged: "in the event that",
        preferred: "if",
        rationale: "Replace conditional filler with `if`.",
    },
    PresetRuleSpec::Preferred {
        id: "concise-now",
        discouraged: "at this point in time",
        preferred: "now",
        rationale: "Replace temporal filler with `now`.",
    },
    PresetRuleSpec::Preferred {
        id: "concise-about",
        discouraged: "with regard to",
        preferred: "about",
        rationale: "Use direct prepositions.",
    },
    PresetRuleSpec::Preferred {
        id: "concise-can",
        discouraged: "has the ability to",
        preferred: "can",
        rationale: "Use active modal verbs instead of noun phrases.",
    },
    PresetRuleSpec::Preferred {
        id: "concise-to",
        discouraged: "in order to",
        preferred: "to",
        rationale: "Remove redundant infinitive lead-ins.",
    },
];

fn build_preset_style_guide(raw_preset: &str) -> Result<(&'static str, StyleGuide), CmdError> {
    let canonical = raw_preset.trim().to_ascii_lowercase();
    let (name, specs): (&'static str, &[PresetRuleSpec]) = match canonical.as_str() {
        "academic" => ("academic", ACADEMIC_PRESET_RULES),
        "technical" => ("technical", TECHNICAL_PRESET_RULES),
        "marketing" => ("marketing", MARKETING_PRESET_RULES),
        "concise" => ("concise", CONCISE_PRESET_RULES),
        _ => {
            return Err(CmdError::Params(format!(
                "unsupported `preset` `{}` (expected `academic`, `technical`, `marketing`, or `concise`)",
                raw_preset.trim()
            )));
        }
    };

    let mut guide = StyleGuide::new();
    for spec in specs {
        let (id, kind) = match *spec {
            PresetRuleSpec::Preferred {
                id,
                discouraged,
                preferred,
                rationale,
            } => (
                id,
                StyleRuleKind::PreferredTerm {
                    discouraged: discouraged.to_owned(),
                    preferred: preferred.to_owned(),
                    rationale: rationale.to_owned(),
                },
            ),
            PresetRuleSpec::Brand {
                id,
                exact,
                rationale,
            } => (
                id,
                StyleRuleKind::BrandCasing {
                    exact: exact.to_owned(),
                    rationale: rationale.to_owned(),
                },
            ),
        };
        let rule = StyleRule::new(id, kind)?;
        validate_style_rule(&rule)?;
        let _ = guide.add_rule(rule)?;
    }
    Ok((name, guide))
}

fn snippet_add(session: &mut Session, params: &Value) -> CmdResult {
    let prefix = p::req_str(params, "prefix")?;
    let title = p::req_str(params, "title")?;
    let body = p::req_str(params, "body")?;
    let mut candidate = session.snippets.clone();
    let added = candidate.add(prefix, title, body)?;
    if added {
        session.push_undo();
        session.snippets = candidate;
    }
    Ok(json!({
        "prefix": prefix.trim().to_ascii_lowercase(),
        "added": added,
        "count": session.snippets.len(),
    }))
}

fn snippet_remove(session: &mut Session, params: &Value) -> CmdResult {
    let prefix = p::req_str(params, "prefix")?;
    let mut candidate = session.snippets.clone();
    let removed = candidate.remove(prefix)?;
    if removed {
        session.push_undo();
        session.snippets = candidate;
    }
    Ok(json!({
        "prefix": prefix.trim().to_ascii_lowercase(),
        "removed": removed,
        "count": session.snippets.len(),
    }))
}

fn snippet_expand(session: &mut Session, params: &Value) -> CmdResult {
    let prefix = p::req_str(params, "prefix")?;
    let values = parse_string_map(params, "values")?;
    let expanded = session.snippets().expand(prefix, &values)?;
    Ok(json!({
        "prefix": prefix.trim().to_ascii_lowercase(),
        "text": expanded,
    }))
}

fn parse_string_map(params: &Value, key: &str) -> Result<BTreeMap<String, String>, CmdError> {
    let Some(raw) = params.get(key) else {
        return Ok(BTreeMap::new());
    };
    if raw.is_null() {
        return Ok(BTreeMap::new());
    }
    let Some(obj) = raw.as_object() else {
        return Err(CmdError::Params(format!(
            "`{key}` must be a JSON object mapping placeholder names to strings"
        )));
    };
    let mut map = BTreeMap::new();
    for (k, v) in obj {
        let Some(val_str) = v.as_str() else {
            return Err(CmdError::Params(format!("`{key}.{k}` must be a string")));
        };
        map.insert(k.clone(), val_str.to_owned());
    }
    Ok(map)
}

fn snippet_list(session: &mut Session, _params: &Value) -> CmdResult {
    let snippets = serde_json::to_value(session.snippets().list())
        .map_err(|e| CmdError::Failed(format!("failed to serialize snippets: {e}")))?;
    Ok(json!({
        "snippets": snippets,
        "count": session.snippets().len(),
    }))
}

fn ai_status(session: &mut Session, _params: &Value) -> CmdResult {
    let consent = session.ai.consent_status(session.doc.len_bytes())?;
    let proposal = session.ai.pending_proposal.as_ref();
    Ok(json!({
        "locality": session.ai.mode.as_str(),
        "endpoint": session.ai.endpoint,
        "consent": consent,
        "local_engines": session.ai.local_engines(),
        "selected_profile": session.ai.selected_profile.as_str(),
        "selected_onnx_model": session.ai.selected_onnx_model,
        "has_pending_proposal": proposal.is_some(),
        "pending_proposal": proposal,
    }))
}

fn ai_models(session: &mut Session, _params: &Value) -> CmdResult {
    let models = session.ai.list_onnx_models();
    Ok(json!({
        "cache_dir": session.ai.model_cache_dir.to_string_lossy(),
        "selected_profile": session.ai.selected_profile.as_str(),
        "selected_onnx_model": session.ai.selected_onnx_model,
        "profiles": crate::LocalModelProfile::ALL.iter().map(|p| json!({
            "id": p.as_str(),
            "label": p.display_label(),
            "footprint": p.estimated_footprint(),
        })).collect::<Vec<_>>(),
        "count": models.len(),
        "models": models,
    }))
}

fn ai_select_model(session: &mut Session, params: &Value) -> CmdResult {
    let profile = p::req_str(params, "profile")?;
    session.ai.select_model_profile(profile)?;
    if session.ai.selected_profile == crate::LocalModelProfile::Deterministic {
        session.set_gector_tagger(None);
    } else if !session.has_gector_tagger() {
        session.activate_builtin_quantized_gector();
    }
    Ok(json!({
        "selected_profile": session.ai.selected_profile.as_str(),
        "selected_label": session.ai.selected_profile.display_label(),
        "footprint": session.ai.selected_profile.estimated_footprint(),
        "selected_onnx_model": session.ai.selected_onnx_model,
        "gector_active": session.has_gector_tagger(),
        "gector_quantized": session.gector_is_quantized(),
        "local_engines": session.ai.local_engines(),
    }))
}

fn ai_install_model(session: &mut Session, params: &Value) -> CmdResult {
    let model_id = p::req_str(params, "model_id")?;
    let installed = session.ai.install_onnx_model(model_id)?;
    Ok(json!({
        "installed": true,
        "model": installed,
        "local_engines": session.ai.local_engines(),
    }))
}

fn ai_consent(session: &mut Session, params: &Value) -> CmdResult {
    p::require_object(params)?;
    let granted = params
        .get("granted")
        .and_then(Value::as_bool)
        .ok_or_else(|| CmdError::Params("`granted` (boolean) is required".to_owned()))?;
    if let Some(raw_locality) = p::opt_str(params, "locality")? {
        session.ai.mode = AiLocalityMode::parse(raw_locality)?;
    }
    if let Some(endpoint) = p::opt_str(params, "endpoint")? {
        let trimmed = endpoint.trim();
        if trimmed.is_empty() {
            return Err(CmdError::Params("`endpoint` must not be empty".to_owned()));
        }
        session.ai.endpoint = trimmed.to_owned();
    }
    let consent = session.ai.set_consent(granted)?;
    Ok(json!({
        "locality": session.ai.mode.as_str(),
        "endpoint": session.ai.endpoint,
        "consent": consent,
    }))
}

fn ai_rewrite(session: &mut Session, params: &Value) -> CmdResult {
    p::require_object_or_empty(params)?;
    let detail = p::opt_str(params, "instruction")?.unwrap_or("");
    let proposal = session
        .ai
        .stage_proposal(AiMode::Rewrite, session.doc.text(), detail)?;
    Ok(json!({ "proposal": proposal }))
}

fn ai_adjust_tone(session: &mut Session, params: &Value) -> CmdResult {
    p::require_object_or_empty(params)?;
    let tone = p::opt_str(params, "tone")?.unwrap_or("formal");
    let proposal = session
        .ai
        .stage_proposal(AiMode::AdjustTone, session.doc.text(), tone)?;
    Ok(json!({ "proposal": proposal }))
}

fn ai_summarize(session: &mut Session, params: &Value) -> CmdResult {
    p::require_object_or_empty(params)?;
    let max_sent = p::opt_u64(params, "max_sentences")?.unwrap_or(2);
    let proposal =
        session
            .ai
            .stage_proposal(AiMode::Summarize, session.doc.text(), &max_sent.to_string())?;
    Ok(json!({ "proposal": proposal }))
}

fn ai_expand(session: &mut Session, params: &Value) -> CmdResult {
    p::require_object_or_empty(params)?;
    let detail = p::opt_str(params, "instruction")?.unwrap_or("");
    let proposal = session
        .ai
        .stage_proposal(AiMode::Expand, session.doc.text(), detail)?;
    Ok(json!({ "proposal": proposal }))
}

fn ai_draft(session: &mut Session, params: &Value) -> CmdResult {
    let prompt = p::req_str(params, "prompt")?;
    let proposal = session
        .ai
        .stage_proposal(AiMode::Draft, session.doc.text(), prompt)?;
    Ok(json!({ "proposal": proposal }))
}

fn ai_apply_result(session: &mut Session, params: &Value) -> CmdResult {
    p::require_object_or_empty(params)?;
    let requested_id = p::opt_u64(params, "proposal_id")?;
    let proposal = session
        .ai
        .pending_proposal
        .clone()
        .ok_or_else(|| CmdError::Disabled("no pending AI proposal".to_owned()))?;
    if let Some(expected) = requested_id
        && proposal.id != expected
    {
        return Err(CmdError::Params(format!(
            "pending AI proposal id is {}, got {expected}",
            proposal.id
        )));
    }
    let mut candidate = session.doc.clone();
    let stats = candidate.set_text(&proposal.proposed)?;
    session.commit_full_text(candidate);
    session.ai.pending_proposal = None;
    Ok(json!({
        "applied_proposal_id": proposal.id,
        "stats": stats_json(stats),
    }))
}

fn ai_discard_result(session: &mut Session, _params: &Value) -> CmdResult {
    let discarded = session.ai.pending_proposal.take();
    Ok(json!({
        "discarded": discarded.is_some(),
        "proposal_id": discarded.map(|p| p.id),
    }))
}

fn similarity_check(session: &mut Session, params: &Value) -> CmdResult {
    let directory = p::req_str(params, "directory")?;
    let corpus = io::load_local_corpus(directory)?;
    let report = check_local_similarity(session.doc.text(), &corpus)?;
    session.last_similarity = Some(report.clone());
    serde_json::to_value(&report)
        .map_err(|e| CmdError::Failed(format!("failed to serialize similarity report: {e}")))
}

fn citations_validate(session: &mut Session, params: &Value) -> CmdResult {
    let bibtex = p::req_str(params, "bibtex")?;
    let entries = parse_bibtex_entries(bibtex)?;
    let diagnostics = validate_citations(&entries);
    session.last_citation_issues = diagnostics.clone();
    Ok(json!({
        "entry_count": entries.len(),
        "issues": diagnostics,
    }))
}

fn citations_format(session: &mut Session, params: &Value) -> CmdResult {
    let bibtex = p::req_str(params, "bibtex")?;
    let style_raw = p::req_str(params, "style")?;
    let style = CitationStyle::parse(style_raw)?;
    let entries = parse_bibtex_entries(bibtex)?;
    let diagnostics = validate_citations(&entries);
    let formatted = format_bibliography(&entries, style);
    session.last_citation_issues = diagnostics.clone();
    session.last_citations = formatted.clone();
    Ok(json!({
        "style": style.as_str(),
        "formatted": formatted,
        "issues": diagnostics,
    }))
}

fn translate_configure(session: &mut Session, params: &Value) -> CmdResult {
    p::require_object(params)?;
    let mut next = session.doc.live_translation.clone();
    if let Some(enabled) = p::opt_bool(params, "enabled")? {
        next.enabled = enabled;
    }
    if let Some(raw_src) = params.get("source_lang") {
        if raw_src.is_null() {
            next.source_lang = None;
        } else if let Some(tag) = raw_src.as_str() {
            next.source_lang = Some(validate_lang_tag(tag, "source_lang")?);
        } else {
            return Err(CmdError::Params(
                "`source_lang` must be a string or null".to_owned(),
            ));
        }
    }
    if let Some(tag) = p::opt_str(params, "target_lang")? {
        next.target_lang = validate_lang_tag(tag, "target_lang")?;
    }
    session.doc.live_translation = next;
    Ok(translate_status_json(session))
}

fn translate_live(session: &mut Session, params: &Value) -> CmdResult {
    p::require_object_or_empty(params)?;
    let explicit_text = p::opt_str(params, "text")?;
    let apply = p::opt_bool(params, "apply")?.unwrap_or(false);
    let result = translate::translate_live(session, explicit_text, apply)?;
    Ok(json!({
        "span": result.span.map(|s| json!({ "start": s.start(), "end": s.end() })),
        "source_text": result.source_text,
        "translated_text": result.translated_text,
        "source_lang": result.source_lang,
        "target_lang": result.target_lang,
        "backend": result.backend,
        "applied": result.applied,
        "text": session.doc.text(),
    }))
}

fn translate_status(session: &mut Session, params: &Value) -> CmdResult {
    p::require_object_or_empty(params)?;
    Ok(translate_status_json(session))
}

fn translate_status_json(session: &Session) -> Value {
    let cloud_consent_granted = matches!(
        session.ai_consent_status(),
        Ok(grammarcraft_core::AiConsentStatus::Granted { .. })
    );
    let cfg = &session.doc.live_translation;
    json!({
        "enabled": cfg.enabled,
        "source_lang": cfg.source_lang,
        "target_lang": cfg.target_lang,
        "cloud_consent_granted": cloud_consent_granted,
    })
}

fn overlay_status(session: &mut Session, params: &Value) -> CmdResult {
    p::require_object_or_empty(params)?;
    Ok(json!({
        "adapter": session.os_bridge.adapter_name(),
        "capabilities": session.os_bridge.capabilities(),
        "last_anchor": session.last_overlay_anchor,
        "last_app": session.last_overlay_app,
    }))
}

fn overlay_capture(session: &mut Session, params: &Value) -> CmdResult {
    p::require_object_or_empty(params)?;
    let auto_translate =
        p::opt_bool(params, "auto_translate")?.unwrap_or(session.doc.live_translation.enabled);

    let Some(selection) = session
        .os_bridge
        .capture_selection()
        .map_err(CmdError::Failed)?
    else {
        return Err(CmdError::Disabled(
            "no external OS selection available".to_owned(),
        ));
    };

    if selection.text.len() > MAX_DOCUMENT_BYTES {
        return Err(CoreError::TextTooLong {
            max: MAX_DOCUMENT_BYTES,
        }
        .into());
    }
    if selection.text.trim().is_empty() {
        return Err(CmdError::Disabled(
            "captured external selection is empty".to_owned(),
        ));
    }

    let mut candidate = session.doc.clone();
    candidate.set_text(&selection.text)?;
    session.push_undo();
    session.doc = candidate;
    session.rich_docx = None;
    session.invalidate_report();
    session.last_overlay_anchor = selection.anchor;
    session.last_overlay_app = selection.app_name.clone();

    let mut translation_json = Value::Null;
    let mut translated = false;
    if auto_translate {
        match translate::translate_live_with(session, None, true, true) {
            Ok(live_res) => {
                translated = live_res.applied;
                translation_json = json!({
                    "source_text": live_res.source_text,
                    "translated_text": live_res.translated_text,
                    "source_lang": live_res.source_lang,
                    "target_lang": live_res.target_lang,
                    "backend": live_res.backend,
                    "applied": live_res.applied,
                });
            }
            Err(CmdError::Disabled(_)) => {}
            Err(err) => return Err(err),
        }
    }

    let (report, doc_text) = session.analyze(None)?;
    let report_val = report_json(report, doc_text);
    Ok(json!({
        "captured": true,
        "adapter": session.os_bridge.adapter_name(),
        "app_name": selection.app_name,
        "anchor": selection.anchor,
        "translated": translated,
        "translation": translation_json,
        "text": session.doc.text(),
        "language": report_val.get("language").cloned().unwrap_or(Value::Null),
        "stats": report_val.get("stats").cloned().unwrap_or(Value::Null),
        "issues": report_val.get("issues").cloned().unwrap_or_else(|| json!([])),
        "score": report_val.get("score").cloned().unwrap_or(Value::Null),
        "tone": report_val.get("tone").cloned().unwrap_or(Value::Null),
    }))
}

fn overlay_apply(session: &mut Session, params: &Value) -> CmdResult {
    p::require_object_or_empty(params)?;
    let apply_all = p::opt_bool(params, "apply_all")?.unwrap_or(false);
    if apply_all {
        let _ = review_apply_all(session, &json!({}))?;
    }
    let final_text = session.doc.text().to_owned();
    session
        .os_bridge
        .replace_selection(&final_text)
        .map_err(CmdError::Failed)?;
    Ok(json!({
        "applied": true,
        "adapter": session.os_bridge.adapter_name(),
        "text": final_text,
        "bytes": final_text.len(),
    }))
}

fn report_json(report: &AnalysisReport, doc_text: &str) -> Value {
    report_json_with_options(report, doc_text, 0, 0, None)
}

fn dataset_generate(_session: &mut Session, params: &Value) -> CmdResult {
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

fn dataset_tag(_session: &mut Session, params: &Value) -> CmdResult {
    p::require_object(params)?;
    let src = p::req_str(params, "src")?;
    let tgt = p::req_str(params, "tgt")?;
    crate::dataset::tag_pair_json(src, tgt)
}

fn dataset_eval_frozen(_session: &mut Session, params: &Value) -> CmdResult {
    p::require_object_or_empty(params)?;
    let filter = crate::dataset::parse_language_filter(p::opt_str(params, "lang")?)?;
    let seed = p::opt_u64(params, "seed")?
        .unwrap_or(grammarcraft_rules::synthetic::CorruptionConfig::default().seed);
    Ok(crate::dataset::eval_frozen_json(filter, seed))
}

fn model_train_calibrate(session: &mut Session, params: &Value) -> CmdResult {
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

fn model_quantize(session: &mut Session, params: &Value) -> CmdResult {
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

fn model_benchmark_latency(_session: &mut Session, params: &Value) -> CmdResult {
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

fn model_infer(session: &mut Session, params: &Value) -> CmdResult {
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

fn review_clarity_tone(session: &mut Session, params: &Value) -> CmdResult {
    p::require_object_or_empty(params)?;
    let text = p::opt_str(params, "text")?;
    let lang = p::opt_str(params, "lang")?.or(p::opt_str(params, "language")?);
    let defaults = crate::ClarityToneOptions::default();
    let options = crate::ClarityToneOptions {
        include_clarity: p::opt_bool(params, "include_clarity")?
            .unwrap_or(defaults.include_clarity),
        include_tone: p::opt_bool(params, "include_tone")?.unwrap_or(defaults.include_tone),
        include_inclusive_formality: p::opt_bool(params, "include_inclusive_formality")?
            .unwrap_or(defaults.include_inclusive_formality),
        include_regional_variants: p::opt_bool(params, "include_regional_variants")?
            .unwrap_or(defaults.include_regional_variants),
    };
    let byte_offset = p::opt_u64(params, "offset")?
        .and_then(|v| usize::try_from(v).ok())
        .unwrap_or(0);
    let char_offset = p::opt_u64(params, "char_offset")?
        .and_then(|v| usize::try_from(v).ok())
        .unwrap_or(0);
    session.analyze_clarity_tone_json(text, lang, options, byte_offset, char_offset)
}

fn review_rewrite(session: &mut Session, params: &Value) -> CmdResult {
    p::require_object_or_empty(params)?;
    let explicit_text = p::opt_str(params, "text")?;
    if let Some(text) = explicit_text
        && text.len() > MAX_DOCUMENT_BYTES
    {
        return Err(CoreError::TextTooLong {
            max: MAX_DOCUMENT_BYTES,
        }
        .into());
    }
    let explicit_lang = p::opt_str(params, "lang")?
        .or(p::opt_str(params, "language")?)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let text = explicit_text.unwrap_or_else(|| session.doc.text());
    let lang = match explicit_lang {
        Some(tag) => tag,
        None if explicit_text.is_some() => "auto",
        None => {
            let session_lang = session.language_tag().trim();
            if session_lang.is_empty() {
                "auto"
            } else {
                session_lang
            }
        }
    };
    let report = grammarcraft_rules::rewrite::suggest_rewrites(text, lang);
    let proposals: Vec<Value> = report
        .proposals
        .into_iter()
        .map(|proposal| {
            json!({
                "original": proposal.original,
                "rewritten": proposal.rewritten,
                "reason": proposal.reason,
                "savings_chars": proposal.savings_chars,
                "start": proposal.start,
                "end": proposal.end,
                "char_start": proposal.char_start,
                "char_end": proposal.char_end,
            })
        })
        .collect();
    Ok(json!({
        "language": report.language,
        "proposals": proposals,
    }))
}

pub(crate) fn clarity_tone_report_json(
    report: &crate::ClarityToneReport,
    doc_text: &str,
    options: crate::ClarityToneOptions,
    byte_offset: usize,
    char_offset: usize,
    cache_hits: u64,
    cache_misses: u64,
) -> Value {
    let issues: Vec<Value> = report
        .issues
        .iter()
        .map(|issue| {
            let excerpt = issue.span.slice(doc_text).unwrap_or("");
            let (rel_char_start, rel_char_end) =
                grammarcraft_core::byte_span_to_char_offsets(doc_text, issue.span);
            let replacements: Vec<Value> = issue
                .replacements
                .iter()
                .map(|r| json!({ "text": r.text, "label": r.label }))
                .collect();
            json!({
                "id": issue.id.get(),
                "rule_id": issue.rule_id,
                "category": issue.category.as_str(),
                "severity": issue.severity.as_str(),
                "confidence": issue.confidence.as_str(),
                "confidence_score": issue.confidence_score(),
                "source": issue.source().as_str(),
                "start": issue.span.start().saturating_add(byte_offset),
                "end": issue.span.end().saturating_add(byte_offset),
                "char_start": rel_char_start.saturating_add(char_offset),
                "char_end": rel_char_end.saturating_add(char_offset),
                "excerpt": excerpt,
                "title": issue.title,
                "explanation": issue.explanation,
                "replacements": replacements,
            })
        })
        .collect();
    json!({
        "module": "clarity_tone",
        "off_hot_path": true,
        "language": report.language_tag,
        "readability": report.readability,
        "tone": report.tone,
        "issues": issues,
        "options": {
            "include_clarity": options.include_clarity,
            "include_tone": options.include_tone,
            "include_inclusive_formality": options.include_inclusive_formality,
            "include_regional_variants": options.include_regional_variants,
        },
        "cache_hits": cache_hits,
        "cache_misses": cache_misses,
    })
}

pub(crate) fn report_json_with_options(
    report: &AnalysisReport,
    doc_text: &str,
    byte_offset: usize,
    char_offset: usize,
    categories_filter: Option<&[IssueCategory]>,
) -> Value {
    let issues: Vec<Value> = report
        .issues
        .iter()
        .filter(|issue| categories_filter.is_none_or(|allowed| allowed.contains(&issue.category)))
        .map(|issue| {
            let excerpt = issue.span.slice(doc_text).unwrap_or("");
            let (rel_char_start, rel_char_end) =
                grammarcraft_core::byte_span_to_char_offsets(doc_text, issue.span);
            let replacements: Vec<Value> = issue
                .replacements
                .iter()
                .map(|r| json!({ "text": r.text, "label": r.label }))
                .collect();
            json!({
                "id": issue.id.get(),
                "rule_id": issue.rule_id,
                "category": issue.category.as_str(),
                "severity": issue.severity.as_str(),
                "confidence": issue.confidence.as_str(),
                "confidence_score": issue.confidence_score(),
                "source": issue.source().as_str(),
                "start": issue.span.start().saturating_add(byte_offset),
                "end": issue.span.end().saturating_add(byte_offset),
                "char_start": rel_char_start.saturating_add(char_offset),
                "char_end": rel_char_end.saturating_add(char_offset),
                "excerpt": excerpt,
                "title": issue.title,
                "explanation": issue.explanation,
                "replacements": replacements,
            })
        })
        .collect();
    json!({
        "language": report.language_tag,
        "stats": stats_json(report.stats),
        "issues": issues,
        "readability": report.readability,
        "score": report.score,
        "tone": report.tone,
    })
}

fn stats_json(stats: TextStats) -> Value {
    json!({
        "bytes": stats.bytes,
        "chars": stats.chars,
        "words": stats.words,
        "sentences": stats.sentences,
        "paragraphs": stats.paragraphs,
    })
}

fn goals_json(goals: &WritingGoals) -> Value {
    json!({
        "audience": goals.audience.as_str(),
        "formality": goals.formality.as_str(),
        "context": goals.context.as_str(),
        "purpose": goals.purpose.as_str(),
        "inclusive_language": goals.inclusive_language,
    })
}

fn goals_json_with_lang(goals: &WritingGoals, language: &str) -> Value {
    json!({
        "audience": goals.audience.as_str(),
        "formality": goals.formality.as_str(),
        "context": goals.context.as_str(),
        "purpose": goals.purpose.as_str(),
        "inclusive_language": goals.inclusive_language,
        "language": language,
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
