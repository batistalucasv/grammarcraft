//! Proofing, clarity/tone, rewrite, and report serialization command handlers.

use std::sync::Arc;

use grammarcraft_core::{
    CoreError, Document, IgnoredIssueKey, IgnoredIssueSet, Issue, IssueCategory, IssueId,
    MAX_DOCUMENT_BYTES,
};
use grammarcraft_rules::AnalysisReport;
use serde_json::{Value, json};

use super::{p, stats_json};
use crate::{CmdError, CmdResult, Session};

pub(crate) fn detect_auto_language(text: &str) -> &'static str {
    grammarcraft_rules::detect_language(text)
}

pub(super) fn review_check(session: &mut Session, params: &Value) -> CmdResult {
    p::require_object(params)?;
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
    let mut candidate = Document::clone(&session.doc);
    let stats = candidate.replace_span(issue.span, &replacement)?;
    session.commit_span_replace(
        candidate,
        issue.span.start(),
        issue.span.end(),
        &replacement,
    )?;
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

    let chosen: Vec<(Issue, String)> = {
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
    let spans: Vec<(usize, usize, &str)> = chosen
        .iter()
        .map(|(issue, text)| (issue.span.start(), issue.span.end(), text.as_str()))
        .collect();
    // The new text is built once: replacing span by span rescans the whole document each time.
    let text = session.doc.text();
    let outdated = || CmdError::Failed("the document changed since it was checked".to_owned());
    let mut updated = String::with_capacity(text.len());
    let mut copied = 0usize;
    for &(start, end, replacement) in &spans {
        updated.push_str(text.get(copied..start).ok_or_else(outdated)?);
        updated.push_str(replacement);
        copied = end;
    }
    updated.push_str(text.get(copied..).ok_or_else(outdated)?);
    let mut candidate = Document::clone(&session.doc);
    let stats = candidate.replace_span(session.doc.span(0, text.len())?, &updated)?;
    let mut next_docx = session.rich_docx.as_deref().cloned();
    if let Some(word_doc) = next_docx.as_mut() {
        crate::docx_sync::sync_spans(word_doc, session.doc.text(), &spans)?;
    }

    if candidate != *session.doc {
        let mut next = session.snapshot();
        next.doc = Arc::new(candidate);
        next.rich_docx = next_docx.map(Arc::new);
        session.commit(next);
    }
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
    let mut ignored = IgnoredIssueSet::clone(&session.ignored);
    let added = ignored.ignore(key)?;
    let mut next = session.snapshot();
    next.ignored = Arc::new(ignored);
    session.commit(next);
    Ok(json!({
        "dismissed_issue_id": raw_id,
        "added": added,
        "ignored_count": session.ignored.len(),
    }))
}

pub(super) fn review_clarity_tone(session: &mut Session, params: &Value) -> CmdResult {
    p::require_object(params)?;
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
    p::require_object(params)?;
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
