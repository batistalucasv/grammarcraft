//! Live translation command handlers.

use std::sync::Arc;

use grammarcraft_core::validate_lang_tag;
use serde_json::{Value, json};

use super::p;
use crate::{CmdError, CmdResult, Session, translate};

pub(super) fn translate_configure(session: &mut Session, params: &Value) -> CmdResult {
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
    if session.doc.live_translation != next {
        Arc::make_mut(&mut session.doc).live_translation = next;
    }
    Ok(translate_status_json(session))
}

pub(super) fn translate_live(session: &mut Session, params: &Value) -> CmdResult {
    p::require_object(params)?;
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
        "coverage": result.coverage,
        "partial": result.partial,
        "unchanged": result.unchanged,
        "text": session.doc.text(),
    }))
}

pub(super) fn translate_status(session: &mut Session, params: &Value) -> CmdResult {
    p::require_object(params)?;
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
