#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

use std::sync::{Mutex, OnceLock};

use grammarcraft_core::{
    Audience, Context, Document, Formality, IgnoredIssueSet, MAX_DOCUMENT_BYTES,
    PersonalDictionary, Purpose, StyleGuide, WritingGoals, byte_span_to_char_offsets,
};
use grammarcraft_rules::AnalysisEngine;
use grammarcraft_rules::clarity_tone::{ClarityToneAnalyzer, ClarityToneOptions};
use grammarcraft_rules::gector_model::QuantizedGectorTagger;
use serde::{Deserialize, Serialize};

const MAX_PERSONAL_DICTIONARY_ENTRIES: usize = 2_000;
const MAX_REQUEST_ENVELOPE_BYTES: usize = 131_072;

#[derive(Debug, Deserialize)]
struct AnalyzeRequest {
    text: String,
    #[serde(default)]
    lang: Option<String>,
    #[serde(default)]
    audience: Option<String>,
    #[serde(default)]
    formality: Option<String>,
    #[serde(default)]
    context: Option<String>,
    #[serde(default)]
    purpose: Option<String>,
    #[serde(default)]
    inclusive_language: bool,
    #[serde(default)]
    fast_only: bool,
    #[serde(default)]
    model_profile: Option<String>,
    #[serde(default)]
    offset: usize,
    #[serde(default)]
    char_offset: usize,
    #[serde(default)]
    personal_dictionary: Vec<String>,
}

#[derive(Debug, Serialize)]
struct IssueDto {
    rule_id: String,
    category: String,
    severity: String,
    source: String,
    confidence_score: f32,
    start: usize,
    end: usize,
    char_start: usize,
    char_end: usize,
    title: String,
    explanation: String,
    replacements: Vec<String>,
}

#[derive(Debug, Serialize)]
struct AnalyzeResponse {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    language_tag: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    score: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    word_count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    flesch_reading_ease: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    model_profile: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    gector_quantized: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    issues: Option<Vec<IssueDto>>,
}

fn error_response(msg: impl Into<String>) -> String {
    let resp = AnalyzeResponse {
        ok: false,
        error: Some(msg.into()),
        language_tag: None,
        score: None,
        word_count: None,
        flesch_reading_ease: None,
        model_profile: None,
        gector_quantized: None,
        issues: None,
    };
    serde_json::to_string(&resp)
        .unwrap_or_else(|_| r#"{"ok":false,"error":"serialization failed"}"#.to_owned())
}

fn parse_goals(req: &AnalyzeRequest) -> WritingGoals {
    let mut goals = WritingGoals {
        inclusive_language: req.inclusive_language,
        ..WritingGoals::default()
    };
    if let Some(a) = req.audience.as_deref()
        && let Ok(parsed) = Audience::parse(a)
    {
        goals.audience = parsed;
    }
    if let Some(f) = req.formality.as_deref()
        && let Ok(parsed) = Formality::parse(f)
    {
        goals.formality = parsed;
    }
    if let Some(c) = req.context.as_deref()
        && let Ok(parsed) = Context::parse(c)
    {
        goals.context = parsed;
    }
    if let Some(p) = req.purpose.as_deref()
        && let Ok(parsed) = Purpose::parse(p)
    {
        goals.purpose = parsed;
    }
    goals
}

fn detect_language(text: &str) -> &'static str {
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

fn build_personal_dictionary(entries: &[String]) -> PersonalDictionary {
    let mut dict = PersonalDictionary::new();
    for raw in entries.iter().take(MAX_PERSONAL_DICTIONARY_ENTRIES) {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let _ = dict.add(trimmed);
    }
    dict
}

fn cached_builtin_int8() -> QuantizedGectorTagger {
    static BUILTIN_INT8: OnceLock<QuantizedGectorTagger> = OnceLock::new();
    BUILTIN_INT8
        .get_or_init(QuantizedGectorTagger::builtin_default)
        .clone()
}

fn want_gector_int8(profile: Option<&str>) -> bool {
    matches!(
        profile
            .map(str::trim)
            .map(str::to_ascii_lowercase)
            .as_deref(),
        Some("gector-compact-int8" | "gector-balanced-int8" | "compact" | "int8")
    )
}

/// Pure-Rust JSON analyzer used by both the `wasm32` ABI and native unit tests.
pub fn analyze_request_json(input: &str) -> String {
    if input.len() > MAX_DOCUMENT_BYTES + MAX_REQUEST_ENVELOPE_BYTES {
        return error_response("request exceeds maximum document bounds");
    }
    let req: AnalyzeRequest = match serde_json::from_str(input) {
        Ok(r) => r,
        Err(e) => return error_response(format!("invalid JSON request: {e}")),
    };
    let mut doc = Document::new();
    if let Err(e) = doc.set_text(&req.text) {
        return error_response(format!("document error: {e}"));
    }
    let resolved_lang = match req.lang.as_deref().map(str::trim) {
        None | Some("") | Some("auto") => detect_language(&req.text),
        Some(explicit) => explicit,
    };
    let goals = parse_goals(&req);
    let personal_dict = build_personal_dictionary(&req.personal_dictionary);
    let use_gector = want_gector_int8(req.model_profile.as_deref());

    static ENGINE_STATE: OnceLock<Mutex<AnalysisEngine>> = OnceLock::new();
    let engine_lock = ENGINE_STATE.get_or_init(|| Mutex::new(AnalysisEngine::new()));
    let Ok(mut engine) = engine_lock.lock() else {
        return error_response("analysis engine lock poisoned");
    };
    if use_gector && !engine.gector_is_quantized() {
        engine.set_quantized_gector_tagger(Some(cached_builtin_int8()));
    } else if !use_gector && engine.has_gector_tagger() {
        engine.set_gector_tagger(None);
    }
    let gector_quantized = engine.gector_is_quantized();
    let active_profile = if gector_quantized {
        "gector-compact-int8"
    } else {
        "deterministic"
    };

    let analyze_res = if req.fast_only {
        engine.analyze_fast(
            &doc,
            Some(resolved_lang),
            goals,
            &personal_dict,
            &IgnoredIssueSet::new(),
            &StyleGuide::default(),
        )
    } else {
        engine.analyze(
            &doc,
            Some(resolved_lang),
            goals,
            &personal_dict,
            &IgnoredIssueSet::new(),
            &StyleGuide::default(),
        )
    };
    let report = match analyze_res {
        Ok(r) => r,
        Err(e) => return error_response(format!("analysis error: {e}")),
    };

    let issues = report
        .issues
        .into_iter()
        .map(|issue| {
            let source = issue.source().as_str().to_owned();
            let confidence_score = issue.confidence_score();
            let (rel_c_start, rel_c_end) = byte_span_to_char_offsets(doc.text(), issue.span);
            IssueDto {
                rule_id: issue.rule_id,
                category: format!("{:?}", issue.category),
                severity: format!("{:?}", issue.severity),
                source,
                confidence_score,
                start: issue.span.start().saturating_add(req.offset),
                end: issue.span.end().saturating_add(req.offset),
                char_start: rel_c_start.saturating_add(req.char_offset),
                char_end: rel_c_end.saturating_add(req.char_offset),
                title: issue.title,
                explanation: issue.explanation,
                replacements: issue.replacements.into_iter().map(|r| r.text).collect(),
            }
        })
        .collect();

    let resp = AnalyzeResponse {
        ok: true,
        error: None,
        language_tag: Some(report.language_tag),
        score: Some(report.score.score),
        word_count: Some(report.stats.words),
        flesch_reading_ease: Some(report.readability.flesch_reading_ease),
        model_profile: Some(active_profile.to_owned()),
        gector_quantized: Some(gector_quantized),
        issues: Some(issues),
    };
    serde_json::to_string(&resp)
        .unwrap_or_else(|_| r#"{"ok":false,"error":"serialization failed"}"#.to_owned())
}

#[derive(Debug, Deserialize)]
struct ClarityToneRequest {
    text: String,
    #[serde(default)]
    lang: Option<String>,
    #[serde(default)]
    audience: Option<String>,
    #[serde(default)]
    formality: Option<String>,
    #[serde(default)]
    context: Option<String>,
    #[serde(default)]
    purpose: Option<String>,
    #[serde(default)]
    inclusive_language: bool,
    #[serde(default = "default_true")]
    include_clarity: bool,
    #[serde(default = "default_true")]
    include_tone: bool,
    #[serde(default)]
    offset: usize,
    #[serde(default)]
    char_offset: usize,
}

const fn default_true() -> bool {
    true
}

#[derive(Debug, Serialize)]
struct ClarityToneResponse {
    ok: bool,
    module: &'static str,
    off_hot_path: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    language_tag: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    flesch_reading_ease: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    dominant_tones: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    issues: Option<Vec<IssueDto>>,
}

fn clarity_tone_error(msg: impl Into<String>) -> String {
    let resp = ClarityToneResponse {
        ok: false,
        module: "clarity_tone",
        off_hot_path: true,
        error: Some(msg.into()),
        language_tag: None,
        flesch_reading_ease: None,
        dominant_tones: None,
        issues: None,
    };
    serde_json::to_string(&resp)
        .unwrap_or_else(|_| r#"{"ok":false,"error":"serialization failed"}"#.to_owned())
}

/// Pure-Rust off-hot-path Clarity & Tone JSON analyzer (Phase 5).
pub fn analyze_clarity_tone_json(input: &str) -> String {
    if input.len() > MAX_DOCUMENT_BYTES + 16_384 {
        return clarity_tone_error("request exceeds maximum document bounds");
    }
    let req: ClarityToneRequest = match serde_json::from_str(input) {
        Ok(r) => r,
        Err(e) => return clarity_tone_error(format!("invalid JSON request: {e}")),
    };
    let mut doc = Document::new();
    if let Err(e) = doc.set_text(&req.text) {
        return clarity_tone_error(format!("document error: {e}"));
    }
    let resolved_lang = match req.lang.as_deref().map(str::trim) {
        None | Some("") | Some("auto") => detect_language(&req.text),
        Some(explicit) => explicit,
    };
    let goals = parse_goals(&AnalyzeRequest {
        text: String::new(),
        lang: None,
        audience: req.audience,
        formality: req.formality,
        context: req.context,
        purpose: req.purpose,
        inclusive_language: req.inclusive_language,
        fast_only: false,
        model_profile: None,
        offset: req.offset,
        char_offset: req.char_offset,
        personal_dictionary: Vec::new(),
    });
    let options = ClarityToneOptions {
        include_clarity: req.include_clarity,
        include_tone: req.include_tone,
        include_inclusive_formality: req.include_clarity,
        include_regional_variants: req.include_clarity,
    };
    let mut analyzer = ClarityToneAnalyzer::new();
    let report = match analyzer.analyze(
        &doc,
        Some(resolved_lang),
        goals,
        &PersonalDictionary::new(),
        &IgnoredIssueSet::new(),
        options,
    ) {
        Ok(r) => r,
        Err(e) => return clarity_tone_error(format!("clarity_tone error: {e}")),
    };

    let issues = report
        .issues
        .into_iter()
        .map(|issue| {
            let source = issue.source().as_str().to_owned();
            let confidence_score = issue.confidence_score();
            let (rel_c_start, rel_c_end) = byte_span_to_char_offsets(doc.text(), issue.span);
            IssueDto {
                rule_id: issue.rule_id,
                category: format!("{:?}", issue.category),
                severity: format!("{:?}", issue.severity),
                source,
                confidence_score,
                start: issue.span.start().saturating_add(req.offset),
                end: issue.span.end().saturating_add(req.offset),
                char_start: rel_c_start.saturating_add(req.char_offset),
                char_end: rel_c_end.saturating_add(req.char_offset),
                title: issue.title,
                explanation: issue.explanation,
                replacements: issue.replacements.into_iter().map(|r| r.text).collect(),
            }
        })
        .collect();
    let dominant_tones = report
        .tone
        .dominant
        .into_iter()
        .map(|sig| format!("{:?}", sig.kind))
        .collect();

    let resp = ClarityToneResponse {
        ok: true,
        module: "clarity_tone",
        off_hot_path: true,
        error: None,
        language_tag: Some(report.language_tag),
        flesch_reading_ease: Some(report.readability.flesch_reading_ease),
        dominant_tones: Some(dominant_tones),
        issues: Some(issues),
    };
    serde_json::to_string(&resp)
        .unwrap_or_else(|_| r#"{"ok":false,"error":"serialization failed"}"#.to_owned())
}

#[derive(Debug, Deserialize)]
struct RewriteRequest {
    text: String,
    #[serde(default)]
    lang: Option<String>,
    #[serde(default)]
    language: Option<String>,
}

#[derive(Debug, Serialize)]
struct RewriteProposalDto {
    original: String,
    rewritten: String,
    reason: String,
    savings_chars: usize,
    start: usize,
    end: usize,
    char_start: usize,
    char_end: usize,
}

#[derive(Debug, Serialize)]
struct RewriteResponse {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    language: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    proposals: Option<Vec<RewriteProposalDto>>,
}

fn rewrite_error(msg: impl Into<String>) -> String {
    let resp = RewriteResponse {
        ok: false,
        error: Some(msg.into()),
        language: None,
        proposals: None,
    };
    serde_json::to_string(&resp)
        .unwrap_or_else(|_| r#"{"ok":false,"error":"serialization failed"}"#.to_owned())
}

/// Pure-Rust whole-sentence clarity/conciseness rewrite JSON endpoint shared by WASM and native tests.
pub fn rewrite_request_json(input: &str) -> String {
    if input.len() > MAX_DOCUMENT_BYTES + 16_384 {
        return rewrite_error("request exceeds maximum document bounds");
    }
    let req: RewriteRequest = match serde_json::from_str(input) {
        Ok(r) => r,
        Err(e) => return rewrite_error(format!("invalid JSON request: {e}")),
    };
    if req.text.len() > MAX_DOCUMENT_BYTES {
        return rewrite_error(format!(
            "document text exceeds limit of {MAX_DOCUMENT_BYTES} bytes"
        ));
    }
    let resolved_lang = req
        .lang
        .as_deref()
        .or(req.language.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("auto");

    let report = grammarcraft_rules::rewrite::suggest_rewrites(&req.text, resolved_lang);
    let proposals = report
        .proposals
        .into_iter()
        .map(|p| RewriteProposalDto {
            original: p.original,
            rewritten: p.rewritten,
            reason: p.reason,
            savings_chars: p.savings_chars,
            start: p.start,
            end: p.end,
            char_start: p.char_start,
            char_end: p.char_end,
        })
        .collect();
    let resp = RewriteResponse {
        ok: true,
        error: None,
        language: Some(report.language),
        proposals: Some(proposals),
    };
    serde_json::to_string(&resp)
        .unwrap_or_else(|_| r#"{"ok":false,"error":"serialization failed"}"#.to_owned())
}

#[cfg(target_arch = "wasm32")]
mod wasm_abi {
    use core::slice;
    use std::alloc::{Layout, alloc as std_alloc, dealloc as std_dealloc};

    use super::{analyze_clarity_tone_json, analyze_request_json, rewrite_request_json};

    const MAX_WASM_ALLOC: usize = 2 * 1024 * 1024;

    #[unsafe(no_mangle)]
    pub extern "C" fn gc_alloc(len: usize) -> *mut u8 {
        if len == 0 || len > MAX_WASM_ALLOC {
            return core::ptr::null_mut();
        }
        let Ok(layout) = Layout::from_size_align(len, 1) else {
            return core::ptr::null_mut();
        };
        // SAFETY: `len > 0` and alignment is 1.
        unsafe { std_alloc(layout) }
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn gc_dealloc(ptr: *mut u8, len: usize) {
        if ptr.is_null() || len == 0 || len > MAX_WASM_ALLOC {
            return;
        }
        if let Ok(layout) = Layout::from_size_align(len, 1) {
            // SAFETY: caller passes pointer/length previously returned by `gc_alloc` or `gc_analyze_json`.
            unsafe { std_dealloc(ptr, layout) };
        }
    }

    /// Reads UTF-8 JSON from `(ptr, len)` and returns `(out_ptr << 32) | out_len`.
    /// Caller must release the returned buffer with `gc_dealloc(out_ptr, out_len)`.
    #[unsafe(no_mangle)]
    pub extern "C" fn gc_analyze_json(ptr: *const u8, len: usize) -> u64 {
        let out = if ptr.is_null() || len == 0 || len > MAX_WASM_ALLOC {
            super::error_response("invalid WASM input pointer or length")
        } else {
            // SAFETY: caller provides a valid readable buffer of `len` bytes allocated via `gc_alloc`.
            let bytes = unsafe { slice::from_raw_parts(ptr, len) };
            match core::str::from_utf8(bytes) {
                Ok(text) => analyze_request_json(text),
                Err(_) => super::error_response("input is not valid UTF-8"),
            }
        };
        let bytes = out.as_bytes();
        let out_ptr = gc_alloc(bytes.len());
        if out_ptr.is_null() {
            return 0;
        }
        // SAFETY: `out_ptr` was just allocated with `bytes.len()` bytes.
        unsafe {
            core::ptr::copy_nonoverlapping(bytes.as_ptr(), out_ptr, bytes.len());
        }
        ((out_ptr as u64) << 32) | (bytes.len() as u64)
    }

    /// Runs the decoupled Phase 5 Clarity & Tone module off the real-time keystroke hot path.
    #[unsafe(no_mangle)]
    pub extern "C" fn gc_clarity_tone_json(ptr: *const u8, len: usize) -> u64 {
        let out = if ptr.is_null() || len == 0 || len > MAX_WASM_ALLOC {
            super::clarity_tone_error("invalid WASM input pointer or length")
        } else {
            // SAFETY: caller provides a valid readable buffer of `len` bytes allocated via `gc_alloc`.
            let bytes = unsafe { slice::from_raw_parts(ptr, len) };
            match core::str::from_utf8(bytes) {
                Ok(text) => analyze_clarity_tone_json(text),
                Err(_) => super::clarity_tone_error("input is not valid UTF-8"),
            }
        };
        let bytes = out.as_bytes();
        let out_ptr = gc_alloc(bytes.len());
        if out_ptr.is_null() {
            return 0;
        }
        // SAFETY: `out_ptr` was just allocated with `bytes.len()` bytes.
        unsafe {
            core::ptr::copy_nonoverlapping(bytes.as_ptr(), out_ptr, bytes.len());
        }
        ((out_ptr as u64) << 32) | (bytes.len() as u64)
    }

    /// Runs the whole-sentence clarity/conciseness rewriter and returns `(out_ptr << 32) | out_len`.
    /// Caller must release the returned buffer with `gc_dealloc(out_ptr, out_len)`.
    #[unsafe(no_mangle)]
    pub extern "C" fn gc_rewrite_json(ptr: *const u8, len: usize) -> u64 {
        let out = if ptr.is_null() || len == 0 || len > MAX_WASM_ALLOC {
            super::rewrite_error("invalid WASM input pointer or length")
        } else {
            // SAFETY: caller provides a valid readable buffer of `len` bytes allocated via `gc_alloc`.
            let bytes = unsafe { slice::from_raw_parts(ptr, len) };
            match core::str::from_utf8(bytes) {
                Ok(text) => rewrite_request_json(text),
                Err(_) => super::rewrite_error("input is not valid UTF-8"),
            }
        };
        let bytes = out.as_bytes();
        let out_ptr = gc_alloc(bytes.len());
        if out_ptr.is_null() {
            return 0;
        }
        // SAFETY: `out_ptr` was just allocated with `bytes.len()` bytes.
        unsafe {
            core::ptr::copy_nonoverlapping(bytes.as_ptr(), out_ptr, bytes.len());
        }
        ((out_ptr as u64) << 32) | (bytes.len() as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        MAX_PERSONAL_DICTIONARY_ENTRIES, analyze_clarity_tone_json, analyze_request_json,
        build_personal_dictionary, detect_language, rewrite_request_json,
    };
    use serde_json::{Value, json};

    #[test]
    fn analyzes_english_and_portuguese_requests() {
        let en = analyze_request_json(
            r#"{"text":"This are very unique and was written by the team.","lang":"en-US"}"#,
        );
        let parsed: Value = serde_json::from_str(&en).expect("valid json");
        assert_eq!(parsed["ok"], true);
        assert_eq!(parsed["language_tag"], "en-US");
        let issues = parsed["issues"].as_array().expect("issues array");
        assert!(!issues.is_empty(), "expected issues: {parsed}");

        let pt =
            analyze_request_json(r#"{"text":"Ficou cada vez mas claro a anos.","lang":"auto"}"#);
        let parsed_pt: Value = serde_json::from_str(&pt).expect("valid json");
        assert_eq!(parsed_pt["ok"], true);
        assert_eq!(parsed_pt["language_tag"], "pt-BR");
        let pt_issues = parsed_pt["issues"].as_array().expect("issues array");
        assert_eq!(pt_issues.len(), 2, "expected 2 deduped issues: {parsed_pt}");
    }

    #[test]
    fn rejects_invalid_json_cleanly() {
        let out = analyze_request_json("{not-json");
        let parsed: Value = serde_json::from_str(&out).expect("valid json");
        assert_eq!(parsed["ok"], false);
        assert!(parsed["error"].as_str().is_some());
    }

    #[test]
    fn decoupled_clarity_tone_endpoint_runs_off_hot_path() {
        let sample = "Maybe the report was written by the team in order to make a decision. Please ship immediately, thanks!";
        let fast = analyze_request_json(&format!(
            r#"{{"text":"{sample}","lang":"en-US","fast_only":true}}"#
        ));
        let fast_parsed: Value = serde_json::from_str(&fast).expect("valid fast json");
        assert_eq!(fast_parsed["ok"], true);
        assert!(
            !fast_parsed["issues"]
                .as_array()
                .expect("issues")
                .iter()
                .any(|i| i["rule_id"]
                    .as_str()
                    .is_some_and(|r| r.starts_with("clarity.") || r.starts_with("tone.")))
        );

        let ct = analyze_clarity_tone_json(&format!(r#"{{"text":"{sample}","lang":"en-US"}}"#));
        let ct_parsed: Value = serde_json::from_str(&ct).expect("valid ct json");
        assert_eq!(ct_parsed["ok"], true);
        assert_eq!(ct_parsed["module"], "clarity_tone");
        assert_eq!(ct_parsed["off_hot_path"], true);
        assert!(!ct_parsed["issues"].as_array().expect("issues").is_empty());
        assert!(
            !ct_parsed["dominant_tones"]
                .as_array()
                .expect("tones")
                .is_empty()
        );
    }

    #[test]
    fn model_profile_activates_and_toggles_builtin_int8_gector() {
        let on = analyze_request_json(
            r#"{"text":"Voce nao pode revisar o relatorio?","lang":"pt-BR","fast_only":true,"model_profile":"gector-compact-int8"}"#,
        );
        let on_parsed: Value = serde_json::from_str(&on).expect("valid json");
        assert_eq!(on_parsed["ok"], true);
        assert_eq!(on_parsed["model_profile"], "gector-compact-int8");
        assert_eq!(on_parsed["gector_quantized"], true);

        let off = analyze_request_json(
            r#"{"text":"Voce nao pode revisar o relatorio?","lang":"pt-BR","fast_only":true,"model_profile":"deterministic"}"#,
        );
        let off_parsed: Value = serde_json::from_str(&off).expect("valid json");
        assert_eq!(off_parsed["ok"], true);
        assert_eq!(off_parsed["model_profile"], "deterministic");
        assert_eq!(off_parsed["gector_quantized"], false);
    }

    #[test]
    fn rewrite_endpoint_rewrites_pt_en_and_skips_clean_sentences() {
        let pt = rewrite_request_json(
            r#"{"text":"Tendo em vista que o prazo acabou, precisamos reagendar.","lang":"auto"}"#,
        );
        let pt_parsed: Value = serde_json::from_str(&pt).expect("valid pt rewrite json");
        assert_eq!(pt_parsed["ok"], true);
        assert_eq!(pt_parsed["language"], "pt-BR");
        let pt_proposals = pt_parsed["proposals"].as_array().expect("proposals array");
        assert_eq!(pt_proposals.len(), 1);
        assert_eq!(
            pt_proposals[0]["rewritten"],
            "Porque o prazo acabou, precisamos reagendar."
        );

        let en = rewrite_request_json(
            r#"{"text":"In order to ship faster, we simplified the build.","lang":"en-US"}"#,
        );
        let en_parsed: Value = serde_json::from_str(&en).expect("valid en rewrite json");
        assert_eq!(en_parsed["ok"], true);
        assert_eq!(en_parsed["language"], "en-US");
        let en_proposals = en_parsed["proposals"].as_array().expect("proposals array");
        assert_eq!(en_proposals.len(), 1);
        assert_eq!(
            en_proposals[0]["rewritten"],
            "To ship faster, we simplified the build."
        );

        let clean =
            rewrite_request_json(r#"{"text":"O relatório está claro e pronto.","lang":"pt-BR"}"#);
        let clean_parsed: Value = serde_json::from_str(&clean).expect("valid clean json");
        assert_eq!(clean_parsed["ok"], true);
        assert_eq!(clean_parsed["language"], "pt-BR");
        assert!(
            clean_parsed["proposals"]
                .as_array()
                .expect("proposals array")
                .is_empty()
        );
    }

    #[test]
    fn detect_language_recognizes_short_unaccented_pt_br_sentences() {
        let short_pt = "Os aluno chegou atrasado na escola.";
        assert_eq!(detect_language(short_pt), "pt-BR");

        let out = analyze_request_json(
            &json!({
                "text": short_pt,
                "lang": "auto",
                "fast_only": true,
            })
            .to_string(),
        );
        let parsed: Value = serde_json::from_str(&out).expect("valid json");
        assert_eq!(parsed["ok"], true);
        assert_eq!(parsed["language_tag"], "pt-BR");

        assert_eq!(
            detect_language("The team shipped the release yesterday."),
            "en-US"
        );
        assert_eq!(detect_language("Muchas gracias por los cambios."), "es-ES");
    }

    #[test]
    fn personal_dictionary_suppresses_spelling_issues_and_ignores_invalid_entries() {
        let text = "Vamos revisar o proejto hoje.";

        for fast_only in [true, false] {
            let baseline = analyze_request_json(
                &json!({
                    "text": text,
                    "lang": "pt-BR",
                    "fast_only": fast_only,
                })
                .to_string(),
            );
            let baseline_parsed: Value = serde_json::from_str(&baseline).expect("valid baseline");
            assert_eq!(baseline_parsed["ok"], true);
            let baseline_issues = baseline_parsed["issues"].as_array().expect("issues array");
            assert!(
                baseline_issues.iter().any(|i| i["source"] == "spelling"
                    && i["replacements"]
                        .as_array()
                        .is_some_and(|r| r.iter().any(|v| v == "projeto"))),
                "expected spelling issue for `proejto` (fast_only={fast_only}): {baseline_parsed}"
            );

            let oversized = "x".repeat(300);
            let suppressed = analyze_request_json(
                &json!({
                    "text": text,
                    "lang": "pt-BR",
                    "fast_only": fast_only,
                    "personal_dictionary": ["", "   ", "Proejto", oversized, "bad\u{0000}word"],
                })
                .to_string(),
            );
            let suppressed_parsed: Value =
                serde_json::from_str(&suppressed).expect("valid suppressed");
            assert_eq!(suppressed_parsed["ok"], true);
            let suppressed_issues = suppressed_parsed["issues"]
                .as_array()
                .expect("issues array");
            assert!(
                !suppressed_issues.iter().any(|i| i["source"] == "spelling"
                    && i["replacements"]
                        .as_array()
                        .is_some_and(|r| r.iter().any(|v| v == "projeto"))),
                "expected `proejto` spelling issue suppressed by personal_dictionary (fast_only={fast_only}): {suppressed_parsed}"
            );
        }

        let many: Vec<String> = (0..(MAX_PERSONAL_DICTIONARY_ENTRIES + 250))
            .map(|idx| format!("termo{idx}"))
            .collect();
        let dict = build_personal_dictionary(&many);
        assert_eq!(dict.len(), MAX_PERSONAL_DICTIONARY_ENTRIES);
        assert!(dict.contains("termo0"));
        assert!(!dict.contains(&format!("termo{}", MAX_PERSONAL_DICTIONARY_ENTRIES + 10)));
    }
}
