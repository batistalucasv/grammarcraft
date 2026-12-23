//! The engine: a [`Session`], its command registry, bounded undo/redo,
//! atomic persistence and automation root confinement.
//!
//! Layering: this crate is layer 2 and depends on `grammarcraft-core` (L0) and
//! `grammarcraft-rules` (L1). Front ends depend on `grammarcraft-engine` only
//! and route every user-visible action through [`Session::run`].
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

pub mod ai;
mod cmd;
pub mod dataset;
mod docx_sync;
mod error;
pub mod file_access;
pub mod gector_onnx;
pub mod hotkey;
mod io;
mod onnx_manifest;
pub mod os_bridge;
mod translate;
pub mod wordcraft_bridge;

pub use ai::{
    AiBackend, CraftProviderBackend, HttpModelTransport, InstalledOnnxModel, LocalModelProfile,
    LocalOfflineBackend, MockModelTransport, ModelTransport, OnnxModelManifest, OnnxModelSpec,
    OnnxModelStatus, RtenTextModelRunner,
};
pub use cmd::{CommandSpec, Registry, registry};
pub use error::{CmdError, CmdResult};
pub use gector_onnx::auto_discover_onnx_bundle;

/// Returns whether the optional `rten` ONNX runtime feature is enabled in this build.
pub const fn onnx_runtime_enabled() -> bool {
    cfg!(feature = "onnx")
}
pub use grammarcraft_core::{IssueCategory, MAX_DOCUMENT_BYTES};
pub use grammarcraft_rules::AnalysisReport;
pub use grammarcraft_rules::clarity_tone::{ClarityToneOptions, ClarityToneReport};
pub use hotkey::{
    GlobalHotkeyListener, HotkeyBinding, MAX_HOTKEY_BYTES, MockHotkeyListener,
    PlatformHotkeyListener, run_hotkey_overlay_once,
};
pub use os_bridge::{
    AnchorRect, MockOsTextBridge, OsOverlayCapabilities, OsSelection, OsTextBridge,
    PlatformOsBridge,
};
pub use wordcraft_bridge::WordCraftControlBridge;

use std::collections::{BTreeMap, VecDeque};

use grammarcraft_core::{
    AiProposal, CitationValidationIssue, Document, IgnoredIssueSet, MAX_UNDO_STEPS,
    PersonalDictionary, SimilarityReport, SnippetCatalog, StyleGuide, WritingGoals,
};
use grammarcraft_rules::AnalysisEngine;
use serde_json::Value;

use crate::ai::AiSessionState;

#[derive(Debug, Clone, PartialEq)]
struct HistorySnapshot {
    doc: Document,
    rich_docx: Option<craft_wordmodel::Document>,
    goals: WritingGoals,
    language_tag: String,
    personal_dict: PersonalDictionary,
    ignored: IgnoredIssueSet,
    style_guide: StyleGuide,
    snippets: SnippetCatalog,
}

/// One editing session: the document, goals, dictionary, style guide, snippets,
/// bounded history and analysis cache.
#[derive(Debug)]
pub struct Session {
    doc: Document,
    rich_docx: Option<craft_wordmodel::Document>,
    goals: WritingGoals,
    language_tag: String,
    personal_dict: PersonalDictionary,
    ignored: IgnoredIssueSet,
    style_guide: StyleGuide,
    snippets: SnippetCatalog,
    engine: AnalysisEngine,
    clarity_tone: grammarcraft_rules::clarity_tone::ClarityToneAnalyzer,
    onnx_specialists: BTreeMap<String, gector_onnx::GectorOnnxSpecialist>,
    undo_stack: VecDeque<HistorySnapshot>,
    redo_stack: VecDeque<HistorySnapshot>,
    last_report: Option<AnalysisReport>,
    pub(crate) ai: AiSessionState,
    last_similarity: Option<SimilarityReport>,
    last_citations: Vec<String>,
    last_citation_issues: Vec<CitationValidationIssue>,
    pub(crate) os_bridge: std::sync::Arc<dyn OsTextBridge>,
    pub(crate) last_overlay_anchor: Option<AnchorRect>,
    pub(crate) last_overlay_app: Option<String>,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            doc: Document::new(),
            rich_docx: None,
            goals: WritingGoals::default(),
            language_tag: "en-US".to_owned(),
            personal_dict: PersonalDictionary::new(),
            ignored: IgnoredIssueSet::new(),
            style_guide: StyleGuide::new(),
            snippets: SnippetCatalog::new(),
            engine: AnalysisEngine::new(),
            clarity_tone: grammarcraft_rules::clarity_tone::ClarityToneAnalyzer::new(),
            onnx_specialists: BTreeMap::new(),
            undo_stack: VecDeque::new(),
            redo_stack: VecDeque::new(),
            last_report: None,
            ai: AiSessionState::default(),
            last_similarity: None,
            last_citations: Vec::new(),
            last_citation_issues: Vec::new(),
            os_bridge: std::sync::Arc::new(PlatformOsBridge),
            last_overlay_anchor: None,
            last_overlay_app: None,
        }
    }
}

impl Session {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_os_bridge(&mut self, bridge: std::sync::Arc<dyn OsTextBridge>) {
        self.os_bridge = bridge;
    }

    pub fn os_bridge(&self) -> &dyn OsTextBridge {
        self.os_bridge.as_ref()
    }

    pub fn last_overlay_anchor(&self) -> Option<AnchorRect> {
        self.last_overlay_anchor
    }

    pub fn last_overlay_app(&self) -> Option<&str> {
        self.last_overlay_app.as_deref()
    }

    pub fn doc(&self) -> &Document {
        &self.doc
    }

    pub fn rich_docx(&self) -> Option<&craft_wordmodel::Document> {
        self.rich_docx.as_ref()
    }

    pub fn goals(&self) -> &WritingGoals {
        &self.goals
    }

    pub fn language_tag(&self) -> &str {
        &self.language_tag
    }

    pub fn personal_dict(&self) -> &PersonalDictionary {
        &self.personal_dict
    }

    pub fn ignored(&self) -> &IgnoredIssueSet {
        &self.ignored
    }

    pub fn style_guide(&self) -> &StyleGuide {
        &self.style_guide
    }

    pub fn snippets(&self) -> &SnippetCatalog {
        &self.snippets
    }

    pub fn last_report(&self) -> Option<&AnalysisReport> {
        self.last_report.as_ref()
    }

    pub fn pending_ai_proposal(&self) -> Option<&AiProposal> {
        self.ai.pending_proposal.as_ref()
    }

    pub fn has_pending_ai_proposal(&self) -> bool {
        self.ai.pending_proposal.is_some()
    }

    pub fn ai_locality_mode(&self) -> grammarcraft_core::AiLocalityMode {
        self.ai.mode
    }

    pub fn set_ai_locality_mode(&mut self, mode: grammarcraft_core::AiLocalityMode) {
        self.ai.mode = mode;
    }

    pub fn ai_consent_status(&self) -> Result<grammarcraft_core::AiConsentStatus, CmdError> {
        self.ai.consent_status(self.doc.len_bytes())
    }

    pub fn configure_ai_storage(
        &mut self,
        consent_path: Option<std::path::PathBuf>,
        history_path: Option<std::path::PathBuf>,
        secret_store: std::sync::Arc<dyn craft_ai_native::secrets::SecretStore>,
    ) {
        self.ai
            .configure_storage(consent_path, history_path, secret_store);
    }

    pub fn enable_desktop_ai_storage(&mut self) {
        self.ai.enable_desktop_storage();
    }

    pub fn store_ai_secret(&self, key_ref: &str, value: &str) -> Result<(), CmdError> {
        self.ai.store_secret(key_ref, value)
    }

    #[cfg(test)]
    pub(crate) fn has_ai_secret(&self, key_ref: &str) -> Result<bool, CmdError> {
        self.ai.has_secret(key_ref)
    }

    pub fn selected_model_profile(&self) -> LocalModelProfile {
        self.ai.selected_profile
    }

    pub fn selected_onnx_model(&self) -> Option<&str> {
        self.ai.selected_onnx_model.as_deref()
    }

    pub fn set_gector_tagger(
        &mut self,
        tagger: Option<grammarcraft_rules::gector_model::CompactGectorTagger>,
    ) {
        self.engine.set_gector_tagger(tagger);
    }

    pub fn set_quantized_gector_tagger(
        &mut self,
        tagger: Option<grammarcraft_rules::gector_model::QuantizedGectorTagger>,
    ) {
        self.engine.set_quantized_gector_tagger(tagger);
    }

    pub fn gector_tagger(&self) -> Option<&grammarcraft_rules::gector_model::CompactGectorTagger> {
        self.engine.gector_tagger()
    }

    pub fn quantized_gector_tagger(
        &self,
    ) -> Option<&grammarcraft_rules::gector_model::QuantizedGectorTagger> {
        self.engine.quantized_gector_tagger()
    }

    pub const fn gector_is_quantized(&self) -> bool {
        self.engine.gector_is_quantized()
    }

    pub const fn has_gector_tagger(&self) -> bool {
        self.engine.has_gector_tagger()
    }

    /// Activates the cached clean-room built-in distilled & INT8-quantized GECToR tagger
    /// (`OnceLock`-backed so repeated activations across sessions are instant).
    pub fn activate_builtin_quantized_gector(&mut self) {
        static BUILTIN_INT8: std::sync::OnceLock<
            grammarcraft_rules::gector_model::QuantizedGectorTagger,
        > = std::sync::OnceLock::new();
        let tagger = BUILTIN_INT8
            .get_or_init(grammarcraft_rules::gector_model::QuantizedGectorTagger::builtin_default)
            .clone();
        self.engine.set_quantized_gector_tagger(Some(tagger));
        self.ai.selected_profile = crate::LocalModelProfile::GectorCompactInt8;
    }

    /// Loads an FP32 (v1) or INT8 (v2) GECToR artifact file and activates it on this session.
    pub fn load_gector_artifact_file(&mut self, path: &std::path::Path) -> Result<(), CmdError> {
        match crate::gector_onnx::LoadedGectorArtifact::load_any(path)? {
            crate::gector_onnx::LoadedGectorArtifact::Fp32(a) => {
                self.engine.set_gector_tagger(Some(a.to_tagger()?));
                self.ai.selected_profile = crate::LocalModelProfile::GectorBalancedInt8;
            }
            crate::gector_onnx::LoadedGectorArtifact::Int8(a) => {
                self.engine
                    .set_quantized_gector_tagger(Some(a.to_tagger()?));
                self.ai.selected_profile = crate::LocalModelProfile::GectorCompactInt8;
            }
        }
        Ok(())
    }

    /// Loads a specialized Transformer ONNX bundle directory (`gector_meta.json`, `vocab.txt`,
    /// `<model>-int8.onnx`) for its declared language family (`pt` or `en`).
    pub fn load_onnx_specialist_bundle(
        &mut self,
        dir: &std::path::Path,
    ) -> Result<String, CmdError> {
        let specialist = gector_onnx::GectorOnnxSpecialist::load_bundle_dir(dir)?;
        let key = lang_family_key(specialist.lang()).to_owned();
        let label = format!("{} ({})", specialist.model_id(), specialist.lang());
        self.onnx_specialists.insert(key, specialist);
        self.last_report = None;
        Ok(label)
    }

    pub fn loaded_onnx_specialists(&self) -> Vec<String> {
        self.onnx_specialists
            .values()
            .map(|s| format!("{} ({})", s.model_id(), s.lang()))
            .collect()
    }

    /// Loads configured PT-BR and EN-US ONNX specialist bundles without failing on
    /// missing optional slots.
    ///
    /// Resolution order per slot:
    /// 1. Explicit directory passed by caller (`onnx_pt_dir` / `onnx_en_dir`)
    /// 2. Environment variable (`GRAMMARCRAFT_ONNX_PT_DIR` / `GRAMMARCRAFT_ONNX_EN_DIR`)
    /// 3. XDG auto-discovery (`active-pt-br` / `active-en-us`) via [`auto_discover_onnx_bundle`]
    ///
    /// Returns the human-readable labels of all successfully loaded specialists.
    pub fn load_configured_onnx_specialists(
        &mut self,
        onnx_pt_dir: Option<&std::path::Path>,
        onnx_en_dir: Option<&std::path::Path>,
    ) -> Vec<String> {
        if !onnx_runtime_enabled() {
            return Vec::new();
        }
        let mut loaded = Vec::new();
        let slots = [
            (onnx_pt_dir, "GRAMMARCRAFT_ONNX_PT_DIR", "active-pt-br"),
            (onnx_en_dir, "GRAMMARCRAFT_ONNX_EN_DIR", "active-en-us"),
        ];
        for (explicit_dir, env_var, slot) in slots {
            let candidate = resolve_onnx_slot_dir(explicit_dir, env_var, slot);
            if let Some(dir) = candidate {
                match self.load_onnx_specialist_bundle(&dir) {
                    Ok(label) => loaded.push(label),
                    Err(err) => {
                        eprintln!(
                            "warning: skipping ONNX specialist `{}`: {err}",
                            dir.display()
                        );
                    }
                }
            }
        }
        loaded
    }

    fn merge_onnx_specialist_for(
        &self,
        lang: &str,
        text: &str,
        report: &mut AnalysisReport,
    ) -> Result<(), CmdError> {
        let key = lang_family_key(lang);
        if let Some(specialist) = self.onnx_specialists.get(key) {
            specialist.merge_into_report(text, report, &self.personal_dict, &self.ignored)?;
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn ai_history_entries(&self) -> Result<Vec<craft_ai_core::HistoryEntry>, CmdError> {
        self.ai.history_entries()
    }

    pub fn set_cloud_provider(
        &mut self,
        model: &str,
        provider: std::sync::Arc<dyn craft_ai_core::Provider>,
    ) -> Result<(), CmdError> {
        self.ai.set_cloud_provider(model, provider)
    }

    pub fn register_local_runner(
        &mut self,
        runner: std::sync::Arc<dyn craft_ai_client::ModelRunner>,
        weights_path: std::path::PathBuf,
        expected_sha256: Option<String>,
    ) -> Result<(), CmdError> {
        self.ai
            .register_local_runner(runner, weights_path, expected_sha256)
    }

    pub fn local_engines(&self) -> Vec<String> {
        self.ai.local_engines()
    }

    #[cfg(test)]
    pub(crate) fn loaded_local_model_info(&self) -> Option<craft_ai_client::LoadedModelInfo> {
        self.ai.loaded_local_model_info()
    }

    #[cfg(test)]
    pub(crate) fn unload_local_model(&mut self) -> craft_ai_client::Unloaded {
        self.ai.unload_local_model()
    }

    pub fn set_model_cache_dir(&mut self, dir: std::path::PathBuf) {
        self.ai.set_model_cache_dir(dir);
    }

    pub fn model_cache_dir(&self) -> &std::path::Path {
        &self.ai.model_cache_dir
    }

    pub fn set_model_transport(&mut self, transport: std::sync::Arc<dyn ModelTransport>) {
        self.ai.set_model_transport(transport);
    }

    pub fn set_onnx_manifest(&mut self, manifest: OnnxModelManifest) -> Result<(), CmdError> {
        self.ai.set_onnx_manifest(manifest)
    }

    pub fn last_similarity(&self) -> Option<&SimilarityReport> {
        self.last_similarity.as_ref()
    }

    pub fn last_citations(&self) -> &[String] {
        &self.last_citations
    }

    pub fn last_citation_issues(&self) -> &[CitationValidationIssue] {
        &self.last_citation_issues
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn undo_len(&self) -> usize {
        self.undo_stack.len()
    }

    pub fn redo_len(&self) -> usize {
        self.redo_stack.len()
    }

    /// Runs a command by id.
    ///
    /// Unknown ids, disabled commands and bad parameters are errors, never
    /// panics: the id and the parameters can both come from a file, a socket
    /// or an agent.
    pub fn run(&mut self, id: &str, params: &Value) -> CmdResult {
        let spec = registry()
            .get(id)
            .ok_or_else(|| CmdError::UnknownCommand(id.to_owned()))?;
        if let Some(reason) = (spec.enabled)(self) {
            return Err(CmdError::Disabled(reason.to_owned()));
        }
        (spec.run)(self, params)
    }

    fn snapshot(&self) -> HistorySnapshot {
        HistorySnapshot {
            doc: self.doc.clone(),
            rich_docx: self.rich_docx.clone(),
            goals: self.goals,
            language_tag: self.language_tag.clone(),
            personal_dict: self.personal_dict.clone(),
            ignored: self.ignored.clone(),
            style_guide: self.style_guide.clone(),
            snippets: self.snippets.clone(),
        }
    }

    fn restore(&mut self, snap: HistorySnapshot) {
        self.doc = snap.doc;
        self.rich_docx = snap.rich_docx;
        self.goals = snap.goals;
        self.language_tag = snap.language_tag;
        self.personal_dict = snap.personal_dict;
        self.ignored = snap.ignored;
        self.style_guide = snap.style_guide;
        self.snippets = snap.snippets;
        self.last_report = None;
    }

    pub(crate) fn commit_full_text(&mut self, candidate: Document) -> Result<(), CmdError> {
        let mut next_docx = self.rich_docx.clone();
        if let Some(ref mut word_doc) = next_docx {
            docx_sync::sync_full_text(word_doc, self.doc.text(), candidate.text())?;
        }
        self.push_undo();
        self.doc = candidate;
        self.rich_docx = next_docx;
        self.invalidate_report();
        Ok(())
    }

    pub(crate) fn commit_span_replace(
        &mut self,
        candidate: Document,
        start: usize,
        end: usize,
        replacement: &str,
    ) -> Result<(), CmdError> {
        let mut next_docx = self.rich_docx.clone();
        if let Some(ref mut word_doc) = next_docx {
            docx_sync::sync_spans(word_doc, self.doc.text(), &[(start, end, replacement)])?;
        }
        self.push_undo();
        self.doc = candidate;
        self.rich_docx = next_docx;
        self.invalidate_report();
        Ok(())
    }

    fn push_undo(&mut self) {
        if self.undo_stack.len() >= MAX_UNDO_STEPS {
            self.undo_stack.pop_front();
        }
        self.undo_stack.push_back(self.snapshot());
        self.redo_stack.clear();
    }

    fn undo(&mut self) -> Result<(), CmdError> {
        let prev = self
            .undo_stack
            .pop_back()
            .ok_or_else(|| CmdError::Disabled("nothing to undo".to_owned()))?;
        if self.redo_stack.len() >= MAX_UNDO_STEPS {
            self.redo_stack.pop_front();
        }
        self.redo_stack.push_back(self.snapshot());
        self.restore(prev);
        Ok(())
    }

    fn redo(&mut self) -> Result<(), CmdError> {
        let next = self
            .redo_stack
            .pop_back()
            .ok_or_else(|| CmdError::Disabled("nothing to redo".to_owned()))?;
        if self.undo_stack.len() >= MAX_UNDO_STEPS {
            self.undo_stack.pop_front();
        }
        self.undo_stack.push_back(self.snapshot());
        self.restore(next);
        Ok(())
    }

    fn invalidate_report(&mut self) {
        self.last_report = None;
    }

    fn resolve_analysis_language(
        &self,
        text: &str,
        language_override: Option<&str>,
    ) -> Result<String, CmdError> {
        let candidate = match language_override {
            Some(tag) => {
                let trimmed = tag.trim();
                if trimmed.is_empty() {
                    return Err(CmdError::Params("`language` must not be empty".to_owned()));
                }
                trimmed
            }
            None => self.language_tag.as_str(),
        };
        if candidate.eq_ignore_ascii_case("auto") {
            Ok(cmd::detect_auto_language(text).to_owned())
        } else {
            Ok(candidate.to_owned())
        }
    }

    fn analyze(
        &mut self,
        language_override: Option<&str>,
    ) -> Result<(&AnalysisReport, &str), CmdError> {
        if let Some(tag) = language_override {
            let resolved = self.resolve_analysis_language(self.doc.text(), Some(tag))?;
            if resolved != self.language_tag {
                self.language_tag = resolved;
                self.last_report = None;
            }
        }
        if self.last_report.is_none() {
            let mut report = self.engine.analyze(
                &self.doc,
                Some(&self.language_tag),
                self.goals,
                &self.personal_dict,
                &self.ignored,
                &self.style_guide,
            )?;
            self.merge_onnx_specialist_for(&self.language_tag, self.doc.text(), &mut report)?;
            self.last_report = Some(report);
        }
        let report = self
            .last_report
            .as_ref()
            .ok_or_else(|| CmdError::Failed("analysis report missing".to_owned()))?;
        Ok((report, self.doc.text()))
    }

    pub fn check_delta_json(
        &mut self,
        delta_text: Option<&str>,
        language_override: Option<&str>,
        fast_only: bool,
        byte_offset: usize,
        char_offset: usize,
        categories_filter: Option<&[grammarcraft_core::IssueCategory]>,
    ) -> Result<Value, CmdError> {
        let (report, owned_text) = match delta_text {
            Some(text) if fast_only => self.analyze_fast_text(text, language_override)?,
            Some(text) => {
                let lang = self.resolve_analysis_language(text, language_override)?;
                let mut doc = Document::new();
                doc.set_text(text)?;
                let mut rep = self.engine.analyze(
                    &doc,
                    Some(&lang),
                    self.goals,
                    &self.personal_dict,
                    &self.ignored,
                    &self.style_guide,
                )?;
                self.merge_onnx_specialist_for(&lang, text, &mut rep)?;
                (rep, text.to_owned())
            }
            None if fast_only => {
                let current_text = self.doc.text().to_owned();
                self.analyze_fast_text(&current_text, language_override)?
            }
            None => {
                let (rep, text) = self.analyze(language_override)?;
                return Ok(cmd::report_json_with_options(
                    rep,
                    text,
                    byte_offset,
                    char_offset,
                    categories_filter,
                ));
            }
        };
        Ok(cmd::report_json_with_options(
            &report,
            &owned_text,
            byte_offset,
            char_offset,
            categories_filter,
        ))
    }

    pub fn analyze_fast_text(
        &mut self,
        text: &str,
        language_override: Option<&str>,
    ) -> Result<(AnalysisReport, String), CmdError> {
        let lang = self.resolve_analysis_language(text, language_override)?;
        let mut doc = Document::new();
        doc.set_text(text)?;
        let mut report = self.engine.analyze_fast(
            &doc,
            Some(&lang),
            self.goals,
            &self.personal_dict,
            &self.ignored,
            &self.style_guide,
        )?;
        self.merge_onnx_specialist_for(&lang, text, &mut report)?;
        Ok((report, text.to_owned()))
    }

    pub fn cache_stats(&self) -> (u64, u64) {
        (self.engine.cache_hits(), self.engine.cache_misses())
    }

    pub fn gector_cache_stats(&self) -> (u64, u64) {
        (
            self.engine.gector_cache_hits(),
            self.engine.gector_cache_misses(),
        )
    }

    pub fn estimated_memory_bytes(&self) -> usize {
        self.engine.estimated_memory_bytes()
    }

    pub fn clarity_tone_cache_stats(&self) -> (u64, u64) {
        (
            self.clarity_tone.cache_hits(),
            self.clarity_tone.cache_misses(),
        )
    }

    /// Runs the decoupled, optional Clarity & Tone module without touching the real-time
    /// proofing cache or mutating session state.
    pub fn analyze_clarity_tone_json(
        &mut self,
        text_override: Option<&str>,
        language_override: Option<&str>,
        options: ClarityToneOptions,
        byte_offset: usize,
        char_offset: usize,
    ) -> Result<Value, CmdError> {
        let lang = match language_override {
            Some(tag) => {
                let trimmed = tag.trim();
                if trimmed.is_empty() {
                    return Err(CmdError::Params("`language` must not be empty".to_owned()));
                }
                trimmed.to_owned()
            }
            None => self.language_tag.clone(),
        };
        let (report, owned_text) = match text_override {
            Some(text) => {
                let mut doc = Document::new();
                doc.set_text(text)?;
                let rep = self.clarity_tone.analyze(
                    &doc,
                    Some(&lang),
                    self.goals,
                    &self.personal_dict,
                    &self.ignored,
                    options,
                )?;
                (rep, text.to_owned())
            }
            None => {
                let rep = self.clarity_tone.analyze(
                    &self.doc,
                    Some(&lang),
                    self.goals,
                    &self.personal_dict,
                    &self.ignored,
                    options,
                )?;
                (rep, self.doc.text().to_owned())
            }
        };
        Ok(cmd::clarity_tone_report_json(
            &report,
            &owned_text,
            options,
            byte_offset,
            char_offset,
            self.clarity_tone.cache_hits(),
            self.clarity_tone.cache_misses(),
        ))
    }
}

#[cfg(test)]
mod tests;

fn resolve_onnx_slot_dir(
    explicit_dir: Option<&std::path::Path>,
    env_var: &str,
    slot: &str,
) -> Option<std::path::PathBuf> {
    if let Some(dir) = explicit_dir.filter(|p| !p.as_os_str().is_empty()) {
        return Some(dir.to_path_buf());
    }
    if let Ok(raw) = std::env::var(env_var) {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return Some(std::path::PathBuf::from(trimmed));
        }
    }
    gector_onnx::auto_discover_onnx_bundle(slot)
}

fn lang_family_key(lang: &str) -> &str {
    let low = lang.trim();
    // `get(..2)` is None when byte 2 is inside a multibyte char, so user tags like "aé" are safe.
    if let Some(head) = low.get(..2) {
        for family in ["pt", "en", "es"] {
            if head.eq_ignore_ascii_case(family) {
                return family;
            }
        }
    }
    low
}
