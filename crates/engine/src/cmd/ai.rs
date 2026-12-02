//! AI assistant, consent, local model catalog, and proposal command handlers.

use grammarcraft_core::{AiLocalityMode, AiMode};
use serde_json::{Value, json};

use super::{p, stats_json};
use crate::{CmdError, CmdResult, Session};

pub(super) fn ai_status(session: &mut Session, _params: &Value) -> CmdResult {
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

pub(super) fn ai_models(session: &mut Session, _params: &Value) -> CmdResult {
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

pub(super) fn ai_select_model(session: &mut Session, params: &Value) -> CmdResult {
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

pub(super) fn ai_install_model(session: &mut Session, params: &Value) -> CmdResult {
    let model_id = p::req_str(params, "model_id")?;
    let installed = session.ai.install_onnx_model(model_id)?;
    Ok(json!({
        "installed": true,
        "model": installed,
        "local_engines": session.ai.local_engines(),
    }))
}

pub(super) fn ai_consent(session: &mut Session, params: &Value) -> CmdResult {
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

pub(super) fn ai_rewrite(session: &mut Session, params: &Value) -> CmdResult {
    p::require_object_or_empty(params)?;
    let detail = p::opt_str(params, "instruction")?.unwrap_or("");
    let proposal = session
        .ai
        .stage_proposal(AiMode::Rewrite, session.doc.text(), detail)?;
    Ok(json!({ "proposal": proposal }))
}

pub(super) fn ai_adjust_tone(session: &mut Session, params: &Value) -> CmdResult {
    p::require_object_or_empty(params)?;
    let tone = p::opt_str(params, "tone")?.unwrap_or("formal");
    let proposal = session
        .ai
        .stage_proposal(AiMode::AdjustTone, session.doc.text(), tone)?;
    Ok(json!({ "proposal": proposal }))
}

pub(super) fn ai_summarize(session: &mut Session, params: &Value) -> CmdResult {
    p::require_object_or_empty(params)?;
    let max_sent = p::opt_u64(params, "max_sentences")?.unwrap_or(2);
    let proposal =
        session
            .ai
            .stage_proposal(AiMode::Summarize, session.doc.text(), &max_sent.to_string())?;
    Ok(json!({ "proposal": proposal }))
}

pub(super) fn ai_expand(session: &mut Session, params: &Value) -> CmdResult {
    p::require_object_or_empty(params)?;
    let detail = p::opt_str(params, "instruction")?.unwrap_or("");
    let proposal = session
        .ai
        .stage_proposal(AiMode::Expand, session.doc.text(), detail)?;
    Ok(json!({ "proposal": proposal }))
}

pub(super) fn ai_draft(session: &mut Session, params: &Value) -> CmdResult {
    let prompt = p::req_str(params, "prompt")?;
    let proposal = session
        .ai
        .stage_proposal(AiMode::Draft, session.doc.text(), prompt)?;
    Ok(json!({ "proposal": proposal }))
}

pub(super) fn ai_apply_result(session: &mut Session, params: &Value) -> CmdResult {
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

pub(super) fn ai_discard_result(session: &mut Session, _params: &Value) -> CmdResult {
    let discarded = session.ai.pending_proposal.take();
    Ok(json!({
        "discarded": discarded.is_some(),
        "proposal_id": discarded.map(|p| p.id),
    }))
}
