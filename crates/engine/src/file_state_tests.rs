//! File binding and unsaved work, through commands only.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};

use crate::{MockOsTextBridge, OsSelection, Session};

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("gc-file-{name}-{}", std::process::id()));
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

fn run(session: &mut Session, id: &str, params: Value) -> Value {
    session.run(id, &params).expect(id)
}

fn set(session: &mut Session, text: &str) {
    run(
        session,
        "doc.set_text",
        json!({ "text": text, "allow_empty": true }),
    );
}

fn get(session: &mut Session, key: &str) -> Value {
    run(session, "doc.get", json!({}))[key].clone()
}

fn read(path: &str) -> String {
    std::fs::read_to_string(Path::new(path)).expect("read file")
}

#[test]
fn undo_after_open_cannot_write_the_previous_document_over_the_file() {
    let dir = Dir::new("open-undo");
    let report = dir.file("report.txt", "The report.");
    let mut session = Session::new();
    set(&mut session, "Scratch notes.");
    run(&mut session, "doc.open", json!({ "path": report }));
    let _ = session.run("history.undo", &json!({}));
    run(&mut session, "doc.save", json!({ "path": report }));
    assert_eq!(read(&report), "The report.");
}

#[test]
fn the_file_follows_its_document_through_undo_and_redo() {
    let dir = Dir::new("follow");
    let a = dir.file("a.txt", "Document A.");
    let mut session = Session::new();
    run(&mut session, "doc.open", json!({ "path": a }));
    run(&mut session, "doc.new", json!({ "text": "Document B." }));
    assert_eq!(get(&mut session, "path"), Value::Null);
    assert!(session.run("doc.save", &json!({})).is_err());

    run(&mut session, "history.undo", json!({}));
    assert_eq!(get(&mut session, "path"), json!(a));
    assert_eq!(get(&mut session, "dirty"), json!(false));
    run(&mut session, "history.redo", json!({}));
    assert_eq!(get(&mut session, "path"), Value::Null);
}

#[test]
fn save_as_moves_the_whole_history_of_a_document_to_the_new_file() {
    let dir = Dir::new("save-as");
    let old = dir.file("old.txt", "First.");
    let new = dir.path("new.txt");
    let mut session = Session::new();
    run(&mut session, "doc.open", json!({ "path": old }));
    set(&mut session, "Second.");
    run(&mut session, "doc.save", json!({ "path": new }));
    run(&mut session, "history.undo", json!({}));
    assert_eq!(get(&mut session, "path"), json!(new));
    assert_eq!(get(&mut session, "dirty"), json!(true));
    run(&mut session, "doc.save", json!({}));
    assert_eq!((read(&old), read(&new)), ("First.".into(), "First.".into()));
}

#[test]
fn a_document_whose_file_was_saved_over_is_unbound_and_unsaved() {
    let dir = Dir::new("saved-over");
    let a = dir.file("a.txt", "Document A.");
    let mut session = Session::new();
    run(&mut session, "doc.open", json!({ "path": a }));
    run(&mut session, "doc.new", json!({ "text": "Document B." }));
    run(&mut session, "doc.save", json!({ "path": a }));
    run(&mut session, "history.undo", json!({}));
    assert_eq!(session.doc().text(), "Document A.");
    assert_eq!(get(&mut session, "path"), Value::Null);
    assert_eq!(get(&mut session, "dirty"), json!(true));
}

#[test]
fn dirty_follows_the_saved_content_in_every_format() {
    let dir = Dir::new("dirty");
    for name in ["n.txt", "n.docx", "n.grammarcraft.json"] {
        let path = dir.path(name);
        let mut session = Session::new();
        assert_eq!(get(&mut session, "dirty"), json!(false));
        set(&mut session, "One.");
        assert_eq!(get(&mut session, "dirty"), json!(true), "{name}");
        run(&mut session, "doc.save", json!({ "path": path }));
        assert_eq!(get(&mut session, "dirty"), json!(false), "{name}");
        set(&mut session, "Two.");
        assert_eq!(get(&mut session, "dirty"), json!(true), "{name}");
        run(&mut session, "history.undo", json!({}));
        assert_eq!(get(&mut session, "dirty"), json!(false), "{name}");
        run(&mut session, "history.redo", json!({}));
        assert_eq!(get(&mut session, "dirty"), json!(true), "{name}");

        let nowhere = dir.path("missing/n.txt");
        assert!(
            session
                .run("doc.save", &json!({ "path": nowhere }))
                .is_err()
        );
        assert_eq!(get(&mut session, "dirty"), json!(true), "{name}");
        assert_eq!(get(&mut session, "path"), json!(path), "{name}");

        run(&mut session, "doc.open", json!({ "path": path }));
        assert_eq!(get(&mut session, "dirty"), json!(false), "{name}");
    }
}

#[test]
fn settings_and_dismissals_are_unsaved_work_only_where_the_file_stores_them() {
    let dir = Dir::new("settings");
    let text = dir.file("n.txt", "He recieve it.");
    let json_path = dir.path("n.grammarcraft.json");
    let mut session = Session::new();
    run(&mut session, "doc.open", json!({ "path": text }));
    run(&mut session, "goals.set", json!({ "formality": "formal" }));
    run(&mut session, "dict.add", json!({ "word": "alpha" }));
    assert_eq!(get(&mut session, "dirty"), json!(false));

    run(&mut session, "doc.save", json!({ "path": json_path }));
    let issues = run(&mut session, "review.check", json!({}));
    let id = issues["issues"][0]["id"].clone();
    run(&mut session, "review.dismiss", json!({ "issue_id": id }));
    assert_eq!(get(&mut session, "dirty"), json!(false));
    run(&mut session, "dict.add", json!({ "word": "beta" }));
    assert_eq!(get(&mut session, "dirty"), json!(true));
    run(&mut session, "history.undo", json!({}));
    assert_eq!(get(&mut session, "dirty"), json!(false));
}

#[test]
fn emptying_a_document_is_an_edit_that_can_be_saved_and_reopened() {
    let dir = Dir::new("empty");
    for (name, emptied) in [("n.txt", ""), ("n.grammarcraft.json", " \n ")] {
        let path = dir.path(name);
        let mut session = Session::new();
        set(&mut session, "Words.");
        run(&mut session, "doc.save", json!({ "path": path }));
        // API, native messaging and extension clients keep their refusal.
        assert!(
            session
                .run("doc.set_text", &json!({ "text": emptied }))
                .is_err()
        );
        set(&mut session, emptied);
        assert_eq!(get(&mut session, "dirty"), json!(true), "{name}");
        run(&mut session, "history.undo", json!({}));
        assert_eq!(session.doc().text(), "Words.");
        run(&mut session, "history.redo", json!({}));
        run(&mut session, "doc.save", json!({}));
        let mut reopened = Session::new();
        run(&mut reopened, "doc.open", json!({ "path": path }));
        assert_eq!(reopened.doc().text(), emptied, "{name}");
    }
}

#[test]
fn text_from_outside_makes_an_unbound_document_that_is_unsaved_once_changed() {
    let dir = Dir::new("capture");
    let a = dir.file("a.txt", "Document A.");
    let mut session = Session::new();
    session.set_os_bridge(Arc::new(MockOsTextBridge::new(Some(OsSelection {
        text: "Selected text.".to_owned(),
        anchor: None,
        app_name: None,
    }))));
    for (command, params) in [
        ("overlay.capture", json!({})),
        ("doc.new", json!({ "text": "Pasted text." })),
    ] {
        run(&mut session, "doc.open", json!({ "path": a }));
        run(&mut session, command, params);
        assert_eq!(get(&mut session, "path"), Value::Null, "{command}");
        assert_eq!(get(&mut session, "dirty"), json!(false), "{command}");
        set(&mut session, "Changed.");
        assert_eq!(get(&mut session, "dirty"), json!(true), "{command}");
    }
}

#[test]
fn a_proposal_staged_for_one_document_cannot_be_applied_to_another() {
    let mut session = Session::new();
    set(
        &mut session,
        "We shipped due to the fact that it was ready.",
    );
    run(&mut session, "ai.rewrite", json!({}));
    run(&mut session, "doc.new", json!({ "text": "Unrelated." }));
    assert!(session.run("ai.applyResult", &json!({})).is_err());
}
