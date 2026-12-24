//! Every way out of a document, through the app's own methods.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use craft::dialogs::Answer;
use craft::ui::shell::app::ShellApp as _;
use craft::ui::shell::embed::CloseDecision;
use grammarcraft_engine::{MockOsTextBridge, OsSelection};

use crate::control::handle_execute;
use crate::guard::{Choice, PendingAction};
use crate::state::{FileAction, GrammarCraftApp};

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("gc-guard-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create temp dir");
        Self(path)
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).to_string_lossy().into_owned()
    }

    fn file(&self, name: &str, text: &str) -> String {
        let path = self.path(name);
        std::fs::write(&path, text).expect("write file");
        path
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn read(path: &str) -> String {
    std::fs::read_to_string(path).expect("read file")
}

const EDITED: &str = "Edited words.";

fn app() -> GrammarCraftApp {
    let mut app = GrammarCraftApp::new();
    app.session
        .set_os_bridge(Arc::new(MockOsTextBridge::new(Some(OsSelection {
            text: "Selected text.".to_owned(),
            anchor: None,
            app_name: None,
        }))));
    app
}

/// An app editing `path`, with an unsaved change.
fn edited(path: &str, ctx: &egui::Context) -> GrammarCraftApp {
    let mut app = app();
    app.request(PendingAction::Open(path.to_owned()), ctx);
    app.editor_text = EDITED.to_owned();
    assert!(app.set_text_and_check());
    app
}

fn actions(other: &str) -> [PendingAction; 5] {
    [
        PendingAction::Close,
        PendingAction::New,
        PendingAction::Open(other.to_owned()),
        PendingAction::Text {
            text: "Pasted text.".to_owned(),
            from_clipboard: true,
        },
        PendingAction::Capture,
    ]
}

fn performed(app: &GrammarCraftApp, action: &PendingAction) -> bool {
    let text = app.session.doc().text();
    match action {
        PendingAction::Close => app.close_approved,
        PendingAction::New => text.is_empty(),
        PendingAction::Open(path) => app.session.bound_path() == Some(path),
        PendingAction::Text { text: new, .. } => text == new,
        PendingAction::Capture => text == "Selected text.",
    }
}

#[test]
fn a_clean_document_leaves_without_a_question() {
    let dir = Dir::new("clean");
    let other = dir.file("other.txt", "Other.");
    let ctx = egui::Context::default();
    for action in actions(&other) {
        let mut app = app();
        app.request(action.clone(), &ctx);
        assert_eq!(app.pending_action(), None, "{action:?}");
        assert!(performed(&app, &action), "{action:?}");
    }
}

#[test]
fn every_way_out_of_an_unsaved_document_waits_for_the_answer() {
    let dir = Dir::new("ways");
    let other = dir.file("other.txt", "Other.");
    let ctx = egui::Context::default();
    for action in actions(&other) {
        for choice in [Choice::Cancel, Choice::Discard, Choice::Save] {
            let path = dir.file("own.txt", "Original.");
            let mut app = edited(&path, &ctx);
            app.request(action.clone(), &ctx);
            assert_eq!(app.pending_action(), Some(&action));
            assert_eq!(app.session.doc().text(), EDITED);

            app.resolve(choice, &ctx);
            assert_eq!(app.pending_action(), None);
            let saved = if choice == Choice::Save {
                EDITED
            } else {
                "Original."
            };
            assert_eq!(read(&path), saved, "{action:?} {choice:?}");
            assert_eq!(
                performed(&app, &action),
                choice != Choice::Cancel,
                "{action:?} {choice:?}"
            );
            if choice == Choice::Cancel {
                assert_eq!(app.session.doc().text(), EDITED);
                assert!(app.session.is_dirty());
            }
        }

        // The file's folder is gone, so saving fails and nothing else happens.
        std::fs::create_dir_all(dir.path("gone")).expect("folder");
        let path = dir.file("gone/own.txt", "Original.");
        let mut app = edited(&path, &ctx);
        std::fs::remove_dir_all(dir.path("gone")).expect("remove folder");
        app.request(action.clone(), &ctx);
        app.resolve(Choice::Save, &ctx);
        assert!(!performed(&app, &action), "{action:?}");
        assert_eq!(app.session.doc().text(), EDITED);
        assert!(app.session.is_dirty());
        assert!(app.status_notice.as_ref().is_some_and(|(_, error)| *error));
    }
}

#[test]
fn an_untitled_document_is_saved_under_a_chosen_name_before_leaving() {
    let dir = Dir::new("untitled");
    let ctx = egui::Context::default();
    let mut app = app();
    app.editor_text = EDITED.to_owned();
    app.set_text_and_check();

    app.request(PendingAction::New, &ctx);
    app.resolve(Choice::Save, &ctx);
    assert_eq!(app.path_bar_mode, Some(FileAction::Save));
    app.cancel_file_entry();
    let target = dir.path("new.txt");
    app.save_typed(&target, &ctx);
    assert_eq!(app.session.doc().text(), EDITED, "New was cancelled");

    app.editor_text = "More words.".to_owned();
    app.set_text_and_check();
    let mut second = GrammarCraftApp::with_initial_text(EDITED);
    second.request(PendingAction::New, &ctx);
    second.resolve(Choice::Save, &ctx);
    let target = dir.path("second.txt");
    second.save_typed(&target, &ctx);
    assert_eq!(read(&target), EDITED);
    assert!(second.session.doc().is_empty());
}

#[test]
fn replacing_an_existing_file_takes_a_yes() {
    let dir = Dir::new("replace");
    let other = dir.file("other.txt", "Other.");
    let ctx = egui::Context::default();
    let mut app = GrammarCraftApp::with_initial_text(EDITED);

    app.save_typed(&other, &ctx);
    app.resolve_overwrite(false, &ctx);
    assert_eq!(read(&other), "Other.");
    assert!(app.session.is_dirty());

    app.save_typed(&other, &ctx);
    app.resolve_overwrite(true, &ctx);
    assert_eq!(read(&other), EDITED);
    assert!(!app.session.is_dirty());
}

#[test]
fn the_window_close_of_both_drivers_asks_and_the_title_says_unsaved() {
    let mut app = GrammarCraftApp::new();
    assert_eq!(app.close_requested(), CloseDecision::Close);
    assert!(!app.document_title().contains("unsaved"));
    app.editor_text = EDITED.to_owned();
    app.set_text_and_check();
    assert!(app.document_title().contains("unsaved"));
    assert_eq!(app.close_requested(), CloseDecision::Hold);
    assert_eq!(app.pending_action(), Some(&PendingAction::Close));
}

#[test]
fn the_control_channel_replaces_unsaved_work_only_when_told_to() {
    let mut app = GrammarCraftApp::with_initial_text(EDITED);
    let new = |discard: bool| {
        serde_json::json!({
            "command": "doc.new",
            "params": { "text": "Agent text.", "discard": discard },
        })
    };
    let ctx = egui::Context::default();
    app.request(PendingAction::New, &ctx);

    let _ = handle_execute(&mut app, &new(false));
    assert_eq!(app.session.doc().text(), EDITED);
    assert_eq!(app.pending_action(), Some(&PendingAction::New));

    let _ = handle_execute(&mut app, &new(true));
    assert_eq!(app.editor_text, "Agent text.");
    assert_eq!(
        app.pending_action(),
        None,
        "the question was about another document"
    );
}

#[test]
fn a_late_save_panel_answer_writes_only_the_document_it_was_asked_for() {
    let dir = Dir::new("late");
    let ctx = egui::Context::default();
    let target = dir.path("chosen.txt");
    for replaced in [true, false] {
        let mut app = GrammarCraftApp::with_initial_text(EDITED);
        app.request(PendingAction::New, &ctx);
        app.resolve(Choice::Save, &ctx);
        let asked_for = app.session.document_id();
        if replaced {
            let new = serde_json::json!({
                "command": "doc.new",
                "params": { "text": "Agent text.", "discard": true },
            });
            let _ = handle_execute(&mut app, &new);
        }
        let answer = Answer::Paths(vec![PathBuf::from(&target)]);
        app.handle_dialog_answer(FileAction::Save, asked_for, answer, &ctx);

        assert_eq!(app.after_save, None);
        assert_eq!(Path::new(&target).exists(), !replaced);
        assert_eq!(
            app.status_notice.as_ref().is_some_and(|(_, error)| *error),
            replaced
        );
        if !replaced {
            assert_eq!(read(&target), EDITED);
        }
    }
}
