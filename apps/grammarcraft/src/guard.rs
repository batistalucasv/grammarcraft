//! Unsaved work: every way of leaving or replacing the document, and saving it.
//!
//! When the person at the app closes, starts, opens, pastes or captures, it
//! goes through [`GrammarCraftApp::request`], which acts at once when the
//! document is clean and asks otherwise. The window's close button, in both the
//! production driver and the test harness, reaches the same question through
//! [`GrammarCraftApp::close_decision`]. The control socket does not ask: it
//! refuses instead (see [`crate::control`]).

use std::path::Path;

use craft::ui::contract::{Bind, Politeness, announce};
use craft::ui::dialog::Prompt;
use craft::ui::sections::{DialogRole, FooterButton};
use craft::ui::shell::embed::CloseDecision;
use serde_json::{Value, json};

use crate::i18n::{tr, tr_fmt};
use crate::state::{FileAction, GrammarCraftApp};

/// Something that would end or replace the current document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PendingAction {
    Close,
    New,
    Open(String),
    /// Text from outside the app becomes a new document.
    Text {
        text: String,
        from_clipboard: bool,
    },
    Capture,
}

/// An answer to the unsaved-changes question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Save,
    Discard,
    Cancel,
}

impl GrammarCraftApp {
    /// The question waiting for an answer, if any.
    pub fn pending_action(&self) -> Option<&PendingAction> {
        self.pending.as_ref()
    }

    /// Does `action`, asking first if it would discard unsaved work.
    pub fn request(&mut self, action: PendingAction, ctx: &egui::Context) {
        if self.session.is_dirty() {
            self.ask(action);
            ctx.request_repaint();
        } else {
            self.perform(action, ctx);
        }
    }

    /// What a request to close the window does.
    pub fn close_decision(&mut self) -> CloseDecision {
        if self.close_approved || !self.session.is_dirty() {
            CloseDecision::Close
        } else {
            self.ask(PendingAction::Close);
            CloseDecision::Hold
        }
    }

    fn ask(&mut self, action: PendingAction) {
        self.cancel_file_entry();
        self.close_approved = false;
        self.pending = Some(action);
    }

    /// Answers the unsaved-changes question. `Save` goes on only if the save
    /// succeeds; a document with no file asks for one first.
    pub fn resolve(&mut self, choice: Choice, ctx: &egui::Context) {
        let Some(action) = self.pending.take() else {
            return;
        };
        match choice {
            Choice::Cancel => {}
            Choice::Discard => self.perform(action, ctx),
            Choice::Save => {
                self.after_save = Some(action);
                self.save(ctx);
            }
        }
    }

    /// Saves to the bound file, or asks for one.
    pub fn save(&mut self, ctx: &egui::Context) {
        if self.session.bound_path().is_some() {
            self.write(None, ctx);
        } else {
            self.save_as();
        }
    }

    /// Shows the path bar for saving.
    pub fn save_as(&mut self) {
        self.overwrite = None;
        self.path_input = self.session.bound_path().unwrap_or_default().to_owned();
        self.path_bar_mode = Some(FileAction::Save);
    }

    /// Saves to a path typed by hand, asking before it replaces a file that is
    /// not this document's. A native save panel asks that itself.
    pub fn save_typed(&mut self, path: &str, ctx: &egui::Context) {
        let own = self.session.bound_path() == Some(path);
        if !own && Path::new(path).exists() {
            self.overwrite = Some(path.to_owned());
        } else {
            self.write(Some(path), ctx);
        }
    }

    /// Answers the question about replacing an existing file.
    pub fn resolve_overwrite(&mut self, replace: bool, ctx: &egui::Context) {
        if let Some(path) = self.overwrite.take()
            && replace
        {
            self.write(Some(&path), ctx);
        }
    }

    /// Writes the document, then does whatever was waiting for the save.
    pub(crate) fn write(&mut self, path: Option<&str>, ctx: &egui::Context) {
        // Never write anything but what the editor shows.
        if self.editor_text != self.session.doc().text() && !self.set_text_and_check() {
            self.after_save = None;
            return;
        }
        let params = match path {
            Some(path) => json!({ "path": path }),
            None => json!({}),
        };
        if !self.run_and_report("doc.save", params) {
            self.after_save = None;
            return;
        }
        let waiting = self.after_save.take();
        self.cancel_file_entry();
        let saved = self.session.bound_path().unwrap_or_default();
        self.status_notice = Some((tr_fmt("Saved {path}", &[("path", saved)]), false));
        if let Some(action) = waiting {
            self.perform(action, ctx);
        }
    }

    /// Closes the path bar, forgetting the typed path and anything that was
    /// waiting for it.
    pub fn cancel_file_entry(&mut self) {
        self.path_bar_mode = None;
        self.path_input.clear();
        self.overwrite = None;
        self.after_save = None;
    }

    /// Drops every open question, for when the document changed underneath it.
    pub(crate) fn dismiss_prompts(&mut self) {
        self.cancel_file_entry();
        self.pending = None;
    }

    fn perform(&mut self, action: PendingAction, ctx: &egui::Context) {
        match action {
            PendingAction::Close => self.close_window(ctx),
            PendingAction::New => {
                if self.run_and_report("doc.new", json!({})) {
                    self.show_new_document();
                }
            }
            PendingAction::Open(path) => {
                if self.run_and_report("doc.open", json!({ "path": path })) {
                    self.show_new_document();
                    self.status_notice = Some((tr_fmt("Opened {path}", &[("path", &path)]), false));
                }
            }
            PendingAction::Text {
                text,
                from_clipboard,
            } => {
                if self.run_and_report("doc.new", json!({ "text": text })) {
                    self.show_new_document();
                    if from_clipboard {
                        self.status_notice =
                            Some((tr("Loaded text from clipboard").to_owned(), false));
                    }
                    self.maybe_run_live_translation();
                }
            }
            PendingAction::Capture => self.capture(ctx),
        }
    }

    fn show_new_document(&mut self) {
        self.cancel_file_entry();
        self.selected_issue_id = None;
        self.highlight_span = None;
        self.last_live_translated = None;
        self.sync_editor_from_session();
    }

    fn capture(&mut self, ctx: &egui::Context) {
        let before = self.session.doc().text().to_owned();
        if !self.run_and_report("overlay.capture", Value::Object(Default::default())) {
            self.sync_editor_if_changed(&before);
            return;
        }
        self.show_new_document();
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
    }

    fn close_window(&mut self, ctx: &egui::Context) {
        self.close_approved = true;
        if self.quick_review || self.overlay_mode {
            self.selected_issue_id = None;
            self.highlight_span = None;
            self.quick_review = false;
            self.overlay_mode = false;
            self.status_notice = Some((tr("Closed Quick Review").to_owned(), false));
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                egui::WindowLevel::Normal,
            ));
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    /// The file's name, or "Untitled", saying in words when it has unsaved
    /// changes.
    pub fn document_title(&self) -> String {
        let name = self.document_name();
        if self.session.is_dirty() {
            tr_fmt("{name} (unsaved changes)", &[("name", &name)])
        } else {
            name
        }
    }

    fn document_name(&self) -> String {
        self.session
            .bound_path()
            .and_then(|path| Path::new(path).file_name())
            .map_or_else(
                || tr("Untitled").to_owned(),
                |name| name.to_string_lossy().into_owned(),
            )
    }

    pub(crate) fn update_window_title(&mut self, ctx: &egui::Context) {
        let title = format!("{} — GrammarCraft", self.document_title());
        if title != self.window_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.window_title = title;
        }
    }

    /// Shows the open question, with Cancel focused and on Escape.
    pub(crate) fn show_prompts(&mut self, ui: &mut egui::Ui) {
        if self.pending.is_none() && self.overwrite.is_none() {
            self.announced_prompt = false;
            return;
        }
        let ctx = ui.ctx().clone();
        if let Some(path) = &self.overwrite {
            let message = tr_fmt(
                "{path} already exists. Replace it with this document?",
                &[("path", path)],
            );
            let picked = self.prompt(ui, tr("Replace file?"), message, &[tr("Replace")]);
            if let Some(picked) = picked {
                self.resolve_overwrite(picked == 0, &ctx);
                ctx.request_repaint();
            }
            return;
        }
        let message = tr_fmt(
            "{name} has unsaved changes. Save them before continuing?",
            &[("name", &self.document_name())],
        );
        let picked = self.prompt(
            ui,
            tr("Unsaved changes"),
            message,
            &[tr("Discard"), tr("Save changes")],
        );
        if let Some(picked) = picked {
            let choice = match picked {
                0 => Choice::Discard,
                1 => Choice::Save,
                _ => Choice::Cancel,
            };
            self.resolve(choice, &ctx);
            ctx.request_repaint();
        }
    }

    /// A modal question whose last answer, Cancel, is the default: focused,
    /// and what Enter and Escape give. Returns the index of the answer picked.
    fn prompt(
        &mut self,
        ui: &mut egui::Ui,
        title: &'static str,
        message: String,
        answers: &[&'static str],
    ) -> Option<usize> {
        if !self.announced_prompt {
            announce(ui.ctx(), message.clone(), Politeness::Assertive);
            self.announced_prompt = true;
        }
        let buttons = answers
            .iter()
            .map(|label| FooterButton::new(*label, DialogRole::Alternate))
            .chain([FooterButton::new(tr("Cancel"), DialogRole::Accept)]);
        let mut open = true;
        Prompt::new(title, message)
            .answers(buttons)
            .escape(DialogRole::Accept)
            .opened(Bind::bound(&mut open))
            .show(ui)
            .picked
    }
}
