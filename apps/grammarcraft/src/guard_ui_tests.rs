//! Unsaved work as a person meets it: the window, its controls and keys.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::PathBuf;

use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};

use crate::state::GrammarCraftApp;
use crate::theme_bridge::{headless_install_spec, ui_fonts};

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("gc-guard-ui-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create temp dir");
        Self(path)
    }

    fn file(&self, name: &str, text: &str) -> String {
        let path = self.0.join(name).to_string_lossy().into_owned();
        std::fs::write(&path, text).expect("write file");
        path
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

type App = Harness<'static, GrammarCraftApp>;

fn harness(app: GrammarCraftApp) -> App {
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1200.0, 760.0))
        .with_context_setup(|ctx| {
            craft::ui::shell::embed::install(ctx, headless_install_spec(), &ui_fonts())
                .expect("craft runtime installs on test context");
        })
        .build_eframe(move |_| app);
    harness.run_steps(4);
    harness
}

fn click(h: &mut App, label: &str) {
    h.get_by_label(label).click();
    h.run_steps(4);
}

fn type_text(h: &mut App, text: &str) {
    h.get_by_role_and_label(Role::MultilineTextInput, "Document Editor")
        .click();
    h.step();
    h.event(egui::Event::Text(text.to_owned()));
    h.run_steps(4);
}

fn escape(h: &mut App) {
    h.key_press(egui::Key::Escape);
    h.run_steps(4);
}

fn open_through_path_bar(h: &mut App, path: &str) {
    click(h, "Open");
    h.state_mut().path_input = path.to_owned();
    h.run_steps(2);
    click(h, "Confirm Open");
}

/// Asks the window to close, and says whether the app kept it open.
fn close_is_held(h: &mut App) -> bool {
    h.input_mut()
        .viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .events
        .push(egui::ViewportEvent::Close);
    h.step();
    let held = h.output().viewport_output.values().any(|viewport| {
        viewport
            .commands
            .contains(&egui::ViewportCommand::CancelClose)
    });
    if let Some(viewport) = h.input_mut().viewports.get_mut(&egui::ViewportId::ROOT) {
        viewport.events.clear();
    }
    h.run_steps(4);
    held
}

#[test]
fn closing_an_unsaved_document_asks_with_cancel_focused_and_escape_cancels() {
    let mut h = harness(GrammarCraftApp::new());
    assert!(!close_is_held(&mut h), "an empty document closes");

    type_text(&mut h, "Unsaved words.");
    assert!(close_is_held(&mut h));
    assert!(h.query_by_label_contains("has unsaved changes").is_some());
    let cancel = h.get_by_role_and_label(Role::Button, "Cancel");
    assert!(cancel.accesskit_node().is_focused(), "Cancel has the focus");

    escape(&mut h);
    assert!(h.query_by_label_contains("has unsaved changes").is_none());
    assert_eq!(h.state().session.doc().text(), "Unsaved words.");

    // Keyboard only: Enter on the focused button cancels as well.
    assert!(close_is_held(&mut h));
    h.key_press(egui::Key::Enter);
    h.run_steps(4);
    assert!(h.query_by_label_contains("has unsaved changes").is_none());

    assert!(close_is_held(&mut h));
    click(&mut h, "Discard");
    assert!(!close_is_held(&mut h), "discarding was already confirmed");
}

#[test]
fn escape_in_quick_review_closes_the_dropdown_then_asks_about_unsaved_work() {
    let mut h = harness(GrammarCraftApp::new().with_quick_review(true));
    type_text(&mut h, "Unsaved words.");

    click(&mut h, "Live Translate");
    assert!(h.query_by_label("PT-BR").is_some());
    escape(&mut h);
    assert!(h.query_by_label("PT-BR").is_none(), "the dropdown closed");
    assert!(h.query_by_label_contains("has unsaved changes").is_none());

    escape(&mut h);
    assert!(h.query_by_label_contains("has unsaved changes").is_some());
    assert!(h.query_by_label("Copy Text").is_some());
    escape(&mut h);
    assert!(h.query_by_label_contains("has unsaved changes").is_none());
    assert_eq!(h.state().session.doc().text(), "Unsaved words.");
    assert!(
        h.query_by_label("Apply All").is_some(),
        "still in quick review"
    );
}

#[test]
fn open_then_undo_then_save_leaves_the_opened_file_alone() {
    let dir = Dir::new("undo");
    let report = dir.file("report.txt", "The report.");
    let mut h = harness(GrammarCraftApp::new());
    open_through_path_bar(&mut h, &report);

    click(&mut h, "Undo");
    click(&mut h, "Save");
    if h.query_by_label("Confirm Save").is_some() {
        click(&mut h, "Confirm Save");
    }
    assert_eq!(std::fs::read_to_string(&report).unwrap(), "The report.");
}

#[test]
fn the_fields_own_undo_does_not_reach_the_previous_document() {
    let dir = Dir::new("field-undo");
    let other = dir.file("other.txt", "Other document.");
    let mut h = harness(GrammarCraftApp::new());
    type_text(&mut h, "Private draft.");
    open_through_path_bar(&mut h, &other);
    if h.query_by_label("Discard").is_some() {
        click(&mut h, "Discard");
    }

    h.get_by_role_and_label(Role::MultilineTextInput, "Document Editor")
        .click();
    h.step();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(4);
    assert_eq!(h.state().session.doc().text(), "Other document.");
}

#[test]
fn a_typed_and_cancelled_path_is_not_written_without_asking() {
    let dir = Dir::new("typed");
    let other = dir.file("other.txt", "Someone else's file.");
    let mut h = harness(GrammarCraftApp::new());
    type_text(&mut h, "My words.");
    click(&mut h, "Open");
    h.state_mut().path_input = other.clone();
    h.run_steps(2);
    click(&mut h, "Cancel");
    click(&mut h, "Save");
    assert!(h.state().path_input.is_empty());

    h.state_mut().path_input = other.clone();
    h.run_steps(2);
    click(&mut h, "Confirm Save");
    assert!(h.query_by_label_contains("already exists").is_some());
    escape(&mut h);
    assert_eq!(
        std::fs::read_to_string(&other).unwrap(),
        "Someone else's file."
    );
}

#[test]
fn deleting_everything_then_saving_writes_an_empty_file() {
    let dir = Dir::new("empty");
    let path = dir.file("draft.txt", "Delete me.");
    let mut h = harness(GrammarCraftApp::new());
    open_through_path_bar(&mut h, &path);

    h.get_by_role_and_label(Role::MultilineTextInput, "Document Editor")
        .click();
    h.step();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.key_press(egui::Key::Backspace);
    h.run_steps(4);
    click(&mut h, "Save");
    if h.query_by_label("Confirm Save").is_some() {
        click(&mut h, "Confirm Save");
    }
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "");
}
