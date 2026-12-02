//! Proofing, clarity/tone, rewrite, and report serialization command handlers.

use grammarcraft_core::{
    CoreError, IgnoredIssueKey, Issue, IssueCategory, IssueId, MAX_DOCUMENT_BYTES,
};
use grammarcraft_rules::AnalysisReport;
use serde_json::{Value, json};

use super::{p, stats_json};
use crate::{CmdError, CmdResult, Session};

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

pub(super) fn review_check(session: &mut Session, params: &Value) -> CmdResult {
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

pub(super) fn review_apply(session: &mut Session, params: &Value) -> CmdResult {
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

pub(super) fn review_apply_all(session: &mut Session, params: &Value) -> CmdResult {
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

pub(super) fn review_dismiss(session: &mut Session, params: &Value) -> CmdResult {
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

pub(super) fn review_clarity_tone(session: &mut Session, params: &Value) -> CmdResult {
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

pub(super) fn review_rewrite(session: &mut Session, params: &Value) -> CmdResult {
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

pub(super) fn report_json(report: &AnalysisReport, doc_text: &str) -> Value {
    report_json_with_options(report, doc_text, 0, 0, None)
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
