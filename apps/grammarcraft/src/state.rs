use std::sync::Arc;

use craft::automation::control::ControlChannel;
use craft::dialogs::{Answer, Dialogs, FileDialog};
use craft::host::{Host, Wake};
use craft::ui::contract::{CommandSet as _, Props as _, Show as _};
use craft::ui::runtime::commands::{ClipItem, ClipboardHandle, NavCommand};
use craft::ui::runtime::env::Label;
use craft::ui::runtime::frame::{FrameInput, FrameOutput};
use craft::ui::runtime::windows::WindowHost;
use craft::ui::shell::app::ShellApp;
use craft::ui::shell::embed::{self, CloseDecision};
use grammarcraft_core::{
    AiMode, Audience, CitationStyle, Context, Formality, Issue, IssueCategory, Purpose,
    ReadabilityMetrics, ToneProfile, WritingGoals, WritingScore,
};
use grammarcraft_engine::{AnalysisReport, CmdError, Session};
use serde_json::{Value, json};

use crate::control::ControlServer;
use crate::editor;
use crate::i18n::{tr, tr_fmt, trn};
use crate::parse::{parse_clarity_tone_view, parse_rewrite_proposals, parse_snippet_vars};
use crate::sidebar;
use crate::theme_bridge::{AppColors, ThemeMode, build_host, frame_input};
use crate::toolbar;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SidebarTab {
    #[default]
    Alerts,
    GoalsAndScore,
    Tone,
    StyleAndSnippets,
    AiAssist,
    CitationsAndSimilarity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PaneFocusTarget {
    Toolbar,
    #[default]
    Editor,
    Sidebar,
}

impl PaneFocusTarget {
    pub fn next(self) -> Self {
        match self {
            Self::Toolbar => Self::Editor,
            Self::Editor => Self::Sidebar,
            Self::Sidebar => Self::Toolbar,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Self::Toolbar => Self::Sidebar,
            Self::Editor => Self::Toolbar,
            Self::Sidebar => Self::Editor,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileAction {
    Open,
    Save,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StyleRuleDraftKind {
    #[default]
    PreferredTerm,
    BrandCasing,
}

#[derive(Debug, Clone, Default)]
pub struct StyleDraft {
    pub kind: StyleRuleDraftKind,
    pub id: String,
    pub term: String,
    pub preferred: String,
    pub rationale: String,
}

#[derive(Debug, Clone, Default)]
pub struct SnippetDraft {
    pub prefix: String,
    pub title: String,
    pub body: String,
    pub expand_vars: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RewriteSuggestion {
    pub original: String,
    pub rewritten: String,
    pub reason: String,
    pub savings_chars: usize,
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClarityToneItem {
    pub rule_id: String,
    pub category: String,
    pub title: String,
    pub explanation: String,
    pub excerpt: String,
    pub start: usize,
    pub end: usize,
    pub replacements: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ClarityToneView {
    pub language: String,
    pub issues: Vec<ClarityToneItem>,
    pub include_regional_variants: bool,
}

pub struct GrammarCraftApp {
    pub(crate) session: Session,
    pub(crate) editor_text: String,
    pub(crate) theme_mode: ThemeMode,
    pub(crate) colors: AppColors,
    pub(crate) active_tab: SidebarTab,
    pub(crate) category_filter: Option<IssueCategory>,
    pub(crate) selected_issue_id: Option<u64>,
    pub(crate) hovered_issue_id: Option<u64>,
    pub(crate) highlight_span: Option<(usize, usize)>,
    pub(crate) focused_pane: PaneFocusTarget,
    pub(crate) focus_request: Option<PaneFocusTarget>,
    pub(crate) path_bar_mode: Option<FileAction>,
    pub(crate) path_input: String,
    pub(crate) current_path: Option<String>,
    pub(crate) style_draft: StyleDraft,
    pub(crate) snippet_draft: SnippetDraft,
    pub(crate) ai_instruction: String,
    pub(crate) ai_tone: String,
    pub(crate) rewrite_proposals: Vec<RewriteSuggestion>,
    pub(crate) clarity_tone_view: Option<ClarityToneView>,
    pub(crate) clarity_include_regional: bool,
    pub(crate) citation_style: CitationStyle,
    pub(crate) bibtex_input: String,
    pub(crate) similarity_dir: String,
    pub(crate) status_notice: Option<(String, bool)>,
    pub(crate) host: Arc<Host>,
    pub(crate) quick_review: bool,
    pub(crate) overlay_mode: bool,
    pub last_live_translated: Option<String>,
    pub(crate) dialogs: Option<Dialogs<FileAction>>,
    pub(crate) control: Option<ControlChannel>,
    pub(crate) control_server: Option<ControlServer>,
}

impl Default for GrammarCraftApp {
    fn default() -> Self {
        Self::new()
    }
}

impl GrammarCraftApp {
    pub fn new() -> Self {
        let mode = ThemeMode::Light;
        let mut app = Self {
            session: Session::new(),
            editor_text: String::new(),
            theme_mode: mode,
            colors: AppColors::resolve(mode),
            active_tab: SidebarTab::Alerts,
            category_filter: None,
            selected_issue_id: None,
            hovered_issue_id: None,
            highlight_span: None,
            focused_pane: PaneFocusTarget::Editor,
            focus_request: None,
            path_bar_mode: None,
            path_input: String::new(),
            current_path: None,
            style_draft: StyleDraft::default(),
            snippet_draft: SnippetDraft::default(),
            ai_instruction: String::new(),
            ai_tone: "formal".to_owned(),
            rewrite_proposals: Vec::new(),
            clarity_tone_view: None,
            clarity_include_regional: false,
            citation_style: CitationStyle::Apa,
            bibtex_input: "@article{sample2026,\n  author = {Ada Lovelace},\n  title = {Clean-Room Writing Systems},\n  journal = {Journal of Craft},\n  year = {2026}\n}".to_owned(),
            similarity_dir: String::new(),
            status_notice: None,
            host: build_host(),
            quick_review: false,
            overlay_mode: false,
            last_live_translated: None,
            dialogs: None,
            control: None,
            control_server: None,
        };
        app.refresh_check();
        app
    }

    pub fn with_initial_text(text: &str) -> Self {
        let mut app = Self::new();
        app.editor_text = text.to_owned();
        app.set_text_and_check();
        app
    }

    pub fn with_quick_review(mut self, enabled: bool) -> Self {
        self.quick_review = enabled;
        self
    }

    pub fn with_overlay_mode(mut self, enabled: bool) -> Self {
        self.overlay_mode = enabled;
        self
    }

    pub fn with_control(mut self, channel: ControlChannel, server: Option<ControlServer>) -> Self {
        self.control = Some(channel);
        self.control_server = server;
        self
    }

    pub fn control_logic(&mut self, ctx: &egui::Context) {
        let Some(mut channel) = self.control.take() else {
            return;
        };
        let host = WindowHost::of(ctx);
        channel.poll_input(&host);
        channel.poll_access_trees(ctx);
        while let Some(req) = channel.next_request() {
            let reply = crate::control::handle_request(self, ctx, &req);
            channel.settle(req, reply, None, 0.0);
        }
        self.control = Some(channel);
    }

    pub fn install_dialogs(&mut self, ctx: &egui::Context) {
        if self.dialogs.is_none() {
            let wake_ctx = ctx.clone();
            let wake = Wake::new(move || wake_ctx.request_repaint());
            self.dialogs = Some(Dialogs::new(wake));
        }
    }

    pub fn report(&self) -> Option<&AnalysisReport> {
        self.session.last_report()
    }

    pub fn issues(&self) -> &[Issue] {
        self.report().map(|r| r.issues.as_slice()).unwrap_or(&[])
    }

    pub fn writing_score(&self) -> WritingScore {
        self.report().map(|r| r.score).unwrap_or_default()
    }

    pub fn readability(&self) -> ReadabilityMetrics {
        self.report().map(|r| r.readability).unwrap_or_default()
    }

    pub fn tone_profile(&self) -> ToneProfile {
        self.report().map(|r| r.tone.clone()).unwrap_or_default()
    }

    pub fn dispatch(&mut self, id: &str, params: Value) -> Result<Value, CmdError> {
        self.session.run(id, &params)
    }

    pub fn run_and_report(&mut self, id: &str, params: Value) -> bool {
        match self.dispatch(id, params) {
            Ok(_) => {
                self.status_notice = None;
                true
            }
            Err(err) => {
                self.status_notice = Some((err.to_string(), true));
                false
            }
        }
    }

    pub fn refresh_check(&mut self) {
        if let Err(err) = self.dispatch("review.check", json!({})) {
            self.status_notice = Some((err.to_string(), true));
        } else {
            self.reconcile_selection();
        }
    }

    /// Sends the editor text to the session. A refused edit is undone in the editor (the error
    /// notice stays), so both keep the same text; a blank editor is left as typed.
    /// Returns whether the session took the text.
    pub fn set_text_and_check(&mut self) -> bool {
        if self.session.doc().text() != self.editor_text {
            if !self.run_and_report("doc.set_text", json!({ "text": self.editor_text })) {
                if !self.editor_text.trim().is_empty() {
                    self.sync_editor_from_session();
                }
                return false;
            }
            self.rewrite_proposals.clear();
            self.clarity_tone_view = None;
            self.maybe_run_live_translation();
        }
        self.refresh_check();
        true
    }

    fn maybe_run_live_translation(&mut self) {
        if !self.session.doc().live_translation.enabled || self.editor_text.trim().is_empty() {
            return;
        }
        if !self.editor_text.ends_with(['.', '!', '?', '\n']) {
            return;
        }
        if self.last_live_translated.as_deref() == Some(self.editor_text.as_str()) {
            return;
        }
        match self.dispatch("translate.live", json!({ "apply": true })) {
            Ok(result) => {
                if result.get("applied").and_then(Value::as_bool) == Some(true) {
                    let updated = self.session.doc().text().to_owned();
                    self.editor_text = updated.clone();
                    self.last_live_translated = Some(updated);
                    self.selected_issue_id = None;
                    self.highlight_span = None;
                    let target = self.session.doc().live_translation.target_lang.clone();
                    let partial = result.get("partial").and_then(Value::as_bool) == Some(true);
                    self.status_notice = Some(if partial {
                        let pct = result
                            .get("coverage")
                            .and_then(Value::as_f64)
                            .map_or(0, |c| (c * 100.0).floor() as u32)
                            .to_string();
                        (
                            tr_fmt(
                                "Partial phrasebook translation to {lang} ({pct}% of words)",
                                &[("lang", &target), ("pct", &pct)],
                            ),
                            true,
                        )
                    } else if result.get("unchanged").and_then(Value::as_bool) == Some(true) {
                        (
                            tr_fmt(
                                "Text is already in {lang}; left unchanged",
                                &[("lang", &target)],
                            ),
                            false,
                        )
                    } else {
                        (tr_fmt("Translated ({lang})", &[("lang", &target)]), false)
                    });
                }
            }
            Err(_) => {
                self.last_live_translated = Some(self.editor_text.clone());
            }
        }
    }

    /// After a command that failed part way, shows the text the session now holds.
    pub(crate) fn sync_editor_if_changed(&mut self, before: &str) {
        if self.session.doc().text() != before {
            self.sync_editor_from_session();
        }
    }

    pub fn sync_editor_from_session(&mut self) {
        self.editor_text = self.session.doc().text().to_owned();
        self.rewrite_proposals.clear();
        self.clarity_tone_view = None;
        self.refresh_check();
    }

    /// Loads configured ONNX specialist bundles (explicit paths, env vars, or XDG
    /// auto-discovery) and optional `--model-file` artifact on desktop startup.
    pub fn load_startup_models(
        &mut self,
        onnx_pt_dir: Option<&std::path::Path>,
        onnx_en_dir: Option<&std::path::Path>,
        model_file: Option<&std::path::Path>,
    ) {
        let loaded = self
            .session
            .load_configured_onnx_specialists(onnx_pt_dir, onnx_en_dir);
        let mut changed = !loaded.is_empty();
        if let Some(path) = model_file {
            match self.session.load_gector_artifact_file(path) {
                Ok(()) => {
                    changed = true;
                }
                Err(err) => {
                    let msg = tr_fmt(
                        "Failed loading model file `{path}`: {error}",
                        &[
                            ("path", &path.display().to_string()),
                            ("error", &err.to_string()),
                        ],
                    );
                    eprintln!("warning: {msg}");
                    self.status_notice = Some((msg, true));
                }
            }
        }
        if changed {
            self.refresh_check();
        }
    }

    /// Runs deterministic whole-sentence clarity/conciseness rewrites via `Session::run("review.rewrite")`.
    pub fn run_deterministic_rewrite(&mut self) {
        match self.dispatch("review.rewrite", json!({})) {
            Ok(result) => {
                let proposals = parse_rewrite_proposals(&result);
                let count = proposals.len();
                self.rewrite_proposals = proposals;
                let msg = if count == 0 {
                    tr("No deterministic rewrite suggestions found").to_owned()
                } else {
                    trn(
                        count,
                        "Found {n} deterministic rewrite suggestion",
                        "Found {n} deterministic rewrite suggestions",
                    )
                };
                self.status_notice = Some((msg, false));
            }
            Err(err) => {
                self.status_notice = Some((err.to_string(), true));
            }
        }
    }

    /// Applies one deterministic rewrite proposal by routing the updated text through `Session::run("doc.set_text")`.
    pub fn apply_rewrite_proposal(&mut self, index: usize) {
        let Some(proposal) = self.rewrite_proposals.get(index).cloned() else {
            return;
        };
        if self.replace_span_via_session(
            proposal.start,
            proposal.end,
            &proposal.original,
            &proposal.rewritten,
        ) {
            self.selected_issue_id = None;
            self.highlight_span = None;
            self.sync_editor_from_session();
            self.status_notice = Some((tr("Applied deterministic rewrite").to_owned(), false));
        }
    }

    /// Runs the decoupled off-hot-path Clarity & Tone analyzer via `Session::run("review.clarity_tone")`.
    pub fn run_clarity_tone_analysis(&mut self) {
        let params = json!({
            "include_clarity": true,
            "include_tone": true,
            "include_inclusive_formality": true,
            "include_regional_variants": self.clarity_include_regional,
        });
        match self.dispatch("review.clarity_tone", params) {
            Ok(result) => {
                let view = parse_clarity_tone_view(&result, self.clarity_include_regional);
                let count = view.issues.len();
                self.clarity_tone_view = Some(view);
                self.status_notice = Some((
                    trn(
                        count,
                        "Clarity & Tone: {n} suggestion",
                        "Clarity & Tone: {n} suggestions",
                    ),
                    false,
                ));
            }
            Err(err) => {
                self.status_notice = Some((err.to_string(), true));
            }
        }
    }

    /// Applies a Clarity & Tone replacement by routing through `Session::run("doc.set_text")`.
    pub fn apply_clarity_tone_replacement(&mut self, item_index: usize, replacement_index: usize) {
        let Some((start, end, excerpt, replacement)) = self
            .clarity_tone_view
            .as_ref()
            .and_then(|view| view.issues.get(item_index))
            .and_then(|item| {
                item.replacements
                    .get(replacement_index)
                    .map(|rep| (item.start, item.end, item.excerpt.clone(), rep.clone()))
            })
        else {
            return;
        };
        if self.replace_span_via_session(start, end, &excerpt, &replacement) {
            self.selected_issue_id = None;
            self.highlight_span = None;
            self.sync_editor_from_session();
            self.run_clarity_tone_analysis();
            self.status_notice = Some((tr("Applied Clarity & Tone suggestion").to_owned(), false));
        }
    }

    fn replace_span_via_session(
        &mut self,
        start: usize,
        end: usize,
        expected: &str,
        replacement: &str,
    ) -> bool {
        let text = self.session.doc().text();
        let Some(current_slice) = text.get(start..end) else {
            self.status_notice = Some((
                tr("Suggestion span is out of date; run analysis again").to_owned(),
                true,
            ));
            return false;
        };
        if current_slice != expected {
            self.status_notice = Some((
                tr("Document changed since suggestion was generated; run analysis again")
                    .to_owned(),
                true,
            ));
            return false;
        }
        let (Some(prefix), Some(suffix)) = (text.get(..start), text.get(end..)) else {
            return false;
        };
        let mut updated = String::with_capacity(prefix.len() + replacement.len() + suffix.len());
        updated.push_str(prefix);
        updated.push_str(replacement);
        updated.push_str(suffix);
        self.run_and_report("doc.set_text", json!({ "text": updated }))
    }

    pub fn apply_suggestion(&mut self, issue_id: u64, replacement_index: usize) {
        let params = json!({
            "issue_id": issue_id,
            "replacement_index": replacement_index,
        });
        if self.run_and_report("review.apply", params) {
            self.selected_issue_id = None;
            self.highlight_span = None;
            self.sync_editor_from_session();
            self.status_notice = Some((tr("Applied suggestion").to_owned(), false));
        }
    }

    pub fn apply_all_suggestions(&mut self) {
        match self.dispatch("review.apply_all", json!({})) {
            Ok(result) => {
                let count = result
                    .get("applied_count")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                self.selected_issue_id = None;
                self.highlight_span = None;
                self.sync_editor_from_session();
                self.status_notice = Some((
                    trn(
                        usize::try_from(count).unwrap_or(usize::MAX),
                        "Applied {n} fix",
                        "Applied {n} fixes",
                    ),
                    false,
                ));
            }
            Err(err) => {
                self.status_notice = Some((err.to_string(), true));
            }
        }
    }

    pub fn apply_all_and_copy(&mut self, ctx: &egui::Context) {
        self.apply_all_suggestions();
        let failed = self
            .status_notice
            .as_ref()
            .is_some_and(|(_, is_error)| *is_error);
        if !failed && !self.session.doc().is_empty() {
            let apply_notice = self
                .status_notice
                .as_ref()
                .map(|(msg, _)| msg.clone())
                .unwrap_or_else(|| tr("Applied fixes").to_owned());
            self.copy_text_to_clipboard(ctx);
            self.status_notice = Some((
                tr_fmt("{notice} and copied text", &[("notice", &apply_notice)]),
                false,
            ));
        }
    }

    pub fn copy_text_to_clipboard(&mut self, ctx: &egui::Context) {
        let text = self.session.doc().text().to_owned();
        if text.is_empty() {
            return;
        }
        let handle = ClipboardHandle::of(ctx);
        match handle.offer(&[ClipItem::Text(Arc::from(text.as_str()))]) {
            Ok(_) => {
                self.status_notice = Some((tr("Copied text to clipboard").to_owned(), false));
            }
            Err(_) => {
                ctx.copy_text(text);
                self.status_notice = Some((tr("Copied text to clipboard").to_owned(), false));
            }
        }
    }

    pub fn paste_clipboard_and_review(&mut self, ctx: &egui::Context) {
        let handle = ClipboardHandle::of(ctx);
        match handle.read_text() {
            Ok(Some(text)) if !text.is_empty() => {
                self.editor_text = text;
                if self.set_text_and_check() {
                    self.status_notice = Some((tr("Loaded text from clipboard").to_owned(), false));
                }
            }
            Ok(_) => {
                self.status_notice = Some((tr("Clipboard has no plain text").to_owned(), true));
            }
            Err(err) => {
                self.status_notice = Some((
                    tr_fmt(
                        "Clipboard unavailable: {error}",
                        &[("error", &format!("{err:?}"))],
                    ),
                    true,
                ));
            }
        }
    }

    pub fn capture_os_selection(&mut self, ctx: &egui::Context) {
        let before = self.session.doc().text().to_owned();
        if self.run_and_report("overlay.capture", json!({})) {
            self.selected_issue_id = None;
            self.highlight_span = None;
            self.sync_editor_from_session();
            self.last_live_translated = Some(self.editor_text.clone());
            if let Some(anchor) = self.session.last_overlay_anchor() {
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(
                    anchor.x,
                    anchor.y + anchor.height + 8.0,
                )));
            }
            let notice = match self.session.last_overlay_app() {
                Some(app_name) => tr_fmt("Captured selection from {app}", &[("app", app_name)]),
                None => tr("Captured external selection").to_owned(),
            };
            self.status_notice = Some((notice, false));
        } else {
            self.sync_editor_if_changed(&before);
        }
    }

    pub fn replace_os_selection(&mut self) {
        if self.run_and_report("overlay.apply", json!({ "apply_all": false })) {
            self.status_notice = Some((tr("Replaced selection in active app").to_owned(), false));
        }
    }

    pub fn dismiss_once(&mut self, issue_id: u64) {
        let params = json!({ "issue_id": issue_id });
        if self.run_and_report("review.dismiss", params) {
            if self.selected_issue_id == Some(issue_id) {
                self.selected_issue_id = None;
                self.highlight_span = None;
            }
            self.refresh_check();
            self.status_notice = Some((tr("Dismissed issue").to_owned(), false));
        }
    }

    pub fn dismiss_document(&mut self, issue_id: u64) {
        let Some((rule_id, excerpt)) = self.issue_signature(issue_id) else {
            return;
        };
        let mut dismissed = 0usize;
        let max_passes = self.issues().len().max(1);
        for _ in 0..max_passes {
            let next_id = self.find_matching_issue(&rule_id, &excerpt);
            let Some(target) = next_id else {
                break;
            };
            if !self.run_and_report("review.dismiss", json!({ "issue_id": target })) {
                break;
            }
            dismissed += 1;
            self.refresh_check();
        }
        if dismissed > 0 {
            self.selected_issue_id = None;
            self.highlight_span = None;
            self.status_notice = Some((
                trn(
                    dismissed,
                    "Dismissed {n} matching issue in document",
                    "Dismissed {n} matching issues in document",
                ),
                false,
            ));
        }
    }

    fn issue_signature(&self, issue_id: u64) -> Option<(String, String)> {
        let doc_text = self.session.doc().text();
        let issue = self.issues().iter().find(|i| i.id.get() == issue_id)?;
        let excerpt = issue.span.slice(doc_text).unwrap_or("").to_owned();
        Some((issue.rule_id.clone(), excerpt))
    }

    fn find_matching_issue(&self, rule_id: &str, excerpt: &str) -> Option<u64> {
        let doc_text = self.session.doc().text();
        self.issues()
            .iter()
            .find(|issue| {
                issue.rule_id == rule_id && issue.span.slice(doc_text).unwrap_or("") == excerpt
            })
            .map(|issue| issue.id.get())
    }

    pub fn add_word_to_dictionary(&mut self, word: &str) {
        let trimmed = word.trim();
        if trimmed.is_empty() {
            return;
        }
        if self.run_and_report("dict.add", json!({ "word": trimmed })) {
            self.selected_issue_id = None;
            self.highlight_span = None;
            self.refresh_check();
            self.status_notice = Some((
                tr_fmt("Added `{word}` to dictionary", &[("word", trimmed)]),
                false,
            ));
        }
    }

    pub fn undo(&mut self) {
        if self.run_and_report("history.undo", json!({})) {
            self.selected_issue_id = None;
            self.highlight_span = None;
            self.sync_editor_from_session();
        }
    }

    pub fn redo(&mut self) {
        if self.run_and_report("history.redo", json!({})) {
            self.selected_issue_id = None;
            self.highlight_span = None;
            self.sync_editor_from_session();
        }
    }

    pub fn set_language(&mut self, tag: &str) {
        if self.run_and_report("goals.set", json!({ "language": tag })) {
            self.refresh_check();
        }
    }

    pub fn set_live_translation(&mut self, enabled: bool, target_lang: &str) {
        if self.run_and_report(
            "translate.configure",
            json!({ "enabled": enabled, "target_lang": target_lang }),
        ) {
            self.last_live_translated = None;
            let notice = if enabled {
                tr_fmt("Live Translate: {lang}", &[("lang", target_lang)])
            } else {
                tr("Live Translate: Off").to_owned()
            };
            self.status_notice = Some((notice, false));
        }
    }

    pub fn set_goals(&mut self, goals: WritingGoals) {
        let params = json!({
            "audience": goals.audience.as_str(),
            "formality": goals.formality.as_str(),
            "context": goals.context.as_str(),
            "purpose": goals.purpose.as_str(),
            "inclusive_language": goals.inclusive_language,
        });
        if self.run_and_report("goals.set", params) {
            self.refresh_check();
        }
    }

    pub fn set_ai_consent(&mut self, locality: &str, granted: bool) {
        let params = json!({
            "locality": locality,
            "granted": granted,
        });
        if self.run_and_report("ai.consent", params) {
            let msg = if locality == "local" {
                tr("AI mode set to Local (Offline)").to_owned()
            } else if granted {
                tr("Cloud AI consent granted").to_owned()
            } else {
                tr("Cloud AI mode active (consent required before send)").to_owned()
            };
            self.status_notice = Some((msg, false));
        }
    }

    pub fn set_local_model_profile(&mut self, profile: grammarcraft_engine::LocalModelProfile) {
        if self.run_and_report("ai.selectModel", json!({ "profile": profile.as_str() })) {
            self.status_notice = Some((
                tr_fmt(
                    "Local model profile: {profile}",
                    &[("profile", profile.display_label())],
                ),
                false,
            ));
        }
    }

    pub fn run_ai_action(&mut self, mode: AiMode) {
        let (id, params) = match mode {
            AiMode::Rewrite => (
                "ai.rewrite",
                json!({ "instruction": self.ai_instruction.trim() }),
            ),
            AiMode::AdjustTone => ("ai.adjustTone", json!({ "tone": self.ai_tone.trim() })),
            AiMode::Summarize => ("ai.summarize", json!({ "max_sentences": 2 })),
            AiMode::Expand => (
                "ai.expand",
                json!({ "instruction": self.ai_instruction.trim() }),
            ),
            AiMode::Draft => ("ai.draft", json!({ "prompt": self.ai_instruction.trim() })),
        };
        if self.run_and_report(id, params) {
            self.status_notice = Some((
                tr_fmt(
                    "Staged {mode} diff preview",
                    &[("mode", ai_mode_label(mode))],
                ),
                false,
            ));
        }
    }

    pub fn apply_ai_proposal(&mut self) {
        if self.run_and_report("ai.applyResult", json!({})) {
            self.selected_issue_id = None;
            self.highlight_span = None;
            self.sync_editor_from_session();
            self.status_notice = Some((tr("Applied AI proposal").to_owned(), false));
        }
    }

    pub fn discard_ai_proposal(&mut self) {
        if self.run_and_report("ai.discardResult", json!({})) {
            self.status_notice = Some((tr("Discarded AI proposal").to_owned(), false));
        }
    }

    pub fn validate_citations(&mut self) {
        let bib = self.bibtex_input.clone();
        if self.run_and_report("citations.validate", json!({ "bibtex": bib })) {
            let count = self.session.last_citation_issues().len();
            self.status_notice = Some((
                trn(
                    count,
                    "Validated BibTeX ({n} warning)",
                    "Validated BibTeX ({n} warnings)",
                ),
                false,
            ));
        }
    }

    pub fn format_citations(&mut self) {
        let bib = self.bibtex_input.clone();
        let style = self.citation_style.as_str();
        if self.run_and_report("citations.format", json!({ "bibtex": bib, "style": style })) {
            self.status_notice = Some((
                tr_fmt(
                    "Formatted bibliography in {style}",
                    &[("style", self.citation_style.display_name())],
                ),
                false,
            ));
        }
    }

    pub fn check_similarity(&mut self) {
        let dir = self.similarity_dir.trim().to_owned();
        if self.run_and_report("similarity.check", json!({ "directory": dir }))
            && let Some(report) = self.session.last_similarity()
        {
            self.status_notice = Some((
                tr_fmt(
                    "Similarity: {percent}% across {sources}",
                    &[
                        ("percent", &report.overall_percent.to_string()),
                        (
                            "sources",
                            &trn(report.sources_scanned, "{n} source", "{n} sources"),
                        ),
                    ],
                ),
                false,
            ));
        }
    }

    pub fn add_draft_style_rule(&mut self) {
        let draft = &self.style_draft;
        let params = match draft.kind {
            StyleRuleDraftKind::PreferredTerm => json!({
                "id": draft.id.trim(),
                "kind": "preferred_term",
                "discouraged": draft.term.trim(),
                "preferred": draft.preferred.trim(),
                "rationale": non_empty_or(&draft.rationale, "Editorial preference"),
            }),
            StyleRuleDraftKind::BrandCasing => json!({
                "id": draft.id.trim(),
                "kind": "brand_casing",
                "exact": draft.term.trim(),
                "rationale": non_empty_or(&draft.rationale, "Brand casing consistency"),
            }),
        };
        if self.run_and_report("style.add_rule", params) {
            self.style_draft.id.clear();
            self.style_draft.term.clear();
            self.style_draft.preferred.clear();
            self.style_draft.rationale.clear();
            self.refresh_check();
            self.status_notice = Some((tr("Added style rule").to_owned(), false));
        }
    }

    pub fn remove_style_rule(&mut self, id: &str) {
        if self.run_and_report("style.remove_rule", json!({ "id": id })) {
            self.refresh_check();
        }
    }

    pub fn add_draft_snippet(&mut self) {
        let params = json!({
            "prefix": self.snippet_draft.prefix.trim(),
            "title": self.snippet_draft.title.trim(),
            "body": self.snippet_draft.body,
        });
        if self.run_and_report("snippet.add", params) {
            self.snippet_draft.prefix.clear();
            self.snippet_draft.title.clear();
            self.snippet_draft.body.clear();
            self.status_notice = Some((tr("Added snippet").to_owned(), false));
        }
    }

    pub fn expand_and_insert_snippet(&mut self, prefix: &str) {
        let vars = parse_snippet_vars(&self.snippet_draft.expand_vars);
        let values_json = Value::Object(
            vars.into_iter()
                .map(|(k, v)| (k, Value::String(v)))
                .collect(),
        );
        match self.dispatch(
            "snippet.expand",
            json!({ "prefix": prefix, "values": values_json }),
        ) {
            Ok(result) => {
                if let Some(expanded) = result.get("text").and_then(Value::as_str) {
                    if !self.editor_text.is_empty() && !self.editor_text.ends_with([' ', '\n']) {
                        self.editor_text.push(' ');
                    }
                    self.editor_text.push_str(expanded);
                    if self.set_text_and_check() {
                        self.status_notice =
                            Some((tr_fmt("Inserted `{prefix}`", &[("prefix", prefix)]), false));
                    }
                }
            }
            Err(err) => {
                self.status_notice = Some((err.to_string(), true));
            }
        }
    }

    pub fn remove_snippet(&mut self, prefix: &str) {
        let _ = self.run_and_report("snippet.remove", json!({ "prefix": prefix }));
    }

    pub fn open_path(&mut self, path: &str) {
        if self.run_and_report("doc.open", json!({ "path": path })) {
            self.current_path = Some(path.to_owned());
            self.path_bar_mode = None;
            self.selected_issue_id = None;
            self.highlight_span = None;
            self.sync_editor_from_session();
            self.status_notice = Some((tr_fmt("Opened {path}", &[("path", path)]), false));
        }
    }

    pub fn save_path(&mut self, path: &str) {
        if self.run_and_report("doc.save", json!({ "path": path })) {
            self.current_path = Some(path.to_owned());
            self.path_bar_mode = None;
            self.status_notice = Some((tr_fmt("Saved {path}", &[("path", path)]), false));
        }
    }

    pub fn request_native_file_dialog(&mut self, action: FileAction) {
        let Some(dialogs) = self.dialogs.as_mut() else {
            self.path_bar_mode = Some(action);
            return;
        };
        let dialog = match action {
            FileAction::Open => FileDialog::open()
                .title(tr("Open Document"))
                .filter(tr("Documents"), &["txt", "md", "docx", "json"]),
            FileAction::Save => FileDialog::save()
                .title(tr("Save Document"))
                .filter(tr("Documents"), &["txt", "md", "docx", "json"])
                .file_name("document.docx"),
        };
        dialogs.ask(dialog, action);
    }

    pub fn pump_dialogs(&mut self, frame: Option<&eframe::Frame>) {
        let Some(dialogs) = self.dialogs.as_mut() else {
            return;
        };
        dialogs.show_pending(frame);
        let answers = dialogs.take_answers();
        for (action, answer) in answers {
            self.handle_dialog_answer(action, answer);
        }
    }

    fn handle_dialog_answer(&mut self, action: FileAction, answer: Answer) {
        match (action, answer) {
            (FileAction::Open, Answer::Paths(paths)) => {
                if let Some(path) = paths.first() {
                    let s = path.to_string_lossy().into_owned();
                    self.open_path(&s);
                }
            }
            (FileAction::Save, Answer::Saved { path, .. }) => {
                let s = path.to_string_lossy().into_owned();
                self.save_path(&s);
            }
            (FileAction::Save, Answer::Paths(paths)) => {
                if let Some(path) = paths.first() {
                    let s = path.to_string_lossy().into_owned();
                    self.save_path(&s);
                }
            }
            (_, Answer::Unavailable(reason)) => {
                self.path_bar_mode = Some(action);
                self.status_notice = Some((reason, true));
            }
            (_, Answer::Cancelled)
            | (_, Answer::Message(_))
            | (FileAction::Open, Answer::Saved { .. }) => {}
        }
    }

    pub fn toggle_theme(&mut self) {
        self.theme_mode = self.theme_mode.toggle();
        self.colors = AppColors::resolve(self.theme_mode);
    }

    pub fn select_issue(&mut self, issue_id: u64, span: (usize, usize)) {
        self.selected_issue_id = Some(issue_id);
        self.highlight_span = Some(span);
        self.active_tab = SidebarTab::Alerts;
    }

    pub fn select_tone_span(&mut self, span: (usize, usize)) {
        self.selected_issue_id = None;
        self.highlight_span = Some(span);
    }

    fn reconcile_selection(&mut self) {
        if let Some(selected) = self.selected_issue_id
            && !self.issues().iter().any(|i| i.id.get() == selected)
        {
            self.selected_issue_id = None;
            self.highlight_span = None;
        }
    }

    pub fn handle_frame_output(&mut self, output: &FrameOutput) {
        for fired in &output.fired {
            if fired.command.id == NavCommand::NextPane.id() {
                let next = self.focused_pane.next();
                self.focused_pane = next;
                self.focus_request = Some(next);
            } else if fired.command.id == NavCommand::PreviousPane.id() {
                let prev = self.focused_pane.prev();
                self.focused_pane = prev;
                self.focus_request = Some(prev);
            }
        }
    }

    pub fn ui_frame_input(&self) -> FrameInput {
        frame_input(self.theme_mode, Arc::clone(&self.host))
    }

    pub fn show_root(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.handle_escape_key(&ctx);

        if self.quick_review || self.overlay_mode {
            egui::CentralPanel::default().show(ui, |ui| {
                crate::quick_review::show(self, ui);
            });
            return;
        }

        egui::Panel::top("grammarcraft_toolbar").show(ui, |ui| {
            toolbar::show(self, ui);
        });

        let sidebar_width = (ui.available_width() * 0.38).clamp(300.0, 440.0);
        egui::Panel::right("grammarcraft_sidebar")
            .resizable(true)
            .default_size(sidebar_width)
            .show(ui, |ui| {
                sidebar::show(self, ui);
            });

        egui::CentralPanel::default().show(ui, |ui| {
            editor::show(self, ui);
        });

        craft::ui::runtime::keys::with_window_intents(&ctx, false, |intents| {
            if intents.take(craft::ui::runtime::keys::Intent::Cancel) {
                self.path_bar_mode = None;
                self.selected_issue_id = None;
                self.highlight_span = None;
                return true;
            }
            false
        });
    }

    fn handle_escape_key(&mut self, ctx: &egui::Context) {
        let pressed = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        if !pressed {
            return;
        }
        if let Some(focused) = ctx.memory(|m| m.focused()) {
            ctx.memory_mut(|m| m.surrender_focus(focused));
        }
        if self.path_bar_mode.is_some() {
            self.path_bar_mode = None;
        } else if self.quick_review || self.overlay_mode {
            ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
            self.selected_issue_id = None;
            self.highlight_span = None;
            self.quick_review = false;
            self.overlay_mode = false;
            self.status_notice = Some((tr("Closed Quick Review").to_owned(), false));
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                egui::WindowLevel::Normal,
            ));
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    pub const fn audiences() -> [Audience; 3] {
        [
            Audience::General,
            Audience::Specialized,
            Audience::TechnicalExecutive,
        ]
    }

    pub const fn formalities() -> [Formality; 3] {
        [Formality::Informal, Formality::Neutral, Formality::Formal]
    }

    pub const fn contexts() -> [Context; 6] {
        [
            Context::General,
            Context::Academic,
            Context::Corporate,
            Context::Technical,
            Context::Creative,
            Context::Casual,
        ]
    }

    pub const fn purposes() -> [Purpose; 4] {
        [
            Purpose::Inform,
            Purpose::Explain,
            Purpose::Persuade,
            Purpose::Narrate,
        ]
    }
}

impl ShellApp for GrammarCraftApp {
    fn frame_input(&mut self) -> FrameInput {
        self.ui_frame_input()
    }

    fn ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.install_dialogs(&ctx);
        self.show_root(ui);
        self.pump_dialogs(None);
    }

    fn logic(&mut self, ctx: &egui::Context) {
        self.control_logic(ctx);
    }

    fn close_requested(&mut self) -> CloseDecision {
        CloseDecision::Close
    }

    fn output(&mut self, output: FrameOutput) {
        self.handle_frame_output(&output);
    }
}

impl eframe::App for GrammarCraftApp {
    fn raw_input_hook(&mut self, ctx: &egui::Context, _raw: &mut egui::RawInput) {
        embed::before_input(ctx, |output| {
            self.handle_frame_output(&output);
            self.ui_frame_input()
        });
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.control_logic(ctx);
        embed::logic(ctx, || CloseDecision::Close);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        embed::before_ui(&ctx, frame);
        self.install_dialogs(&ctx);
        self.show_root(ui);
        self.pump_dialogs(Some(frame));
    }
}

/// The translated name of an AI action.
pub(crate) fn ai_mode_label(mode: AiMode) -> &'static str {
    match mode {
        AiMode::Rewrite => tr("Rewrite"),
        AiMode::AdjustTone => tr("Adjust Tone"),
        AiMode::Summarize => tr("Summarize"),
        AiMode::Expand => tr("Expand"),
        AiMode::Draft => tr("Draft"),
    }
}

pub fn craft_button(
    ui: &mut egui::Ui,
    label: impl Into<Label>,
    enabled: bool,
) -> craft::ui::buttons::ButtonOutput {
    craft::ui::buttons::Button::new(label)
        .enabled(enabled)
        .show(ui)
}

pub fn primary_button(
    ui: &mut egui::Ui,
    label: impl Into<Label>,
    enabled: bool,
) -> craft::ui::buttons::ButtonOutput {
    use craft::theme::Variant;
    craft::ui::buttons::Button::new(label)
        .variant(Variant::PRIMARY)
        .enabled(enabled)
        .show(ui)
}

fn non_empty_or<'a>(raw: &'a str, fallback: &'a str) -> &'a str {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        fallback
    } else {
        trimmed
    }
}
