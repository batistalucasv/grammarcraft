//! OS overlay bridge command handlers.

use std::sync::Arc;

use grammarcraft_core::{CoreError, Document, MAX_DOCUMENT_BYTES};
use serde_json::{Value, json};

use super::p;
use super::review::{report_json, review_apply_all};
use crate::{CmdError, CmdResult, Session, translate};

pub(super) fn overlay_status(session: &mut Session, params: &Value) -> CmdResult {
    p::require_object(params)?;
    Ok(json!({
        "adapter": session.os_bridge.adapter_name(),
        "capabilities": session.os_bridge.capabilities(),
        "last_anchor": session.last_overlay_anchor,
        "last_app": session.last_overlay_app,
    }))
}

pub(super) fn overlay_capture(session: &mut Session, params: &Value) -> CmdResult {
    p::require_object(params)?;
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

    let mut candidate = Document::clone(&session.doc);
    candidate.set_text(&selection.text)?;
    let mut next = session.snapshot();
    next.doc = Arc::new(candidate);
    next.rich_docx = None;
    next.file = session.new_document_id();
    session.commit(next);
    // The source application still has this text; only changes to it are unsaved.
    session.mark_unbound();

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
                    "coverage": live_res.coverage,
                    "partial": live_res.partial,
                    "unchanged": live_res.unchanged,
                });
            }
            Err(CmdError::Disabled(_)) => {}
            Err(err) => return Err(err),
        }
    }

    let (report, doc_text) = session.analyze(None)?;
    let report_val = report_json(report, doc_text);
    session.last_overlay_anchor = selection.anchor;
    session.last_overlay_app = selection.app_name.clone();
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

pub(super) fn overlay_apply(session: &mut Session, params: &Value) -> CmdResult {
    p::require_object(params)?;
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
