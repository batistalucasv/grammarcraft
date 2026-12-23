//! Document, history, writing-goals, and text-statistics command handlers.

use grammarcraft_core::{Audience, Context, Formality, Purpose, WritingGoals};
use serde_json::{Value, json};

use super::{p, stats_json};
use crate::{CmdError, CmdResult, Session, io};

pub(super) fn doc_set_text(session: &mut Session, params: &Value) -> CmdResult {
    let text = p::req_str(params, "text")?;
    let mut candidate = session.doc.clone();
    let stats = candidate.set_text(text)?;
    session.commit_full_text(candidate)?;
    Ok(stats_json(stats))
}

pub(super) fn doc_get(session: &mut Session, _params: &Value) -> CmdResult {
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

pub(super) fn doc_clear(session: &mut Session, _params: &Value) -> CmdResult {
    session.push_undo();
    let cleared = session.doc.clear();
    session.rich_docx = None;
    session.invalidate_report();
    Ok(json!({ "cleared_bytes": cleared }))
}

pub(super) fn doc_save(session: &mut Session, params: &Value) -> CmdResult {
    let path = p::req_str(params, "path")?;
    let format = io::save_document(path, session)?;
    Ok(json!({ "path": path, "format": format, "bytes": session.doc.len_bytes() }))
}

pub(super) fn doc_open(session: &mut Session, params: &Value) -> CmdResult {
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

pub(super) fn history_undo(session: &mut Session, _params: &Value) -> CmdResult {
    session.undo()?;
    Ok(json!({
        "text": session.doc.text(),
        "stats": stats_json(session.doc.stats()),
        "undo_depth": session.undo_len(),
        "redo_depth": session.redo_len(),
    }))
}

pub(super) fn history_redo(session: &mut Session, _params: &Value) -> CmdResult {
    session.redo()?;
    Ok(json!({
        "text": session.doc.text(),
        "stats": stats_json(session.doc.stats()),
        "undo_depth": session.undo_len(),
        "redo_depth": session.redo_len(),
    }))
}

pub(super) fn goals_set(session: &mut Session, params: &Value) -> CmdResult {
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

pub(super) fn stats_measure(session: &mut Session, _params: &Value) -> CmdResult {
    Ok(stats_json(session.doc().stats()))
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
