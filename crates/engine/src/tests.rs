use std::sync::Arc;

use grammarcraft_core::{
    Audience, Context, Formality, MAX_DOCUMENT_BYTES, MAX_SNIPPET_BYTES, MAX_UNDO_STEPS,
    PersonalDictionary, Purpose, SnippetCatalog,
};
use serde_json::{Value, json};

use crate::file_access::{self, AutomationRoots};
use crate::{CmdError, Session, registry};

fn run(session: &mut Session, id: &str, params: Value) -> Result<Value, CmdError> {
    session.run(id, &params)
}

#[test]
fn every_registered_id_is_unique_and_documented() {
    let mut seen = std::collections::HashSet::new();
    for spec in registry().all() {
        assert!(seen.insert(spec.id), "duplicate command id `{}`", spec.id);
        assert!(!spec.label.is_empty(), "`{}` has no label", spec.id);
        assert!(!spec.location.is_empty(), "`{}` has no location", spec.id);
        assert!(
            spec.params.trim_start().starts_with('{'),
            "`{}` params are not a JSON object",
            spec.id
        );
    }
}

#[test]
fn the_registry_reports_every_command() {
    let described = registry().describe();
    let ids: Vec<&str> = described
        .as_array()
        .expect("describe returns an array")
        .iter()
        .filter_map(|entry| entry.get("id").and_then(Value::as_str))
        .collect();
    for expected in [
        "doc.set_text",
        "doc.new",
        "doc.get",
        "doc.clear",
        "doc.save",
        "doc.open",
        "history.undo",
        "history.redo",
        "goals.set",
        "stats.measure",
        "review.check",
        "review.apply",
        "review.apply_all",
        "review.dismiss",
        "dict.add",
        "dict.remove",
        "dict.import",
        "dict.export",
        "style.add_rule",
        "style.remove_rule",
        "style.list",
        "snippet.add",
        "snippet.remove",
        "snippet.expand",
        "snippet.list",
        "translate.configure",
        "translate.live",
        "translate.status",
        "overlay.status",
        "overlay.capture",
        "overlay.apply",
        "ai.models",
        "ai.selectModel",
        "ai.installModel",
        "dataset.generate",
        "dataset.tag",
        "dataset.eval_frozen",
        "model.train_calibrate",
        "model.quantize",
        "model.benchmark_latency",
        "model.infer",
        "review.clarity_tone",
        "review.rewrite",
    ] {
        assert!(ids.contains(&expected), "missing `{expected}` in {ids:?}");
    }
    assert_eq!(ids.len(), 58);
    assert_eq!(ids.len(), registry().all().len());
}

#[test]
fn set_text_get_and_measure_round_trip() {
    let mut session = Session::new();
    let stats = run(
        &mut session,
        "doc.set_text",
        json!({"text": "First sentence. Second sentence!"}),
    )
    .expect("valid text");
    assert_eq!(stats.get("words").and_then(Value::as_u64), Some(4));
    assert_eq!(stats.get("sentences").and_then(Value::as_u64), Some(2));
    assert_eq!(stats.get("paragraphs").and_then(Value::as_u64), Some(1));

    let fetched = run(&mut session, "doc.get", json!({})).expect("pure read");
    assert_eq!(
        fetched.get("text").and_then(Value::as_str),
        Some("First sentence. Second sentence!")
    );
    let measured = run(&mut session, "stats.measure", json!({})).expect("pure stats");
    assert_eq!(measured, stats);
}

#[test]
fn undo_and_redo_restore_exact_state_and_bound_history() {
    let mut session = Session::new();
    assert!(matches!(
        run(&mut session, "history.undo", json!({})),
        Err(CmdError::Disabled(_))
    ));

    run(&mut session, "doc.set_text", json!({"text": "first"})).expect("set 1");
    run(&mut session, "doc.set_text", json!({"text": "second"})).expect("set 2");
    assert_eq!(session.doc().text(), "second");

    run(&mut session, "history.undo", json!({})).expect("undo to first");
    assert_eq!(session.doc().text(), "first");
    run(&mut session, "history.redo", json!({})).expect("redo to second");
    assert_eq!(session.doc().text(), "second");

    for i in 0..(MAX_UNDO_STEPS + 20) {
        run(
            &mut session,
            "doc.set_text",
            json!({"text": format!("v{i}")}),
        )
        .expect("bounded set");
    }
    assert_eq!(session.undo_len(), MAX_UNDO_STEPS);
}

/// A finding can span a whole sentence; one of more than 1 KiB used to make every check fail.
#[test]
fn very_long_sentence_is_reported_and_can_be_dismissed() {
    let mut session = Session::new();
    let sentence = format!("The committee met {}today.", "again and again ".repeat(100));
    run(&mut session, "doc.set_text", json!({ "text": sentence })).expect("set text");

    let long_sentence_id = |report: &Value| {
        report["issues"]
            .as_array()
            .expect("issues")
            .iter()
            .find(|issue| issue["rule_id"] == "clarity.long_sentence")
            .map(|issue| issue["id"].clone())
    };
    let report = run(&mut session, "review.check", json!({})).expect("check long sentence");
    let id = long_sentence_id(&report).expect("long sentence is reported");
    run(&mut session, "review.dismiss", json!({ "issue_id": id })).expect("dismiss");
    let report = run(&mut session, "review.check", json!({})).expect("recheck");
    assert!(long_sentence_id(&report).is_none());
}

#[test]
fn review_check_apply_dismiss_and_dict_round_trip() {
    let mut session = Session::new();
    run(
        &mut session,
        "doc.set_text",
        json!({"text": "Xylophonia in order to finish."}),
    )
    .expect("set");

    let initial = run(&mut session, "review.check", json!({})).expect("check");
    let issues = initial["issues"].as_array().expect("issues array");
    let redundancy_id = issues
        .iter()
        .find(|i| i["rule_id"] == "clarity.redundancy")
        .and_then(|i| i["id"].as_u64())
        .expect("redundancy issue id");

    run(
        &mut session,
        "review.apply",
        json!({"issue_id": redundancy_id}),
    )
    .expect("apply suggestion");
    assert_eq!(session.doc().text(), "Xylophonia to finish.");

    // Add unknown word to document dictionary and verify it disappears.
    let after_apply = run(&mut session, "review.check", json!({})).expect("recheck");
    assert!(
        after_apply["issues"]
            .as_array()
            .expect("issues")
            .iter()
            .any(|i| i["rule_id"] == "proof.spelling")
    );
    run(&mut session, "dict.add", json!({"word": "Xylophonia"})).expect("add word");
    let after_dict = run(&mut session, "review.check", json!({})).expect("recheck after dict");
    assert!(
        !after_dict["issues"]
            .as_array()
            .expect("issues")
            .iter()
            .any(|i| i["rule_id"] == "proof.spelling")
    );

    // Removing word brings spelling issue back, then dismiss suppresses it.
    run(&mut session, "dict.remove", json!({"word": "Xylophonia"})).expect("remove word");
    let after_remove = run(&mut session, "review.check", json!({})).expect("recheck");
    let spell_id = after_remove["issues"]
        .as_array()
        .expect("issues")
        .iter()
        .find(|i| i["rule_id"] == "proof.spelling")
        .and_then(|i| i["id"].as_u64())
        .expect("spelling id");
    run(
        &mut session,
        "review.dismiss",
        json!({"issue_id": spell_id}),
    )
    .expect("dismiss");
    let after_dismiss = run(&mut session, "review.check", json!({})).expect("recheck");
    assert!(
        after_dismiss["issues"]
            .as_array()
            .expect("issues")
            .is_empty()
    );
}

#[test]
fn save_and_open_atomic_round_trip_and_confines_automation_roots() {
    let base = std::env::temp_dir().join(format!("gc-engine-io-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let read_dir = base.join("read");
    let write_dir = base.join("write");
    let outside_dir = base.join("outside");
    std::fs::create_dir_all(&read_dir).expect("read dir");
    std::fs::create_dir_all(&write_dir).expect("write dir");
    std::fs::create_dir_all(&outside_dir).expect("outside dir");
    std::fs::write(read_dir.join("note.txt"), "Sample in read root.").expect("seed file");
    std::fs::write(outside_dir.join("secret.txt"), "Secret").expect("outside file");

    let roots = AutomationRoots::new(Some(&read_dir), Some(&write_dir))
        .expect("valid roots")
        .expect("some roots");

    file_access::confine(Some(&roots), || {
        let mut session = Session::new();
        // Reading inside read_dir succeeds.
        let read_path = read_dir.join("note.txt").to_string_lossy().into_owned();
        run(&mut session, "doc.open", json!({"path": read_path})).expect("open inside read root");
        assert_eq!(session.doc().text(), "Sample in read root.");

        // Reading outside read_dir fails.
        let outside_read = outside_dir
            .join("secret.txt")
            .to_string_lossy()
            .into_owned();
        let err = run(&mut session, "doc.open", json!({"path": outside_read}))
            .expect_err("read outside root must fail");
        assert!(matches!(err, CmdError::Failed(m) if m.contains("outside the read root")));

        // Traversal out of write_dir fails.
        let traversal = format!(
            "{}/../outside/escape.grammarcraft.json",
            write_dir.display()
        );
        let err = run(&mut session, "doc.save", json!({"path": traversal}))
            .expect_err("traversal outside write root must fail");
        assert!(matches!(err, CmdError::Failed(m) if m.contains("outside the write root")));

        // Writing inside write_dir succeeds atomically.
        run(
            &mut session,
            "goals.set",
            json!({"formality": "formal", "context": "academic"}),
        )
        .expect("goals");
        run(&mut session, "dict.add", json!({"word": "GrammarCraft"})).expect("dict");
        let save_path = write_dir
            .join("saved.grammarcraft.json")
            .to_string_lossy()
            .into_owned();
        run(&mut session, "doc.save", json!({"path": save_path})).expect("save inside write root");
    });

    // Open saved JSON unconfined and verify round-trip fidelity.
    let mut restored = Session::new();
    let save_path = write_dir
        .join("saved.grammarcraft.json")
        .to_string_lossy()
        .into_owned();
    run(&mut restored, "doc.open", json!({"path": save_path})).expect("open saved json");
    assert_eq!(restored.doc().text(), "Sample in read root.");
    assert_eq!(restored.goals().formality, Formality::Formal);
    assert_eq!(restored.goals().context, Context::Academic);
    assert!(restored.personal_dict().contains("grammarcraft"));

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn doc_clear_is_disabled_when_empty_and_clears_when_populated() {
    let mut session = Session::new();
    let error = run(&mut session, "doc.clear", json!({})).expect_err("document starts empty");
    assert!(
        matches!(&error, CmdError::Disabled(reason) if reason.contains("empty")),
        "{error:?}"
    );

    run(&mut session, "doc.set_text", json!({"text": "hello"})).expect("valid set");
    let cleared = run(&mut session, "doc.clear", json!({})).expect("document is populated");
    assert_eq!(
        cleared.get("cleared_bytes").and_then(Value::as_u64),
        Some(5)
    );
    assert!(session.doc().is_empty());
}

#[test]
fn goals_set_updates_atomically_and_rejects_invalid_values() {
    let mut session = Session::new();
    let updated = run(
        &mut session,
        "goals.set",
        json!({
            "audience": "specialized",
            "formality": "formal",
            "context": "academic",
            "purpose": "explain"
        }),
    )
    .expect("valid goals");
    assert_eq!(
        updated.get("audience").and_then(Value::as_str),
        Some("specialized")
    );
    assert_eq!(session.goals().audience, Audience::Specialized);
    assert_eq!(session.goals().formality, Formality::Formal);
    assert_eq!(session.goals().context, Context::Academic);
    assert_eq!(session.goals().purpose, Purpose::Explain);

    let error = run(
        &mut session,
        "goals.set",
        json!({"audience": "general", "purpose": "not_a_purpose"}),
    )
    .expect_err("invalid purpose must be rejected");
    assert!(matches!(error, CmdError::Params(_)), "{error:?}");
    assert_eq!(session.goals().audience, Audience::Specialized);
}

#[test]
fn hostile_parameters_never_panic() {
    let junk = [
        json!(null),
        json!(true),
        json!(0),
        json!(-1),
        json!(1.5),
        json!(""),
        json!("x"),
        json!([]),
        json!([1, 2]),
        json!({}),
        json!({"text": 1}),
        json!({"text": ""}),
        json!({"text": "\u{0}\u{1}"}),
        json!({"text": "a".repeat(200_000)}),
        json!({"text": "a".repeat(MAX_DOCUMENT_BYTES + 1)}),
        json!({"path": ""}),
        json!({"path": "/nonexistent/nowhere/foo.txt"}),
        json!({"word": 123}),
        json!({"word": "a".repeat(512)}),
        json!({"issue_id": u64::MAX}),
        json!({"issue_id": 1e300}),
        json!({"audience": 123}),
        json!({"id": "r1", "kind": "pattern", "pattern": "[unclosed", "rationale": "x"}),
        json!({"prefix": "/greet", "values": 123}),
        json!({"text": "ola", "lang": "a\u{e9}", "language": "a\u{e9}"}),
        json!({"text": "ola", "lang": "\u{65e5}\u{672c}", "language": "\u{65e5}\u{672c}"}),
        json!({"unknown": {"nested": [true, null]}}),
    ];
    let mock_bridge = std::sync::Arc::new(crate::MockOsTextBridge::new(None));
    for spec in registry().all() {
        for params in &junk {
            let mut session = Session::new();
            session.set_os_bridge(
                std::sync::Arc::clone(&mock_bridge) as std::sync::Arc<dyn crate::OsTextBridge>
            );
            let _ = session.run(spec.id, params);
        }
    }
}

#[test]
fn multibyte_language_tags_do_not_panic_and_fall_back_to_the_raw_tag() {
    assert_eq!(crate::lang_family_key("a\u{e9}"), "a\u{e9}");
    assert_eq!(
        crate::lang_family_key(" \u{65e5}\u{672c} "),
        "\u{65e5}\u{672c}"
    );
    assert_eq!(crate::lang_family_key("PT-br"), "pt");
    let mut session = Session::new();
    let _ = run(
        &mut session,
        "review.check",
        json!({"text": "Hello world.", "lang": "a\u{e9}"}),
    );
}

#[test]
fn style_guide_and_snippet_commands_round_trip_with_undo() {
    let mut session = Session::new();
    run(
        &mut session,
        "doc.set_text",
        json!({"text": "We utilize grammarcraft today."}),
    )
    .expect("set text");

    run(
        &mut session,
        "style.add_rule",
        json!({
            "id": "prefer-use",
            "kind": "preferred_term",
            "discouraged": "utilize",
            "preferred": "use",
            "rationale": "Keep wording direct."
        }),
    )
    .expect("add preferred_term");
    run(
        &mut session,
        "style.add_rule",
        json!({
            "id": "brand-case",
            "kind": "brand_casing",
            "exact": "GrammarCraft",
            "rationale": "Use official casing."
        }),
    )
    .expect("add brand_casing");
    let listed = run(&mut session, "style.list", json!({})).expect("list");
    assert_eq!(listed["count"], 2);

    let report = run(&mut session, "review.check", json!({})).expect("check");
    let style_issues: Vec<_> = report["issues"]
        .as_array()
        .expect("issues")
        .iter()
        .filter(|i| i["category"] == "style_guide")
        .collect();
    assert_eq!(style_issues.len(), 2);

    // Invalid pattern rule fails with Params and leaves guide intact.
    let err = run(
        &mut session,
        "style.add_rule",
        json!({"id": "bad", "kind": "pattern", "pattern": "(unclosed", "rationale": "x"}),
    )
    .expect_err("invalid regex");
    assert!(matches!(err, CmdError::Params(_)));

    run(
        &mut session,
        "style.remove_rule",
        json!({"id": "brand-case"}),
    )
    .expect("remove");
    assert_eq!(session.style_guide().len(), 1);
    run(&mut session, "history.undo", json!({})).expect("undo removal");
    assert_eq!(session.style_guide().len(), 2);

    run(
        &mut session,
        "snippet.add",
        json!({"prefix": "/sig", "title": "Signature", "body": "Regards, {{name}}"}),
    )
    .expect("add snippet");
    let expanded = run(
        &mut session,
        "snippet.expand",
        json!({"prefix": "/sig", "values": {"name": "Ana"}}),
    )
    .expect("expand");
    assert_eq!(expanded["text"], "Regards, Ana");
    assert_eq!(
        run(&mut session, "snippet.list", json!({})).expect("list")["count"],
        1
    );
    run(&mut session, "snippet.remove", json!({"prefix": "/sig"})).expect("remove");
    assert!(session.snippets().is_empty());
}

#[test]
fn dict_import_and_export_respect_automation_roots_and_utf16le() {
    let base = std::env::temp_dir().join(format!("gc-engine-dic-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let read_dir = base.join("read");
    let write_dir = base.join("write");
    let outside_dir = base.join("outside");
    std::fs::create_dir_all(&read_dir).expect("read");
    std::fs::create_dir_all(&write_dir).expect("write");
    std::fs::create_dir_all(&outside_dir).expect("outside");

    let mut seed = grammarcraft_core::PersonalDictionary::new();
    seed.add_with_case("ArtCraft", true).expect("seed");
    let dic_in = read_dir.join("CUSTOM.DIC");
    std::fs::write(&dic_in, seed.to_custom_dic_utf16le()).expect("write seed");

    let roots = AutomationRoots::new(Some(&read_dir), Some(&write_dir))
        .expect("roots")
        .expect("some");
    file_access::confine(Some(&roots), || {
        let mut session = Session::new();
        run(
            &mut session,
            "dict.import",
            json!({"path": dic_in.to_string_lossy()}),
        )
        .expect("import inside read root");
        assert!(session.personal_dict().contains("ArtCraft"));
        assert!(!session.personal_dict().contains("artcraft"));

        let out_file = write_dir.join("OUT.DIC");
        let exported = run(
            &mut session,
            "dict.export",
            json!({"path": out_file.to_string_lossy(), "encoding": "utf16le"}),
        )
        .expect("export inside write root");
        assert_eq!(exported["encoding"], "utf16le");

        let outside_file = outside_dir.join("BAD.DIC");
        let err = run(
            &mut session,
            "dict.export",
            json!({"path": outside_file.to_string_lossy()}),
        )
        .expect_err("outside write root blocked");
        assert!(matches!(err, CmdError::Failed(m) if m.contains("outside the write root")));
    });

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn docx_save_and_open_round_trips_and_rejects_corrupted_bytes() {
    let base = std::env::temp_dir().join(format!("gc-engine-docx-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("temp dir");

    let docx_path = base.join("sample.docx").to_string_lossy().into_owned();
    let text = "First paragraph.\nSecond paragraph with café.";

    let mut session = Session::new();
    run(&mut session, "doc.set_text", json!({"text": text})).expect("set text");
    let saved = run(&mut session, "doc.save", json!({"path": docx_path})).expect("save docx");
    assert_eq!(saved["format"], "docx");

    let mut restored = Session::new();
    let opened = run(&mut restored, "doc.open", json!({"path": docx_path})).expect("open docx");
    assert_eq!(opened["format"], "docx");
    assert_eq!(restored.doc().text(), text);

    let corrupt_path = base.join("corrupt.docx").to_string_lossy().into_owned();
    std::fs::write(&corrupt_path, b"PK\x03\x04not-a-valid-docx").expect("write corrupt");
    let err = run(&mut restored, "doc.open", json!({"path": corrupt_path}))
        .expect_err("corrupt docx returns Params error");
    assert!(matches!(err, CmdError::Params(_)), "{err:?}");

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn ai_cloud_consent_blocks_without_grant_and_mock_provider_applies_with_undo() {
    use craft_ai_core::mock::{MockProvider, Outcome, Script};
    use craft_ai_core::{
        CapabilityId, CapabilitySpec, InputRole, ModelId, ModelInfo, Output, Payload,
    };
    use std::sync::Arc;

    let mut session = Session::new();
    run(
        &mut session,
        "doc.set_text",
        json!({"text": "Original draft sentence."}),
    )
    .expect("set text");

    // Switching to cloud without granting consent must block remote execution.
    run(
        &mut session,
        "ai.consent",
        json!({"granted": false, "locality": "cloud"}),
    )
    .expect("set cloud unconsented");
    let blocked = run(
        &mut session,
        "ai.rewrite",
        json!({"instruction": "tighten"}),
    )
    .expect_err("cloud call without consent must be blocked");
    assert!(matches!(blocked, CmdError::Disabled(m) if m.contains("consent")));

    // Wire a network-free MockProvider and grant consent.
    let model_id = ModelId::new("mock-writer").expect("valid model id");
    let spec = CapabilitySpec::new(CapabilityId::parse("text.complete").expect("cap"))
        .accepting(InputRole::System, 1)
        .accepting(InputRole::Prompt, 1);
    let provider = Arc::new(MockProvider::new(
        vec![ModelInfo::new(model_id, "Mock Writer").with(spec)],
        Script {
            running_polls: 0,
            text_chunks: Vec::new(),
            outcome: Outcome::Succeed(vec![Output {
                payload: Payload::text("Refined concise sentence."),
                label: None,
            }]),
        },
    ));
    session
        .set_cloud_provider("mock-writer", provider)
        .expect("wire mock provider");
    run(
        &mut session,
        "ai.consent",
        json!({"granted": true, "locality": "cloud"}),
    )
    .expect("grant consent");

    let staged =
        run(&mut session, "ai.rewrite", json!({})).expect("consented mock rewrite succeeds");
    assert_eq!(staged["proposal"]["proposed"], "Refined concise sentence.");
    assert_eq!(session.doc().text(), "Original draft sentence.");

    run(&mut session, "ai.applyResult", json!({})).expect("apply AI proposal");
    assert_eq!(session.doc().text(), "Refined concise sentence.");

    run(&mut session, "history.undo", json!({})).expect("undo AI proposal");
    assert_eq!(session.doc().text(), "Original draft sentence.");
}

#[test]
fn offline_rewrite_and_tone_change_only_the_matched_text() {
    let original = " \tFirst  paragraph.\r\n\r\n\tWe tested in order to learn, and don't  stop.\nLast line.  \r\n\n";
    for (id, params, expected) in [
        (
            "ai.rewrite",
            json!({}),
            original.replace("in order to", "to"),
        ),
        (
            "ai.adjustTone",
            json!({"tone": "formal"}),
            original.replace("don't", "do not"),
        ),
        (
            "ai.adjustTone",
            json!({"tone": "friendly"}),
            original.replace("First", "Hi there — First"),
        ),
    ] {
        let mut session = Session::new();
        run(&mut session, "doc.set_text", json!({ "text": original })).expect("set text");
        run(&mut session, id, params).expect("offline proposal");
        run(&mut session, "ai.applyResult", json!({})).expect("apply");
        assert_eq!(session.doc().text(), expected, "{id}");
    }
}

#[test]
fn offline_rewrite_with_nothing_to_change_stages_nothing_and_drops_the_old_proposal() {
    for (id, params, cannot_follow) in [
        ("ai.rewrite", json!({}), false),
        (
            "ai.rewrite",
            json!({"instruction": "make it shorter"}),
            true,
        ),
        ("ai.adjustTone", json!({"tone": "formal"}), false),
    ] {
        let mut session = Session::new();
        let text = "Nothing here matches.\n\nSecond paragraph.";
        run(&mut session, "doc.set_text", json!({ "text": text })).expect("set text");
        run(&mut session, "ai.expand", json!({})).expect("older proposal");

        let err = run(&mut session, id, params).expect_err("nothing to change");
        assert!(
            matches!(&err, CmdError::Disabled(m) if m.contains("nothing to change")
                && m.contains("cannot follow instructions") == cannot_follow),
            "{err:?}"
        );
        assert!(!session.has_pending_ai_proposal(), "{id}");
        assert_eq!(session.doc().text(), text);
    }
}

#[test]
fn similarity_check_enforces_automation_roots_and_citations_format_all_styles() {
    let base = std::env::temp_dir().join(format!("gc-engine-m4-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let read_dir = base.join("corpus");
    let outside_dir = base.join("outside");
    std::fs::create_dir_all(&read_dir).expect("corpus dir");
    std::fs::create_dir_all(&outside_dir).expect("outside dir");
    std::fs::write(
        read_dir.join("ref.txt"),
        "Deterministic shingle overlap detection keeps user files local and auditable.",
    )
    .expect("seed corpus");

    let roots = AutomationRoots::new(Some(&read_dir), None)
        .expect("roots")
        .expect("some");
    file_access::confine(Some(&roots), || {
        let mut session = Session::new();
        run(
            &mut session,
            "doc.set_text",
            json!({"text": "Deterministic shingle overlap detection keeps user files local and auditable."}),
        )
        .expect("set text");

        let blocked = run(
            &mut session,
            "similarity.check",
            json!({"directory": outside_dir.to_string_lossy()}),
        )
        .expect_err("outside dir must be blocked");
        assert!(matches!(blocked, CmdError::Failed(m) if m.contains("outside the read root")));

        let sim = run(
            &mut session,
            "similarity.check",
            json!({"directory": read_dir.to_string_lossy()}),
        )
        .expect("authorized similarity check");
        assert!(sim["overall_percent"].as_u64().unwrap_or(0) >= 80);

        let bib = r#"@article{rust2026, author={Ada Lovelace}, title={Rust Craft}, journal={Systems}, year={2026}}"#;
        let val = run(&mut session, "citations.validate", json!({"bibtex": bib}))
            .expect("validate bibtex");
        assert_eq!(val["entry_count"], 1);
        for style in grammarcraft_core::CitationStyle::ALL {
            let formatted = run(
                &mut session,
                "citations.format",
                json!({"bibtex": bib, "style": style.as_str()}),
            )
            .expect("format style");
            assert!(
                formatted["formatted"][0]
                    .as_str()
                    .is_some_and(|s| s.contains("Rust Craft"))
            );
        }
    });

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn legacy_goals_json_without_inclusive_language_deserializes_cleanly() {
    let parsed: grammarcraft_core::WritingGoals = serde_json::from_str(
        r#"{"audience":"general","formality":"neutral","context":"general","purpose":"inform"}"#,
    )
    .expect("backward compatible goals json");
    assert!(!parsed.inclusive_language);
}

#[test]
fn ai_native_consent_history_and_memory_secrets_persist_in_isolated_dir() {
    use craft_ai_native::secrets::{MemoryStore, SecretStore};
    use grammarcraft_core::{AiConsentStatus, AiLocalityMode};
    use std::sync::Arc;

    let base = std::env::temp_dir().join(format!("gc-engine-native-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("temp dir");
    let consent_path = base.join("consent.json");
    let history_path = base.join("jobs.jsonl");
    let store: Arc<dyn SecretStore> = Arc::new(MemoryStore::default());

    let mut session = Session::new();
    session.configure_ai_storage(
        Some(consent_path.clone()),
        Some(history_path.clone()),
        Arc::clone(&store),
    );
    session
        .store_ai_secret("openai-default", "sk-test-123")
        .expect("store in memory store");
    assert!(session.has_ai_secret("openai-default").expect("read back"));

    run(
        &mut session,
        "doc.set_text",
        json!({"text": "This change is due to the fact that we tested persistence."}),
    )
    .expect("set text");
    run(
        &mut session,
        "ai.consent",
        json!({"granted": true, "locality": "cloud"}),
    )
    .expect("persist granted consent");
    run(
        &mut session,
        "ai.consent",
        json!({"granted": true, "locality": "local"}),
    )
    .expect("switch to local for offline run");
    run(&mut session, "ai.rewrite", json!({})).expect("rewrite logs history");

    // Reopen consent + history from disk into a fresh Session without re-granting: consent remains granted.
    let mut reopened = Session::new();
    reopened.configure_ai_storage(
        Some(consent_path.clone()),
        Some(history_path.clone()),
        store,
    );
    reopened.set_ai_locality_mode(AiLocalityMode::CloudConsentRequired);
    assert!(matches!(
        reopened.ai_consent_status(),
        Ok(AiConsentStatus::Granted { .. })
    ));
    let entries = reopened.ai_history_entries().expect("read history");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].start.role_id, "rewrite");

    // Corrupt consent file fails closed (empty ledger -> RequiredPending).
    std::fs::write(&consent_path, b"{corrupt json").expect("corrupt file");
    let mut damaged = Session::new();
    damaged.configure_ai_storage(Some(consent_path), None, Arc::new(MemoryStore::default()));
    damaged.set_ai_locality_mode(AiLocalityMode::CloudConsentRequired);
    assert!(matches!(
        damaged.ai_consent_status(),
        Ok(AiConsentStatus::RequiredPending { .. })
    ));

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn local_model_runner_verifies_sha256_and_takes_precedence_over_fallback_and_cloud() {
    use craft_ai_client::{LoadedModel, ModelRunner, RunContext};
    use craft_ai_core::{
        AiError, CapabilityId, CapabilitySpec, InputRole, ModelId, ModelInfo, Output, Payload,
        Request,
    };
    use sha2::{Digest, Sha256};
    use std::fmt::Write as _;
    use std::path::Path;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct TestLoadedModel {
        runs: Arc<AtomicUsize>,
    }

    impl LoadedModel for TestLoadedModel {
        fn run(&mut self, request: &Request, _ctx: &RunContext) -> Result<Vec<Output>, AiError> {
            self.runs.fetch_add(1, Ordering::AcqRel);
            let prompt = request
                .inputs
                .iter()
                .find(|input| input.role == InputRole::Prompt)
                .and_then(|input| match &input.payload {
                    Payload::Text { text } => Some(text.as_str()),
                    _ => None,
                })
                .unwrap_or("");
            let rewritten = if prompt.contains("draft") {
                "Refined by local ModelRunner.".to_owned()
            } else {
                "Local runner output.".to_owned()
            };
            Ok(vec![Output {
                payload: Payload::text(rewritten),
                label: None,
            }])
        }

        fn memory_bytes(&self) -> Option<u64> {
            Some(64 * 1024 * 1024)
        }
    }

    struct TestRunner {
        loads: Arc<AtomicUsize>,
        runs: Arc<AtomicUsize>,
    }

    impl ModelRunner for TestRunner {
        fn engine(&self) -> &str {
            "candle"
        }

        fn model(&self) -> ModelInfo {
            let cap = CapabilityId::parse("text.complete").expect("valid cap");
            ModelInfo::new(
                ModelId::new("grammar-rewrite-mini").expect("valid model id"),
                "Grammar Rewrite Mini",
            )
            .with(
                CapabilitySpec::new(cap)
                    .accepting(InputRole::System, 1)
                    .accepting(InputRole::Prompt, 1)
                    .requiring(InputRole::Prompt),
            )
        }

        fn load(&self, _weights: &Path) -> Result<Box<dyn LoadedModel>, AiError> {
            self.loads.fetch_add(1, Ordering::AcqRel);
            Ok(Box::new(TestLoadedModel {
                runs: Arc::clone(&self.runs),
            }))
        }
    }

    let base = std::env::temp_dir().join(format!("gc-local-runner-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("temp dir");
    let weights_path = base.join("model.bin");
    let payload = b"clean-room-test-weights-v1";
    std::fs::write(&weights_path, payload).expect("write dummy weights");

    let mut hex_sha = String::with_capacity(64);
    for b in Sha256::digest(payload) {
        let _ = write!(hex_sha, "{b:02x}");
    }

    let loads = Arc::new(AtomicUsize::new(0));
    let runs = Arc::new(AtomicUsize::new(0));
    let runner = Arc::new(TestRunner {
        loads: Arc::clone(&loads),
        runs: Arc::clone(&runs),
    });

    let mut session = Session::new();
    session
        .register_local_runner(runner, weights_path.clone(), Some(hex_sha))
        .expect("register local runner");

    let status = run(&mut session, "ai.status", json!({})).expect("ai.status");
    assert_eq!(status["local_engines"], json!(["candle"]));

    run(
        &mut session,
        "doc.set_text",
        json!({"text": "Initial draft sentence."}),
    )
    .expect("set text");

    // Local ModelRunner must be chosen automatically ahead of deterministic offline fallback.
    let first = run(&mut session, "ai.rewrite", json!({})).expect("first local runner rewrite");
    assert_eq!(
        first["proposal"]["proposed"],
        "Refined by local ModelRunner."
    );
    assert_eq!(
        first["proposal"]["provider_label"],
        "local-engine:candle/grammar-rewrite-mini"
    );
    assert_eq!(loads.load(Ordering::Acquire), 1);
    assert_eq!(runs.load(Ordering::Acquire), 1);

    // Even when CloudConsentRequired is set without remote consent, registered local ModelRunner
    // handles inference on-device without falling through to remote AI.
    run(
        &mut session,
        "ai.consent",
        json!({"granted": false, "locality": "cloud"}),
    )
    .expect("set cloud locality");
    let second = run(&mut session, "ai.rewrite", json!({})).expect("second rewrite reuses cache");
    assert_eq!(
        second["proposal"]["proposed"],
        "Refined by local ModelRunner."
    );
    assert_eq!(loads.load(Ordering::Acquire), 1, "model stays cached");
    assert_eq!(runs.load(Ordering::Acquire), 2);

    let loaded_info = session
        .loaded_local_model_info()
        .expect("loaded model info available");
    assert_eq!(loaded_info.bytes, 64 * 1024 * 1024);
    assert!(!loaded_info.estimated);

    let unloaded = session.unload_local_model();
    assert_eq!(unloaded.freed.len(), 1);
    assert!(session.loaded_local_model_info().is_none());

    // Tampered weights must be rejected by SHA-256 check BEFORE runner.load() is invoked.
    std::fs::write(&weights_path, b"corrupted-weights").expect("corrupt weights");
    let err = run(&mut session, "ai.rewrite", json!({})).expect_err("sha mismatch must fail");
    assert!(err.to_string().contains("SHA-256 mismatch"));
    assert_eq!(
        loads.load(Ordering::Acquire),
        1,
        "load() not called on bad hash"
    );

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn review_apply_all_fixes_non_overlapping_issues_atomically_with_undo() {
    let mut session = Session::new();
    let original = "Teh cat recieve teh package.";
    run(&mut session, "doc.set_text", json!({ "text": original })).expect("set text");

    let res = run(&mut session, "review.apply_all", json!({})).expect("apply_all");
    let count = res["applied_count"].as_u64().unwrap_or(0);
    assert!(count >= 2, "expected multiple fixes, got {res}");
    let updated = session.doc().text().to_owned();
    assert!(!updated.contains("recieve"), "still had typo: {updated}");
    assert!(!updated.contains("Teh"), "still had Teh: {updated}");

    // Single atomic undo restores the full document before apply_all.
    run(&mut session, "history.undo", json!({})).expect("single undo");
    assert_eq!(session.doc().text(), original);
}

#[test]
fn live_translation_offline_translates_and_applies_with_atomic_undo() {
    let v1_doc: grammarcraft_core::Document =
        serde_json::from_str(r#"{"text":"Hello."}"#).expect("v1 document JSON deserializes");
    assert_eq!(v1_doc.text(), "Hello.");
    assert_eq!(
        v1_doc.live_translation,
        grammarcraft_core::LiveTranslationConfig::default()
    );

    let mut session = Session::new();
    let cfg = run(
        &mut session,
        "translate.configure",
        json!({ "enabled": true, "target_lang": "en" }),
    )
    .expect("configure live translate");
    assert_eq!(cfg["enabled"], true);
    assert_eq!(cfg["target_lang"], "en");

    let status = run(&mut session, "translate.status", json!({})).expect("status");
    assert_eq!(status["enabled"], true);
    assert_eq!(status["cloud_consent_granted"], false);

    run(
        &mut session,
        "doc.set_text",
        json!({ "text": "Olá, bom dia." }),
    )
    .expect("set text");
    let res =
        run(&mut session, "translate.live", json!({ "apply": true })).expect("live translate");
    assert_eq!(res["translated_text"], "Hello, good morning.");
    assert_eq!(res["backend"], "phrasebook");
    assert_eq!(res["partial"], false);
    assert_eq!(res["unchanged"], false);
    assert_eq!(res["coverage"], 1.0);
    assert_eq!(res["applied"], true);
    assert_eq!(session.doc().text(), "Hello, good morning.");

    run(&mut session, "history.undo", json!({})).expect("undo translation");
    assert_eq!(session.doc().text(), "Olá, bom dia.");
}

#[test]
fn live_translation_remote_provider_requires_consent_and_uses_mock_provider() {
    use std::sync::Arc;

    use craft_ai_core::mock::{MockProvider, Outcome, Script};
    use craft_ai_core::{
        CapabilityId, CapabilitySpec, InputRole, ModelId, ModelInfo, Output, Payload,
    };

    let mut session = Session::new();
    let model_id = ModelId::new("mock-translator").expect("valid model id");
    let spec = CapabilitySpec::new(CapabilityId::parse("text.complete").expect("cap"))
        .accepting(InputRole::System, 1)
        .accepting(InputRole::Prompt, 1);
    let provider = Arc::new(MockProvider::new(
        vec![ModelInfo::new(model_id, "Mock Translator").with(spec)],
        Script {
            running_polls: 0,
            text_chunks: Vec::new(),
            outcome: Outcome::Succeed(vec![Output {
                payload: Payload::text("Predictable maintenance is ensured by modularity."),
                label: None,
            }]),
        },
    ));
    session
        .set_cloud_provider("mock-translator", provider)
        .expect("wire mock provider");
    run(
        &mut session,
        "translate.configure",
        json!({ "enabled": true, "target_lang": "en" }),
    )
    .expect("configure live translate");
    run(
        &mut session,
        "doc.set_text",
        json!({ "text": "A modularidade garante manutenção previsível." }),
    )
    .expect("set text");

    let blocked = run(&mut session, "translate.live", json!({ "apply": false }))
        .expect_err("uncached sentence requires remote consent");
    assert!(matches!(blocked, CmdError::Disabled(m) if m.contains("consent")));

    run(
        &mut session,
        "ai.consent",
        json!({ "granted": true, "locality": "cloud" }),
    )
    .expect("grant consent");
    let res = run(&mut session, "translate.live", json!({ "apply": true }))
        .expect("consented remote translation succeeds");
    assert_eq!(
        res["translated_text"],
        "Predictable maintenance is ensured by modularity."
    );
    assert_eq!(
        session.doc().text(),
        "Predictable maintenance is ensured by modularity."
    );

    run(&mut session, "history.undo", json!({})).expect("undo remote translation");
    assert_eq!(
        session.doc().text(),
        "A modularidade garante manutenção previsível."
    );
}

#[test]
fn overlay_capture_reviews_translates_and_replaces_external_selection() {
    use std::sync::Arc;

    use crate::{AnchorRect, MockOsTextBridge, OsSelection};

    let anchor = AnchorRect {
        x: 100.0,
        y: 64.0,
        width: 180.0,
        height: 22.0,
    };
    let bridge = Arc::new(MockOsTextBridge::new(Some(OsSelection {
        text: "Teh system works. Olá, bom dia.".to_owned(),
        anchor: Some(anchor),
        app_name: Some("Notes".to_owned()),
    })));

    let mut session = Session::new();
    session.set_os_bridge(Arc::clone(&bridge) as Arc<dyn crate::OsTextBridge>);

    let status = run(&mut session, "overlay.status", json!({})).expect("overlay status");
    assert_eq!(status["adapter"], "mock-os-bridge");
    assert_eq!(status["capabilities"]["read_selection"], true);
    assert_eq!(status["capabilities"]["replace_selection"], true);
    assert_eq!(status["capabilities"]["anchor_rect"], true);

    run(
        &mut session,
        "translate.configure",
        json!({ "enabled": true, "target_lang": "en" }),
    )
    .expect("enable live translation");

    let captured = run(&mut session, "overlay.capture", json!({})).expect("overlay capture");
    assert_eq!(captured["captured"], true);
    assert_eq!(captured["translated"], true);
    assert_eq!(captured["app_name"], "Notes");
    assert_eq!(session.last_overlay_anchor(), Some(anchor));
    assert_eq!(captured["text"], "Teh system works. Hello, good morning.");
    assert!(
        captured["issues"]
            .as_array()
            .is_some_and(|arr| arr.iter().any(|i| i["excerpt"] == "Teh"))
    );

    let applied = run(&mut session, "overlay.apply", json!({ "apply_all": true }))
        .expect("overlay apply with review.apply_all");
    assert_eq!(applied["applied"], true);
    let final_text = applied["text"].as_str().expect("applied text");
    assert!(!final_text.contains("Teh"), "{final_text}");
    assert!(final_text.contains("Hello, good morning."), "{final_text}");
    assert_eq!(bridge.last_replaced().as_deref(), Some(final_text));
}

#[test]
fn hotkey_binding_validates_and_mock_listener_triggers_overlay_once() {
    use std::sync::Arc;

    use crate::{
        GlobalHotkeyListener, HotkeyBinding, MockHotkeyListener, MockOsTextBridge, OsSelection,
        OsTextBridge, PlatformHotkeyListener, run_hotkey_overlay_once,
    };

    let binding = HotkeyBinding::parse("ctrl + shift + g").expect("valid hotkey");
    assert_eq!(binding.raw, "Ctrl+Shift+G");
    assert_eq!(binding.modifiers, vec!["Ctrl", "Shift"]);
    assert_eq!(binding.key, "G");

    assert!(HotkeyBinding::parse("G").is_err(), "missing modifier");
    assert!(HotkeyBinding::parse("").is_err(), "empty hotkey");
    assert!(
        HotkeyBinding::parse(&"Ctrl+".repeat(20)).is_err(),
        "oversized hotkey"
    );

    let bridge = Arc::new(MockOsTextBridge::new(Some(OsSelection {
        text: "Teh note.".to_owned(),
        anchor: None,
        app_name: Some("Editor".to_owned()),
    })));
    let mut session = Session::new();
    session.set_os_bridge(bridge as Arc<dyn OsTextBridge>);

    let listener = MockHotkeyListener::triggered_once();
    let res = run_hotkey_overlay_once(&listener, &binding, &mut session).expect("hotkey run");
    assert_eq!(res["triggered"], true);
    assert_eq!(res["hotkey"], "Ctrl+Shift+G");
    assert_eq!(res["overlay"]["text"], "Teh note.");

    let idle = run_hotkey_overlay_once(&listener, &binding, &mut session).expect("second idle");
    assert_eq!(idle["triggered"], false);

    // Platform listener returns a clean error without panicking in headless CI.
    let platform = PlatformHotkeyListener;
    let _ = platform.listener_name();
}

#[cfg(feature = "onnx")]
#[test]
fn rten_text_model_runner_verifies_sha256_loads_onnx_and_executes_inference() {
    use std::fmt::Write as _;
    use std::sync::Arc;

    use sha2::{Digest, Sha256};

    use crate::RtenTextModelRunner;

    fn write_varint(buf: &mut Vec<u8>, mut val: u64) {
        loop {
            let mut byte = (val & 0x7f) as u8;
            val >>= 7;
            if val != 0 {
                byte |= 0x80;
            }
            buf.push(byte);
            if val == 0 {
                break;
            }
        }
    }

    fn write_field_bytes(buf: &mut Vec<u8>, field: u64, payload: &[u8]) {
        write_varint(buf, (field << 3) | 2);
        write_varint(buf, payload.len() as u64);
        buf.extend_from_slice(payload);
    }

    fn write_field_varint(buf: &mut Vec<u8>, field: u64, val: u64) {
        write_varint(buf, field << 3);
        write_varint(buf, val);
    }

    fn encode_value_info(name: &str) -> Vec<u8> {
        let mut tensor_type = Vec::new();
        write_field_varint(&mut tensor_type, 1, 1); // FLOAT
        let mut type_proto = Vec::new();
        write_field_bytes(&mut type_proto, 1, &tensor_type);
        let mut vi = Vec::new();
        write_field_bytes(&mut vi, 1, name.as_bytes());
        write_field_bytes(&mut vi, 2, &type_proto);
        vi
    }

    fn encode_minimal_identity_onnx() -> Vec<u8> {
        let mut node = Vec::new();
        write_field_bytes(&mut node, 1, b"x");
        write_field_bytes(&mut node, 2, b"y");
        write_field_bytes(&mut node, 4, b"Identity");

        let mut graph = Vec::new();
        write_field_bytes(&mut graph, 1, &node);
        write_field_bytes(&mut graph, 11, &encode_value_info("x"));
        write_field_bytes(&mut graph, 12, &encode_value_info("y"));

        let mut opset = Vec::new();
        write_field_varint(&mut opset, 2, 17);

        let mut model = Vec::new();
        write_field_varint(&mut model, 1, 8); // ir_version = 8
        write_field_bytes(&mut model, 7, &graph);
        write_field_bytes(&mut model, 8, &opset);
        model
    }

    let base = std::env::temp_dir().join(format!("gc-rten-onnx-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("temp dir");
    let onnx_path = base.join("micro-identity.onnx");
    let onnx_bytes = encode_minimal_identity_onnx();
    std::fs::write(&onnx_path, &onnx_bytes).expect("write onnx");

    let mut hex_sha = String::with_capacity(64);
    for b in Sha256::digest(&onnx_bytes) {
        let _ = write!(hex_sha, "{b:02x}");
    }

    let runner = Arc::new(
        RtenTextModelRunner::new("grammar-rten-micro", "GrammarCraft RTen Micro")
            .expect("valid runner"),
    );
    let mut session = Session::new();
    session
        .register_local_runner(runner, onnx_path.clone(), Some(hex_sha))
        .expect("register rten runner");

    run(
        &mut session,
        "doc.set_text",
        json!({ "text": "We shipped in order to learn." }),
    )
    .expect("set text");

    let res = run(&mut session, "ai.rewrite", json!({})).expect("rten inference");
    assert_eq!(res["proposal"]["proposed"], "We shipped to learn.");
    assert_eq!(
        res["proposal"]["provider_label"],
        "local-engine:rten/grammar-rten-micro"
    );
    let info = session.loaded_local_model_info().expect("loaded info");
    assert_eq!(info.bytes, onnx_bytes.len() as u64);

    // Tampered ONNX weights must be refused by SHA-256 verification before rten::Model::load_file.
    std::fs::write(&onnx_path, b"corrupted-onnx-bytes").expect("tamper onnx");
    let _ = session.unload_local_model();
    let err = run(&mut session, "ai.rewrite", json!({})).expect_err("tampered onnx must fail");
    assert!(err.to_string().contains("SHA-256 mismatch"));

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn docx_preserves_heading_runs_and_headers_through_review_undo_redo_and_save() {
    use craft_wordmodel::{CharProps, Paragraph, PartKind, StoryRef, para_block};

    let base = std::env::temp_dir().join(format!("gc-engine-rich-docx-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("create temp dir");
    let src_path = base.join("rich-input.docx");
    let dst_path = base.join("rich-output.docx");

    let mut word_doc = craft_wordmodel::Document::new();
    let heading = Paragraph::with_text(
        "Project Overview",
        CharProps {
            bold: Some(true),
            ..Default::default()
        },
    )
    .styled("Heading1");

    let mut body_para = Paragraph::new();
    body_para.push_text("This report ships ", &CharProps::default());
    body_para.push_text(
        "critical",
        &CharProps {
            bold: Some(true),
            ..Default::default()
        },
    );
    body_para.push_text(" updates ", &CharProps::default());
    body_para.push_text(
        "in order to",
        &CharProps {
            italic: Some(true),
            ..Default::default()
        },
    );
    body_para.push_text(" finish.", &CharProps::default());

    let mut third_para = Paragraph::new();
    third_para.push_text("Please ship ", &CharProps::default());
    third_para.push_text(
        "at this point in time",
        &CharProps {
            bold: Some(true),
            ..Default::default()
        },
    );
    third_para.push_text(".", &CharProps::default());

    word_doc.body = vec![
        para_block(heading),
        para_block(body_para),
        para_block(third_para),
    ];

    let header_id = word_doc.add_part(
        PartKind::Header,
        vec![para_block(Paragraph::with_text(
            "ACME Header",
            CharProps::default(),
        ))],
    );
    let footer_id = word_doc.add_part(
        PartKind::Footer,
        vec![para_block(Paragraph::with_text(
            "Confidential Footer",
            CharProps::default(),
        ))],
    );
    word_doc.last_section.headers.default = Some(header_id);
    word_doc.last_section.footers.default = Some(footer_id);

    let raw_in = craft_docx::write(&word_doc).expect("write fixture docx");
    std::fs::write(&src_path, raw_in).expect("persist fixture docx");

    let mut session = Session::new();
    let opened = run(
        &mut session,
        "doc.open",
        json!({ "path": src_path.to_string_lossy() }),
    )
    .expect("open rich docx");
    assert_eq!(opened["format"], "docx");
    assert!(session.rich_docx().is_some());

    // Apply single span fix (`in order to` -> `to`) inside an italic run via review.apply.
    let scan = run(&mut session, "review.check", json!({})).expect("check rich docx");
    let wordy_id = scan["issues"]
        .as_array()
        .expect("issues array")
        .iter()
        .find(|issue| {
            issue["rule_id"] == "clarity.redundancy"
                && issue["replacements"]
                    .as_array()
                    .is_some_and(|reps| reps.iter().any(|r| r["text"] == "to"))
        })
        .and_then(|issue| issue["id"].as_u64())
        .expect("expected clarity.redundancy issue on `in order to`");

    run(
        &mut session,
        "review.apply",
        json!({ "issue_id": wordy_id, "replacement_index": 0 }),
    )
    .expect("apply single issue");
    assert_eq!(
        session.doc().text(),
        "Project Overview\nThis report ships critical updates to finish.\nPlease ship at this point in time."
    );

    // Undo and redo must keep `rich_docx` synchronized.
    run(&mut session, "history.undo", json!({})).expect("undo");
    assert_eq!(
        session.doc().text(),
        "Project Overview\nThis report ships critical updates in order to finish.\nPlease ship at this point in time."
    );
    assert_eq!(
        session
            .rich_docx()
            .expect("rich docx after undo")
            .plain_text(StoryRef::Body),
        session.doc().text()
    );

    run(&mut session, "history.redo", json!({})).expect("redo");
    assert_eq!(
        session.doc().text(),
        "Project Overview\nThis report ships critical updates to finish.\nPlease ship at this point in time."
    );

    // Also apply remaining clarity issue (`at this point in time` -> `now`) via review.apply_all.
    let applied_all = run(&mut session, "review.apply_all", json!({})).expect("apply all");
    assert_eq!(applied_all["applied_count"], 1);
    assert_eq!(
        session.doc().text(),
        "Project Overview\nThis report ships critical updates to finish.\nPlease ship now."
    );

    run(
        &mut session,
        "doc.save",
        json!({ "path": dst_path.to_string_lossy() }),
    )
    .expect("save updated rich docx");

    let saved_bytes = std::fs::read(&dst_path).expect("read saved docx bytes");
    let reloaded = craft_docx::read(&saved_bytes).expect("parse saved docx");
    assert_eq!(
        reloaded.plain_text(StoryRef::Body),
        "Project Overview\nThis report ships critical updates to finish.\nPlease ship now."
    );

    let paths = reloaded.para_paths(StoryRef::Body);
    assert_eq!(paths.len(), 3);
    let p0 = reloaded.para(StoryRef::Body, &paths[0]).expect("para 0");
    assert_eq!(p0.props.style.as_deref(), Some("Heading1"));
    assert_eq!(p0.runs[0].props.bold, Some(true));

    let p1 = reloaded.para(StoryRef::Body, &paths[1]).expect("para 1");
    let p1_text = p1.plain_text();
    assert!(
        p1.run_ranges().any(
            |(range, props)| p1_text.get(range) == Some("critical") && props.bold == Some(true)
        ),
        "untouched bold run `critical` must stay bold"
    );
    assert!(
        p1.run_ranges()
            .any(|(range, props)| p1_text.get(range) == Some("to") && props.italic == Some(true)),
        "replacement `to` inside italic run must inherit italic formatting"
    );

    let p2 = reloaded.para(StoryRef::Body, &paths[2]).expect("para 2");
    let p2_text = p2.plain_text();
    assert!(
        p2.run_ranges()
            .any(|(range, props)| p2_text.get(range) == Some("now") && props.bold == Some(true)),
        "replacement `now` via apply_all must inherit bold formatting"
    );

    let hdr_id = reloaded
        .last_section
        .headers
        .default
        .expect("preserved default header id");
    let hdr = reloaded.parts.get(&hdr_id).expect("preserved header part");
    assert_eq!(reloaded.plain_text(StoryRef::Part(hdr_id)), "ACME Header");
    assert!(!hdr.blocks.is_empty());

    let ftr_id = reloaded
        .last_section
        .footers
        .default
        .expect("preserved default footer part");
    assert_eq!(
        reloaded.plain_text(StoryRef::Part(ftr_id)),
        "Confidential Footer"
    );

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn docx_set_text_and_clear_preserve_or_reset_rich_formatting() {
    use craft_wordmodel::{CharProps, Paragraph, PartKind, StoryRef, para_block};

    let base = std::env::temp_dir().join(format!("gc-engine-rich-settext-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("create temp dir");
    let src_path = base.join("in.docx");
    let out_path = base.join("out.docx");
    let txt_path = base.join("plain.txt");

    let mut word_doc = craft_wordmodel::Document::new();
    let heading = Paragraph::with_text("Title", CharProps::default()).styled("Heading1");
    let mut middle = Paragraph::new();
    middle.push_text("Keep ", &CharProps::default());
    middle.push_text(
        "bold",
        &CharProps {
            bold: Some(true),
            ..Default::default()
        },
    );
    middle.push_text(" word old.", &CharProps::default());
    let tail = Paragraph::with_text(
        "Closing italic line.",
        CharProps {
            italic: Some(true),
            ..Default::default()
        },
    );
    word_doc.body = vec![para_block(heading), para_block(middle), para_block(tail)];
    let hdr_id = word_doc.add_part(
        PartKind::Header,
        vec![para_block(Paragraph::with_text(
            "Doc Header",
            CharProps::default(),
        ))],
    );
    word_doc.last_section.headers.default = Some(hdr_id);

    std::fs::write(
        &src_path,
        craft_docx::write(&word_doc).expect("write in.docx"),
    )
    .expect("save fixture");
    std::fs::write(&txt_path, "Plain text note.").expect("write plain txt");

    let mut session = Session::new();
    run(
        &mut session,
        "doc.open",
        json!({ "path": src_path.to_string_lossy() }),
    )
    .expect("open docx");

    // Edit middle paragraph + insert a new middle paragraph via `doc.set_text`.
    run(
        &mut session,
        "doc.set_text",
        json!({ "text": "Title\nKeep bold word updated.\nAdded line.\nClosing italic line." }),
    )
    .expect("set_text on rich docx");

    run(
        &mut session,
        "doc.save",
        json!({ "path": out_path.to_string_lossy() }),
    )
    .expect("save after set_text");

    let reloaded = craft_docx::read(&std::fs::read(&out_path).expect("read out.docx"))
        .expect("parse out.docx");
    let paths = reloaded.para_paths(StoryRef::Body);
    assert_eq!(paths.len(), 4);
    assert_eq!(
        reloaded
            .para(StoryRef::Body, &paths[0])
            .expect("p0")
            .props
            .style
            .as_deref(),
        Some("Heading1")
    );
    let p1 = reloaded.para(StoryRef::Body, &paths[1]).expect("p1");
    let p1_text = p1.plain_text();
    assert!(
        p1.run_ranges()
            .any(|(range, props)| p1_text.get(range) == Some("bold") && props.bold == Some(true)),
        "untouched `bold` run in modified paragraph must remain bold"
    );
    assert_eq!(
        reloaded.para(StoryRef::Body, &paths[3]).expect("p3").runs[0]
            .props
            .italic,
        Some(true)
    );
    let out_hdr = reloaded
        .last_section
        .headers
        .default
        .expect("header survives set_text");
    assert_eq!(reloaded.plain_text(StoryRef::Part(out_hdr)), "Doc Header");

    // `doc.clear` clears `rich_docx`, and `history.undo` restores it.
    run(&mut session, "doc.clear", json!({})).expect("clear");
    assert!(session.rich_docx().is_none());
    run(&mut session, "history.undo", json!({})).expect("undo clear");
    assert!(session.rich_docx().is_some());

    // Opening a plain text document clears stale `rich_docx`.
    run(
        &mut session,
        "doc.open",
        json!({ "path": txt_path.to_string_lossy() }),
    )
    .expect("open plain txt");
    assert!(session.rich_docx().is_none());

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn onnx_manifest_validates_spdx_consent_sha256_and_executes_installed_model() {
    use std::fmt::Write as _;
    use std::sync::Arc;

    use sha2::{Digest, Sha256};

    use crate::{MockModelTransport, OnnxModelManifest, OnnxModelSpec};

    fn write_varint(buf: &mut Vec<u8>, mut val: u64) {
        loop {
            let mut byte = (val & 0x7f) as u8;
            val >>= 7;
            if val != 0 {
                byte |= 0x80;
            }
            buf.push(byte);
            if val == 0 {
                break;
            }
        }
    }

    fn write_field_bytes(buf: &mut Vec<u8>, field: u64, payload: &[u8]) {
        write_varint(buf, (field << 3) | 2);
        write_varint(buf, payload.len() as u64);
        buf.extend_from_slice(payload);
    }

    fn write_field_varint(buf: &mut Vec<u8>, field: u64, val: u64) {
        write_varint(buf, field << 3);
        write_varint(buf, val);
    }

    fn encode_value_info(name: &str) -> Vec<u8> {
        let mut tensor_type = Vec::new();
        write_field_varint(&mut tensor_type, 1, 1);
        let mut type_proto = Vec::new();
        write_field_bytes(&mut type_proto, 1, &tensor_type);
        let mut vi = Vec::new();
        write_field_bytes(&mut vi, 1, name.as_bytes());
        write_field_bytes(&mut vi, 2, &type_proto);
        vi
    }

    fn encode_minimal_identity_onnx() -> Vec<u8> {
        let mut node = Vec::new();
        write_field_bytes(&mut node, 1, b"x");
        write_field_bytes(&mut node, 2, b"y");
        write_field_bytes(&mut node, 4, b"Identity");

        let mut graph = Vec::new();
        write_field_bytes(&mut graph, 1, &node);
        write_field_bytes(&mut graph, 11, &encode_value_info("x"));
        write_field_bytes(&mut graph, 12, &encode_value_info("y"));

        let mut opset = Vec::new();
        write_field_varint(&mut opset, 2, 17);

        let mut model = Vec::new();
        write_field_varint(&mut model, 1, 8);
        write_field_bytes(&mut model, 7, &graph);
        write_field_bytes(&mut model, 8, &opset);
        model
    }

    let onnx_bytes = encode_minimal_identity_onnx();
    let mut hex_sha = String::with_capacity(64);
    for b in Sha256::digest(&onnx_bytes) {
        let _ = write!(hex_sha, "{b:02x}");
    }

    // Reject non-permissive SPDX licenses.
    for bad_license in [
        "GPL-3.0",
        "LGPL-2.1",
        "AGPL-3.0",
        "CC-BY-NC-4.0",
        "Proprietary",
    ] {
        let bad_spec = OnnxModelSpec {
            id: "bad-model".to_owned(),
            label: "Bad".to_owned(),
            task: "text.complete".to_owned(),
            version: "0.1.0".to_owned(),
            spdx_license: bad_license.to_owned(),
            source_url: "https://example.org/model.onnx".to_owned(),
            sha256: hex_sha.clone(),
            size_bytes: onnx_bytes.len() as u64,
            filename: "bad.onnx".to_owned(),
            rten_compat: "0.28".to_owned(),
            bundle_files: Vec::new(),
            slot: None,
        };
        assert!(
            bad_spec.validate().is_err(),
            "license `{bad_license}` must be rejected"
        );
    }

    let base = std::env::temp_dir().join(format!("gc-onnx-manifest-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("create temp cache");

    let spec = OnnxModelSpec {
        id: "grammar-rten-test".to_owned(),
        label: "GrammarCraft Test ONNX".to_owned(),
        task: "text.complete".to_owned(),
        version: "0.1.0".to_owned(),
        spdx_license: "Apache-2.0".to_owned(),
        source_url: "https://models.storytold.org/test/micro.onnx".to_owned(),
        sha256: hex_sha.clone(),
        size_bytes: onnx_bytes.len() as u64,
        filename: "micro.onnx".to_owned(),
        rten_compat: "0.28".to_owned(),
        bundle_files: Vec::new(),
        slot: None,
    };
    let manifest = OnnxModelManifest {
        schema_version: 1,
        models: vec![spec.clone()],
    };

    let transport = Arc::new(MockModelTransport::new());
    let mut session = Session::new();
    session.set_model_cache_dir(base.clone());
    session
        .set_onnx_manifest(manifest)
        .expect("valid permissive manifest");
    session.set_model_transport(Arc::clone(&transport) as Arc<dyn crate::ModelTransport>);

    // `ai.models` reports uninstalled status without hitting network.
    let listed = run(&mut session, "ai.models", json!({})).expect("list models");
    assert_eq!(listed["count"], 1);
    assert_eq!(listed["models"][0]["installed"], false);
    assert_eq!(listed["models"][0]["verified"], false);
    assert_eq!(transport.fetch_count(), 0);

    // Zero-network default: `ai.installModel` must fail closed before AI consent is granted.
    let denied = run(
        &mut session,
        "ai.installModel",
        json!({ "model_id": "grammar-rten-test" }),
    )
    .expect_err("install without consent must be refused");
    assert!(matches!(denied, CmdError::Disabled(_)));
    assert_eq!(transport.fetch_count(), 0);

    // Grant consent, then supply tampered bytes -> must fail SHA-256 and leave no poisoned cache file.
    run(&mut session, "ai.consent", json!({ "granted": true })).expect("grant consent");
    let mut tampered = onnx_bytes.clone();
    tampered[0] ^= 0xff;
    transport.insert_bytes("grammar-rten-test", tampered);
    let err = run(
        &mut session,
        "ai.installModel",
        json!({ "model_id": "grammar-rten-test" }),
    )
    .expect_err("tampered payload must fail SHA-256");
    assert!(err.to_string().contains("SHA-256 mismatch"));
    assert!(!base.join("micro.onnx").exists());
    assert_eq!(
        std::fs::read_dir(&base).expect("read dir").count(),
        0,
        "no leftover .part or poisoned cache file allowed"
    );

    // Supply valid ONNX bytes -> installs, verifies SHA-256, registers `rten`, and executes `ai.rewrite`.
    transport.insert_bytes("grammar-rten-test", onnx_bytes.clone());
    let installed = run(
        &mut session,
        "ai.installModel",
        json!({ "model_id": "grammar-rten-test" }),
    )
    .expect("install valid onnx");
    assert_eq!(installed["installed"], true);
    assert_eq!(installed["model"]["cached"], false);
    assert_eq!(installed["model"]["engine"], "rten");
    assert_eq!(transport.fetch_count(), 2);

    run(
        &mut session,
        "doc.set_text",
        json!({ "text": "We shipped in order to learn." }),
    )
    .expect("set text");
    #[cfg(feature = "onnx")]
    {
        let rewrite = run(&mut session, "ai.rewrite", json!({})).expect("execute installed onnx");
        assert_eq!(rewrite["proposal"]["proposed"], "We shipped to learn.");
        assert_eq!(
            rewrite["proposal"]["provider_label"],
            "local-engine:rten/grammar-rten-test"
        );
    }
    #[cfg(not(feature = "onnx"))]
    {
        let err = run(&mut session, "ai.rewrite", json!({}))
            .expect_err("rten execution must report disabled lightweight build");
        assert!(err.to_string().contains("lightweight build"));
    }

    // Second install hits verified cache without invoking transport again.
    let cached = run(
        &mut session,
        "ai.installModel",
        json!({ "model_id": "grammar-rten-test" }),
    )
    .expect("install from verified cache");
    assert_eq!(cached["model"]["cached"], true);
    assert_eq!(transport.fetch_count(), 2);

    let after_list = run(&mut session, "ai.models", json!({})).expect("list after install");
    assert_eq!(after_list["models"][0]["installed"], true);
    assert_eq!(after_list["models"][0]["verified"], true);
    assert_eq!(after_list["models"][0]["active"], true);

    let _ = std::fs::remove_dir_all(&base);
}

fn test_sha256_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;

    use sha2::{Digest, Sha256};

    let mut out = String::with_capacity(64);
    for b in Sha256::digest(bytes) {
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn build_test_specialist_bundle_spec(
    meta_bytes: &[u8],
    vocab_bytes: &[u8],
    onnx_bytes: &[u8],
) -> crate::OnnxModelSpec {
    use crate::OnnxModelSpec;
    use crate::ai::OnnxBundleFile;

    let onnx_sha = test_sha256_hex(onnx_bytes);
    OnnxModelSpec {
        id: "gector-pt-br-bundle-test".to_owned(),
        label: "GrammarCraft Test Specialist Bundle".to_owned(),
        task: "text.complete".to_owned(),
        version: "0.4.0".to_owned(),
        spdx_license: "MIT".to_owned(),
        source_url: "https://models.storytold.org/test/bundle/model-int8.onnx".to_owned(),
        sha256: onnx_sha.clone(),
        size_bytes: onnx_bytes.len() as u64,
        filename: "model-int8.onnx".to_owned(),
        rten_compat: "0.28".to_owned(),
        bundle_files: vec![
            OnnxBundleFile {
                filename: "gector_meta.json".to_owned(),
                url: "https://models.storytold.org/test/bundle/gector_meta.json".to_owned(),
                sha256: test_sha256_hex(meta_bytes),
                size_bytes: meta_bytes.len() as u64,
            },
            OnnxBundleFile {
                filename: "vocab.txt".to_owned(),
                url: "https://models.storytold.org/test/bundle/vocab.txt".to_owned(),
                sha256: test_sha256_hex(vocab_bytes),
                size_bytes: vocab_bytes.len() as u64,
            },
            OnnxBundleFile {
                filename: "model-int8.onnx".to_owned(),
                url: "https://models.storytold.org/test/bundle/model-int8.onnx".to_owned(),
                sha256: onnx_sha,
                size_bytes: onnx_bytes.len() as u64,
            },
        ],
        slot: Some("active-pt-br".to_owned()),
    }
}

fn assert_bundle_installed_on_disk(
    base: &std::path::Path,
    meta_bytes: &[u8],
    vocab_bytes: &[u8],
    onnx_bytes: &[u8],
) {
    let bundle_dir = base.join("gector-pt-br-bundle-test");
    assert_eq!(
        std::fs::read(bundle_dir.join("gector_meta.json")).expect("read meta"),
        meta_bytes
    );
    assert_eq!(
        std::fs::read(bundle_dir.join("vocab.txt")).expect("read vocab"),
        vocab_bytes
    );
    assert_eq!(
        std::fs::read(bundle_dir.join("model-int8.onnx")).expect("read onnx"),
        onnx_bytes
    );

    let slot_dir = base.join("active-pt-br");
    assert!(slot_dir.join("gector_meta.json").is_file());
    assert!(slot_dir.join("vocab.txt").is_file());
    assert!(slot_dir.join("model-int8.onnx").is_file());
    #[cfg(unix)]
    assert!(
        std::fs::symlink_metadata(&slot_dir)
            .expect("slot symlink metadata")
            .file_type()
            .is_symlink()
    );
}

#[test]
fn onnx_multi_file_specialist_bundle_install_verifies_consent_sha256_cache_and_slot() {
    use std::sync::Arc;

    use crate::{MockModelTransport, OnnxModelManifest};

    let meta_bytes = br#"{"model":"gector-pt-br-test","keep_index":0}"#.to_vec();
    let vocab_bytes = b"[PAD]\n[UNK]\n$KEEP\n".to_vec();
    let onnx_bytes = b"fake-int8-onnx-weights-payload-for-bundle-test".to_vec();

    let base = std::env::temp_dir().join(format!("gc-onnx-bundle-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("create temp models root");

    let manifest = OnnxModelManifest {
        schema_version: 1,
        models: vec![build_test_specialist_bundle_spec(
            &meta_bytes,
            &vocab_bytes,
            &onnx_bytes,
        )],
    };

    let transport = Arc::new(MockModelTransport::new());
    let mut session = Session::new();
    session.set_model_cache_dir(base.clone());
    session
        .set_onnx_manifest(manifest)
        .expect("valid multi-file bundle manifest");
    session.set_model_transport(Arc::clone(&transport) as Arc<dyn crate::ModelTransport>);

    // Listed as uninstalled with zero network activity.
    let listed = run(&mut session, "ai.models", json!({})).expect("list models");
    assert_eq!(listed["count"], 1);
    assert_eq!(listed["models"][0]["installed"], false);
    assert_eq!(listed["models"][0]["verified"], false);
    assert_eq!(transport.fetch_count(), 0);

    // Zero-network default: refused before AI consent.
    let denied = run(
        &mut session,
        "ai.installModel",
        json!({ "model_id": "gector-pt-br-bundle-test" }),
    )
    .expect_err("bundle install without consent must be refused");
    assert!(matches!(denied, CmdError::Disabled(_)));
    assert_eq!(transport.fetch_count(), 0);

    // Grant consent, tamper with the third file -> must fail SHA-256, leave no files or slot.
    run(&mut session, "ai.consent", json!({ "granted": true })).expect("grant consent");
    transport.insert_bundle_file_bytes(
        "gector-pt-br-bundle-test",
        "gector_meta.json",
        meta_bytes.clone(),
    );
    transport.insert_bundle_file_bytes(
        "gector-pt-br-bundle-test",
        "vocab.txt",
        vocab_bytes.clone(),
    );
    let mut tampered_onnx = onnx_bytes.clone();
    tampered_onnx[0] ^= 0xff;
    transport.insert_bundle_file_bytes(
        "gector-pt-br-bundle-test",
        "model-int8.onnx",
        tampered_onnx,
    );

    let err = run(
        &mut session,
        "ai.installModel",
        json!({ "model_id": "gector-pt-br-bundle-test" }),
    )
    .expect_err("tampered bundle file must fail SHA-256");
    assert!(err.to_string().contains("SHA-256 mismatch"));
    assert!(!base.join("active-pt-br").exists());
    assert!(
        !base.join("gector-pt-br-bundle-test").exists(),
        "failed bundle install must not leave poisoned files or directories"
    );
    assert_eq!(transport.fetch_count(), 3);

    // Supply valid bytes for all 3 files -> installs atomically and activates `active-pt-br`.
    transport.insert_bundle_file_bytes(
        "gector-pt-br-bundle-test",
        "model-int8.onnx",
        onnx_bytes.clone(),
    );
    let installed = run(
        &mut session,
        "ai.installModel",
        json!({ "model_id": "gector-pt-br-bundle-test" }),
    )
    .expect("install valid 3-file specialist bundle");
    assert_eq!(installed["installed"], true);
    assert_eq!(installed["model"]["verified"], true);
    assert_eq!(installed["model"]["cached"], false);
    assert_eq!(installed["model"]["slot"], "active-pt-br");
    assert_eq!(
        installed["model"]["installed_files"],
        json!(["gector_meta.json", "vocab.txt", "model-int8.onnx"])
    );
    assert_eq!(transport.fetch_count(), 6);
    assert_bundle_installed_on_disk(&base, &meta_bytes, &vocab_bytes, &onnx_bytes);

    // Second install hits verified cache with zero additional fetches.
    let cached = run(
        &mut session,
        "ai.installModel",
        json!({ "model_id": "gector-pt-br-bundle-test" }),
    )
    .expect("second install uses verified bundle cache");
    assert_eq!(cached["model"]["cached"], true);
    assert_eq!(cached["model"]["verified"], true);
    assert_eq!(cached["model"]["slot"], "active-pt-br");
    assert_eq!(transport.fetch_count(), 6);

    let after_list = run(&mut session, "ai.models", json!({})).expect("list after bundle install");
    assert_eq!(after_list["models"][0]["installed"], true);
    assert_eq!(after_list["models"][0]["verified"], true);
    assert_eq!(after_list["models"][0]["active"], true);

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn style_preset_and_export_import_validate_bounds_confinement_and_undo() {
    let mut session = Session::new();
    run(
        &mut session,
        "doc.set_text",
        json!({ "text": "We utilize json prior to review." }),
    )
    .expect("set text");

    for (preset, min_rules) in [
        ("academic", 6),
        ("marketing", 5),
        ("concise", 6),
        ("technical", 6),
    ] {
        let res =
            run(&mut session, "style.preset", json!({ "preset": preset })).expect("apply preset");
        assert_eq!(res["preset"], preset);
        assert!(
            res["count"].as_u64().is_some_and(|n| n >= min_rules),
            "preset {preset} rule count"
        );
    }

    let report =
        run(&mut session, "review.check", json!({})).expect("review with technical preset");
    assert!(
        report["issues"]
            .as_array()
            .is_some_and(|arr| arr.iter().any(|i| i["category"] == "style_guide")),
        "technical preset must flag style issues"
    );

    let bad_preset = run(&mut session, "style.preset", json!({ "preset": "bogus" }))
        .expect_err("invalid preset must fail");
    assert!(matches!(bad_preset, CmdError::Params(_)));
    assert_eq!(session.style_guide().len(), 6);

    let exported = run(&mut session, "style.export", json!({})).expect("export in-memory JSON");
    let exported_json = exported["json"].as_str().expect("json string").to_owned();
    assert_eq!(exported["count"], 6);
    assert!(exported["bytes"].as_u64().is_some_and(|b| b > 0));

    // Malformed, oversized, duplicate-ID, and ambiguous imports fail with Params.
    assert!(matches!(
        run(&mut session, "style.import", json!({ "json": "" })),
        Err(CmdError::Params(_))
    ));
    assert!(matches!(
        run(&mut session, "style.import", json!({ "json": "{bad" })),
        Err(CmdError::Params(_))
    ));
    assert!(matches!(
        run(
            &mut session,
            "style.import",
            json!({ "json": r#"{"version":99,"rules":[]}"# })
        ),
        Err(CmdError::Params(_))
    ));
    let oversized = "x".repeat(2 * 1024 * 1024 + 1);
    assert!(matches!(
        run(&mut session, "style.import", json!({ "json": oversized })),
        Err(CmdError::Params(_))
    ));
    let duplicate_json = r#"{"version":1,"rules":[{"id":"dup","kind":{"type":"preferred_term","discouraged":"utilize","preferred":"use","rationale":"a"}},{"id":"dup","kind":{"type":"preferred_term","discouraged":"prior to","preferred":"before","rationale":"b"}}]}"#;
    assert!(matches!(
        run(
            &mut session,
            "style.import",
            json!({ "json": duplicate_json })
        ),
        Err(CmdError::Params(_))
    ));
    assert!(matches!(
        run(
            &mut session,
            "style.import",
            json!({ "path": "a.json", "json": exported_json })
        ),
        Err(CmdError::Params(_))
    ));

    // File export/import enforces AutomationRoots and supports undo.
    let base = std::env::temp_dir().join(format!("gc-style-io-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let read_dir = base.join("read");
    let write_dir = base.join("write");
    let outside_dir = base.join("outside");
    std::fs::create_dir_all(&read_dir).expect("read dir");
    std::fs::create_dir_all(&write_dir).expect("write dir");
    std::fs::create_dir_all(&outside_dir).expect("outside dir");
    let roots = AutomationRoots::new(Some(&read_dir), Some(&write_dir))
        .expect("roots")
        .expect("some");

    file_access::confine(Some(&roots), || {
        let outside_file = outside_dir.join("guide.json");
        assert!(matches!(
            run(
                &mut session,
                "style.export",
                json!({ "path": outside_file.to_string_lossy() })
            ),
            Err(CmdError::Failed(_))
        ));

        let exported_file = write_dir.join("guide.json");
        let file_res = run(
            &mut session,
            "style.export",
            json!({ "path": exported_file.to_string_lossy() }),
        )
        .expect("confined export succeeds");
        assert_eq!(file_res["count"], 6);

        let readable_file = read_dir.join("guide.json");
        std::fs::copy(&exported_file, &readable_file).expect("copy to read root");
        std::fs::copy(&exported_file, &outside_file).expect("copy to outside");

        run(&mut session, "style.preset", json!({ "preset": "concise" }))
            .expect("switch to concise");
        let imported = run(
            &mut session,
            "style.import",
            json!({ "path": readable_file.to_string_lossy() }),
        )
        .expect("confined import succeeds");
        assert_eq!(imported["imported"], 6);
        assert_eq!(imported["source"], "path");
        assert_eq!(session.style_guide().len(), 6);

        assert!(matches!(
            run(
                &mut session,
                "style.import",
                json!({ "path": outside_file.to_string_lossy() })
            ),
            Err(CmdError::Failed(_))
        ));
    });

    run(
        &mut session,
        "style.import",
        json!({ "json": r#"{"version":1,"rules":[]}"# }),
    )
    .expect("import empty guide");
    assert_eq!(session.style_guide().len(), 0);
    run(&mut session, "history.undo", json!({})).expect("undo import");
    assert_eq!(session.style_guide().len(), 6);

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn local_offline_translator_expands_workplace_clauses_lexicon_and_preserves_cloud_fallback() {
    use crate::translate::LocalOfflineTranslator;

    // Workplace exact PHRASEBOOK matches across PT-BR, EN, and ES.
    let (src, out) = LocalOfflineTranslator::translate("O prazo é amanhã.", None, "en")
        .expect("PT workplace phrase");
    assert_eq!(src, "pt");
    assert_eq!(out, "The deadline is tomorrow.");

    let (src, out) = LocalOfflineTranslator::translate("Vamos começar a reunião.", None, "es")
        .expect("PT->ES phrase");
    assert_eq!(src, "pt");
    assert_eq!(out, "Empecemos la reunión.");

    let (src, out) =
        LocalOfflineTranslator::translate("Please review the document.", Some("en"), "pt-BR")
            .expect("EN->PT phrase");
    assert_eq!(src, "en");
    assert_eq!(out, "Por favor, revise o documento.");

    // Multi-segment clause + WORD_LEXICON fallback preserving punctuation, proper nouns, and case.
    let (src, out) =
        LocalOfflineTranslator::translate("Bom trabalho com o novo relatório!", None, "en")
            .expect("clause + lexicon fallback");
    assert_eq!(src, "pt");
    assert_eq!(out, "Good job with the new report!");

    let (_, out) = LocalOfflineTranslator::translate(
        "Precisamos atualizar o arquivo com Lucas.",
        Some("pt"),
        "en",
    )
    .expect("lexicon preserves proper name");
    assert_eq!(out, "We need update the file with Lucas.");

    let (src, out) =
        LocalOfflineTranslator::translate("Can we schedule a meeting today?", None, "es")
            .expect("EN->ES clause + word");
    assert_eq!(src, "en");
    assert_eq!(out, "¿Podemos programar una reunión hoy?");

    let (_, out) =
        LocalOfflineTranslator::translate("URGENTE", Some("pt"), "en").expect("ALL CAPS");
    assert_eq!(out, "URGENT");

    // Uncached sentences with low lexicon coverage stay None for consent-gated cloud fallback.
    assert!(
        LocalOfflineTranslator::translate(
            "A modularidade garante manutenção previsível.",
            None,
            "en"
        )
        .is_none()
    );
}

#[test]
fn wordcraft_control_bridge_authenticates_captures_replaces_and_handles_errors() {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    use crate::{AnchorRect, WordCraftControlBridge};

    #[derive(Clone, Copy)]
    enum MockReplyMode {
        DocInspectSelection,
        EditCopyFallback,
        RejectAuth,
    }

    fn spawn_mock_control(
        token: &'static str,
        mode: MockReplyMode,
    ) -> (
        u16,
        std::sync::Arc<std::sync::Mutex<Vec<Value>>>,
        std::thread::JoinHandle<()>,
    ) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind loopback");
        let port = listener.local_addr().expect("local addr").port();
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen_clone = std::sync::Arc::clone(&seen);

        let handle = std::thread::spawn(move || {
            let Ok((stream, _)) = listener.accept() else {
                return;
            };
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(2)));
            let mut reader = BufReader::new(stream.try_clone().expect("clone stream"));
            let mut writer = stream;
            let mut authed = false;
            loop {
                let mut line = String::new();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
                let req: Value = serde_json::from_str(line.trim()).expect("valid JSON line");
                seen_clone.lock().expect("lock").push(req.clone());
                let id = req["id"].as_u64().unwrap_or(1);
                let method = req["method"].as_str().unwrap_or("");
                let reply = if !authed {
                    if method == "auth"
                        && req["params"]["token"].as_str() == Some(token)
                        && !matches!(mode, MockReplyMode::RejectAuth)
                    {
                        authed = true;
                        json!({ "id": id, "ok": true, "result": { "authenticated": true } })
                    } else {
                        let out =
                            json!({ "id": id, "ok": false, "error": "authentication required" });
                        let _ = writeln!(writer, "{out}");
                        let _ = writer.flush();
                        break;
                    }
                } else {
                    match method {
                        "ui.inspect" => json!({
                            "id": id,
                            "ok": true,
                            "result": {
                                "caret": { "x": 120.5, "y": 240.0, "h": 18.0 },
                                "documents": [{ "id": 1 }]
                            }
                        }),
                        "document.inspect" => match mode {
                            MockReplyMode::DocInspectSelection => json!({
                                "id": id,
                                "ok": true,
                                "result": { "selection": { "text": "Selected text." } }
                            }),
                            _ => json!({
                                "id": id,
                                "ok": true,
                                "result": { "selection": { "text": "" } }
                            }),
                        },
                        "engine.execute" => {
                            let cmd = req["params"]["command"].as_str().unwrap_or("");
                            match cmd {
                                "edit.copy" => json!({
                                    "id": id,
                                    "ok": true,
                                    "result": { "text": "Copied fallback." }
                                }),
                                "text.insert" => json!({
                                    "id": id,
                                    "ok": true,
                                    "result": { "inserted": true }
                                }),
                                other => json!({
                                    "id": id,
                                    "ok": false,
                                    "error": format!("unexpected command {other}")
                                }),
                            }
                        }
                        other => json!({
                            "id": id,
                            "ok": false,
                            "error": format!("unexpected method {other}")
                        }),
                    }
                };
                let _ = writeln!(writer, "{reply}");
                let _ = writer.flush();
            }
        });

        (port, seen, handle)
    }

    // 1. Capture via ui.inspect + document.inspect.
    let (port, _, handle) = spawn_mock_control("deadbeef", MockReplyMode::DocInspectSelection);
    let bridge = WordCraftControlBridge::with_port(port, Some("deadbeef".to_owned()));
    let sel = bridge
        .capture_from_wordcraft()
        .expect("capture succeeds")
        .expect("selection present");
    assert_eq!(sel.text, "Selected text.");
    assert_eq!(sel.app_name.as_deref(), Some("WordCraft"));
    assert_eq!(
        sel.anchor,
        Some(AnchorRect {
            x: 120.5,
            y: 240.0,
            width: 1.0,
            height: 18.0,
        })
    );
    let _ = handle.join();

    // 2. Capture fallback via engine.execute edit.copy when document.inspect selection is empty.
    let (port, _, handle) = spawn_mock_control("deadbeef", MockReplyMode::EditCopyFallback);
    let bridge = WordCraftControlBridge::with_port(port, Some("deadbeef".to_owned()));
    let sel = bridge
        .capture_from_wordcraft()
        .expect("capture fallback succeeds")
        .expect("copied text present");
    assert_eq!(sel.text, "Copied fallback.");
    assert_eq!(sel.app_name.as_deref(), Some("WordCraft"));
    let _ = handle.join();

    // 3. Replace via engine.execute text.insert.
    let (port, seen, handle) = spawn_mock_control("deadbeef", MockReplyMode::DocInspectSelection);
    let bridge = WordCraftControlBridge::with_port(port, Some("deadbeef".to_owned()));
    bridge
        .replace_in_wordcraft("Replaced text.")
        .expect("replace succeeds");
    let _ = handle.join();
    let reqs = seen.lock().expect("lock");
    assert_eq!(reqs.len(), 2);
    assert_eq!(reqs[0]["method"], "auth");
    assert_eq!(reqs[1]["method"], "engine.execute");
    assert_eq!(reqs[1]["params"]["command"], "text.insert");
    assert_eq!(reqs[1]["params"]["params"]["text"], "Replaced text.");
    assert_eq!(reqs[1]["params"]["params"]["raw"], true);

    // 4. Wrong token fails cleanly.
    let (port, _, handle) = spawn_mock_control("deadbeef", MockReplyMode::RejectAuth);
    let bridge = WordCraftControlBridge::with_port(port, Some("wrong".to_owned()));
    let err = bridge
        .capture_from_wordcraft()
        .expect_err("wrong token must fail");
    assert!(err.contains("authentication required"), "{err}");
    let _ = handle.join();

    // 5. Unreachable port returns error cleanly.
    let closed_listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind temp");
    let dead_port = closed_listener.local_addr().expect("addr").port();
    drop(closed_listener);
    let dead_bridge = WordCraftControlBridge::with_port(dead_port, Some("deadbeef".to_owned()));
    assert!(dead_bridge.capture_from_wordcraft().is_err());
}

#[test]
fn offline_translator_handles_academic_phrases_and_lexicon() {
    use crate::translate::LocalOfflineTranslator;

    let (src_lang, translated) =
        LocalOfflineTranslator::translate("Para concluir, o resultado.", None, "en")
            .expect("translates academic phrase");
    assert_eq!(src_lang, "pt");
    assert!(translated.starts_with("To conclude,"), "got {translated}");
    assert!(translated.contains("result"), "got {translated}");

    let (src_es, es_text) = LocalOfflineTranslator::translate("Por exemplo, o modelo.", None, "es")
        .expect("translates pt to es");
    assert_eq!(src_es, "pt");
    assert_eq!(es_text, "Por ejemplo, el modelo.");
}

#[test]
fn ai_select_model_validates_profile_and_rejects_unknown_values() {
    let mut session = Session::new();
    assert_eq!(
        session.selected_model_profile(),
        crate::LocalModelProfile::Deterministic
    );

    let compact = run(
        &mut session,
        "ai.selectModel",
        json!({ "profile": "gector-compact-int8" }),
    )
    .expect("select compact");
    assert_eq!(compact["selected_profile"], "gector-compact-int8");
    assert_eq!(
        session.selected_model_profile(),
        crate::LocalModelProfile::GectorCompactInt8
    );

    let balanced = run(
        &mut session,
        "ai.selectModel",
        json!({ "profile": "gector-balanced-int8" }),
    )
    .expect("select balanced");
    assert_eq!(balanced["selected_profile"], "gector-balanced-int8");

    let by_manifest_id = run(
        &mut session,
        "ai.selectModel",
        json!({ "profile": "grammarcraft-gector-en-us-int8" }),
    )
    .expect("select manifest entry");
    assert_eq!(
        by_manifest_id["selected_onnx_model"],
        "grammarcraft-gector-en-us-int8"
    );

    assert!(
        run(
            &mut session,
            "ai.selectModel",
            json!({ "profile": "unknown" })
        )
        .is_err()
    );
}

#[test]
fn onnx_manifest_from_json_validates_spdx_and_rejects_copyleft() {
    use crate::onnx_manifest::OnnxModelManifest;

    let valid = r#"{
        "schema_version": 1,
        "models": [{
            "id": "custom-gec-apache",
            "label": "Custom Apache GEC",
            "task": "text.complete",
            "version": "1.0.0",
            "spdx_license": "Apache-2.0",
            "source_url": "https://example.org/models/custom.onnx",
            "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            "size_bytes": 1024,
            "filename": "custom.onnx",
            "rten_compat": "0.28"
        }]
    }"#;
    let parsed = OnnxModelManifest::from_json(valid).expect("valid permissive manifest");
    assert_eq!(parsed.models.len(), 1);

    let copyleft = valid.replace("Apache-2.0", "GPL-3.0");
    assert!(OnnxModelManifest::from_json(&copyleft).is_err());
}

#[test]
fn offline_translator_handles_workplace_verbs_and_email_phrases() {
    use crate::translate::LocalOfflineTranslator;

    let (src_en, en_out) =
        LocalOfflineTranslator::translate("Segue em anexo o documento.", None, "en")
            .expect("translates email phrase");
    assert_eq!(src_en, "pt");
    assert!(en_out.contains("Please find attached"), "got {en_out}");
    assert!(en_out.contains("document"), "got {en_out}");

    let (src_es, es_out) =
        LocalOfflineTranslator::translate("Nós precisamos revisar o projeto.", None, "es")
            .expect("translates workplace phrase");
    assert_eq!(src_es, "pt");
    assert!(es_out.contains("Necesitamos"), "got {es_out}");
    assert!(es_out.contains("proyecto"), "got {es_out}");
}

#[test]
fn dataset_commands_generate_tag_eval_and_enforce_spdx() {
    use crate::dataset::{parse_corpus_lines, validate_dataset_license};

    assert!(validate_dataset_license("CC-BY-4.0").is_ok());
    assert!(validate_dataset_license("CC-BY-NC-4.0").is_err());
    assert!(validate_dataset_license("GPL-3.0").is_err());

    let parsed = parse_corpus_lines(
        "# comment\nOlá mundo!\n\nA equipe testou.\n",
        "pt-BR",
        "CC0-1.0",
    )
    .expect("valid permissive corpus");
    assert_eq!(parsed.len(), 2);

    let mut session = Session::new();
    let generated = run(
        &mut session,
        "dataset.generate",
        json!({ "lang": "pt-BR", "variants": 2, "include_samples": true }),
    )
    .expect("dataset.generate works");
    assert_eq!(
        generated
            .get("summary")
            .and_then(|s| s.get("round_trip_failures"))
            .and_then(Value::as_u64),
        Some(0)
    );
    assert!(
        generated
            .get("samples")
            .and_then(Value::as_array)
            .is_some_and(|arr| !arr.is_empty())
    );

    let tagged = run(
        &mut session,
        "dataset.tag",
        json!({
            "src": "brasil nao tem errro",
            "tgt": "O Brasil não tem erro."
        }),
    )
    .expect("dataset.tag works");
    assert_eq!(
        tagged.get("exact_match").and_then(Value::as_bool),
        Some(true)
    );

    let eval = run(
        &mut session,
        "dataset.eval_frozen",
        json!({ "lang": "all" }),
    )
    .expect("dataset.eval_frozen works");
    assert!(
        eval.get("evaluated_samples")
            .and_then(Value::as_u64)
            .is_some_and(|n| n > 0)
    );
}

#[test]
fn model_train_calibrate_infer_and_artifact_roundtrip() {
    use crate::gector_onnx::GectorArtifact;

    let mut session = Session::new();
    // Fails transparently when no GECToR model is active.
    assert!(
        run(
            &mut session,
            "model.infer",
            json!({ "text": "Voce nao veio." })
        )
        .is_err()
    );

    let trained = run(
        &mut session,
        "model.train_calibrate",
        json!({ "lang": "all", "variants": 2, "activate": true }),
    )
    .expect("train & calibrate succeeds");
    assert_eq!(trained["activated"], true);
    assert_eq!(trained["stages"].as_array().map(Vec::len), Some(3));
    assert!(
        trained["frozen_evaluation"]["hybrid_phase3"]["f05"]
            .as_f64()
            .is_some()
    );

    let inferred = run(
        &mut session,
        "model.infer",
        json!({ "text": "Voce nao pode revisar o relatorio?", "lang": "pt-BR" }),
    )
    .expect("model.infer works after activation");
    assert!(inferred["iterations_run"].as_u64().unwrap_or(0) >= 1);

    // Artifact atomic round-trip persistence.
    let dir = std::env::temp_dir().join(format!("gc-gector-art-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let art_path = dir.join("gector.json");
    let tagger = session.gector_tagger().expect("active tagger");
    let artifact = GectorArtifact::from_tagger(tagger, "49450dcdd2afcc4d");
    artifact.save_atomic(&art_path).expect("save artifact");
    let loaded = GectorArtifact::load_bounded(&art_path).expect("load artifact");
    assert_eq!(loaded.vocab, artifact.vocab);
    assert_eq!(loaded.model_digest, artifact.model_digest);
    let _ = std::fs::remove_dir_all(&dir);

    // Switching profile back to deterministic clears active GECToR tagger.
    let switched = run(
        &mut session,
        "ai.selectModel",
        json!({ "profile": "deterministic" }),
    )
    .expect("switch to deterministic");
    assert_eq!(switched["gector_active"], false);
    assert!(session.gector_tagger().is_none());
}

#[cfg(not(feature = "onnx"))]
#[test]
fn lightweight_build_rejects_onnx_weights_without_panicking() {
    use std::fmt::Write as _;

    use craft_ai_client::ModelRunner as _;
    use sha2::{Digest, Sha256};

    use crate::RtenTextModelRunner;
    use crate::gector_onnx::RtenGectorOnnxRunner;

    let base = std::env::temp_dir().join(format!("gc-no-onnx-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("temp dir");
    let path = base.join("dummy.onnx");
    let bytes = b"dummy-onnx-payload";
    std::fs::write(&path, bytes).expect("write dummy");

    let mut sha = String::with_capacity(64);
    for b in Sha256::digest(bytes) {
        let _ = write!(sha, "{b:02x}");
    }

    let runner = RtenTextModelRunner::new("dummy", "Dummy").expect("valid runner");
    let err = runner
        .load(&path)
        .err()
        .expect("rten loading must fail cleanly when onnx feature is disabled");
    assert!(err.to_string().contains("lightweight build"));

    let mut session = Session::new();
    session
        .register_local_runner(std::sync::Arc::new(runner), path.clone(), Some(sha.clone()))
        .expect("registration is lazy and does not load weights");
    assert!(
        session
            .load_configured_onnx_specialists(None, None)
            .is_empty()
    );

    let gector_err = RtenGectorOnnxRunner::load(&path, Some(&sha), vec!["$KEEP".to_owned()], 0)
        .err()
        .expect("GECToR ONNX loading must fail cleanly when onnx feature is disabled");
    assert!(gector_err.to_string().contains("lightweight build"));

    let _ = std::fs::remove_dir_all(&base);
}

#[cfg(feature = "onnx")]
#[test]
fn rten_gector_onnx_runner_executes_two_head_graph_with_sha256_and_calibration() {
    use std::fmt::Write as _;

    use grammarcraft_rules::edit_tags::GectorEditTag;
    use grammarcraft_rules::gector_model::GectorCalibrationConfig;
    use rten_tensor::Tensor;
    use sha2::{Digest, Sha256};

    use crate::gector_onnx::RtenGectorOnnxRunner;

    fn write_varint(buf: &mut Vec<u8>, mut val: u64) {
        loop {
            let mut byte = (val & 0x7f) as u8;
            val >>= 7;
            if val != 0 {
                byte |= 0x80;
            }
            buf.push(byte);
            if val == 0 {
                break;
            }
        }
    }
    fn write_field_bytes(buf: &mut Vec<u8>, field: u64, payload: &[u8]) {
        write_varint(buf, (field << 3) | 2);
        write_varint(buf, payload.len() as u64);
        buf.extend_from_slice(payload);
    }
    fn write_field_varint(buf: &mut Vec<u8>, field: u64, val: u64) {
        write_varint(buf, field << 3);
        write_varint(buf, val);
    }
    fn value_info(name: &str) -> Vec<u8> {
        let mut tt = Vec::new();
        write_field_varint(&mut tt, 1, 1); // FLOAT
        let mut tp = Vec::new();
        write_field_bytes(&mut tp, 1, &tt);
        let mut vi = Vec::new();
        write_field_bytes(&mut vi, 1, name.as_bytes());
        write_field_bytes(&mut vi, 2, &tp);
        vi
    }
    fn identity_node(inp: &str, out: &str) -> Vec<u8> {
        let mut node = Vec::new();
        write_field_bytes(&mut node, 1, inp.as_bytes());
        write_field_bytes(&mut node, 2, out.as_bytes());
        write_field_bytes(&mut node, 4, b"Identity");
        node
    }

    let mut graph = Vec::new();
    write_field_bytes(&mut graph, 1, &identity_node("edit_in", "edit_out"));
    write_field_bytes(&mut graph, 1, &identity_node("det_in", "det_out"));
    write_field_bytes(&mut graph, 11, &value_info("edit_in"));
    write_field_bytes(&mut graph, 11, &value_info("det_in"));
    write_field_bytes(&mut graph, 12, &value_info("edit_out"));
    write_field_bytes(&mut graph, 12, &value_info("det_out"));

    let mut opset = Vec::new();
    write_field_varint(&mut opset, 2, 17);
    let mut model = Vec::new();
    write_field_varint(&mut model, 1, 8);
    write_field_bytes(&mut model, 7, &graph);
    write_field_bytes(&mut model, 8, &opset);

    let dir = std::env::temp_dir().join(format!("gc-rten-gector-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("gector-two-head.onnx");
    std::fs::write(&path, &model).expect("write two-head onnx");

    let mut sha = String::with_capacity(64);
    for b in Sha256::digest(&model) {
        let _ = write!(sha, "{b:02x}");
    }

    let vocab = vec!["$KEEP".to_owned(), "$REPLACE_não".to_owned()];
    // Wrong SHA-256 is rejected.
    assert!(RtenGectorOnnxRunner::load(&path, Some(&"0".repeat(64)), vocab.clone(), 0).is_err());

    let runner = RtenGectorOnnxRunner::load(&path, Some(&sha), vocab, 0).expect("load onnx");
    // [1, 2, 2]: token 0 favors $KEEP, token 1 favors $REPLACE_não.
    let edit_t = Tensor::from_data(&[1, 2, 2], vec![3.0_f32, -1.0, 0.1, 2.5]);
    let det_high = Tensor::from_data(&[1, 2], vec![0.05_f32, 0.92]);
    let decoded = runner
        .run_two_head_pass(
            edit_t.clone(),
            Some(det_high),
            GectorCalibrationConfig {
                keep_bias: 0.10,
                min_error_prob: 0.40,
                min_edit_confidence: 0.45,
                max_iterations: 3,
            },
        )
        .expect("run rten two-head pass");
    assert!(!decoded.gated_by_min_error_prob);
    assert_eq!(decoded.tags[0], GectorEditTag::Keep);
    assert_eq!(decoded.tags[1], GectorEditTag::Replace("não".to_owned()));

    // Below min_error_prob -> entire sentence gated to $KEEP.
    let det_low = Tensor::from_data(&[1, 2], vec![0.05_f32, 0.20]);
    let gated = runner
        .run_two_head_pass(
            edit_t,
            Some(det_low),
            GectorCalibrationConfig {
                keep_bias: 0.10,
                min_error_prob: 0.40,
                min_edit_confidence: 0.45,
                max_iterations: 3,
            },
        )
        .expect("run gated pass");
    assert!(gated.gated_by_min_error_prob);
    assert!(gated.tags.iter().all(GectorEditTag::is_keep));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn phase4_model_quantize_artifact_roundtrip_and_cpu_latency_budget() {
    use crate::gector_onnx::{
        LoadedGectorArtifact, QuantizedGectorArtifact, distill_and_quantize_report,
    };
    use grammarcraft_rules::synthetic::LanguageFilter;

    // 1. Engine commands: model.quantize activates INT8 tagger and model.infer runs on INT8.
    let mut session = Session::new();
    let q_res = run(
        &mut session,
        "model.quantize",
        json!({"lang": "all", "variants": 2, "max_features": 400, "activate": true}),
    )
    .expect("model.quantize succeeds");
    assert_eq!(q_res["activated"], json!(true));
    assert!(session.gector_is_quantized());
    let fp32_bytes = q_res["footprint"]["fp32_artifact_bytes"]
        .as_u64()
        .expect("fp32 bytes");
    let int8_bytes = q_res["footprint"]["int8_artifact_bytes"]
        .as_u64()
        .expect("int8 bytes");
    assert!(
        int8_bytes < fp32_bytes,
        "expected INT8 artifact ({int8_bytes} B) < FP32 artifact ({fp32_bytes} B)"
    );

    let infer_res = run(
        &mut session,
        "model.infer",
        json!({"text": "Voce nao pode revisar o relatorio?", "lang": "pt-BR"}),
    )
    .expect("model.infer works on quantized INT8 tagger");
    assert_eq!(
        infer_res["precision_mode"].as_str(),
        Some("int8_sparse_per_feature")
    );

    // 2. Quantized artifact save_atomic + LoadedGectorArtifact::load_any round-trip.
    let (_tagger, artifact, _rep) =
        distill_and_quantize_report(LanguageFilter::All, 20261201, 2, 400, 0.01);
    let dir = std::env::temp_dir().join(format!("gc-phase4-qartifact-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("gector-int8.json");
    artifact.save_atomic(&path).expect("save int8 artifact");
    let reloaded = QuantizedGectorArtifact::load_bounded(&path).expect("load int8 artifact");
    assert_eq!(reloaded.schema_version, 2);
    let any = LoadedGectorArtifact::load_any(&path).expect("load_any detects v2");
    let any_infer = any
        .infer_to_json("Voce nao pode revisar o relatorio?", "pt-BR", None)
        .expect("infer via load_any");
    assert_eq!(
        any_infer["precision_mode"].as_str(),
        Some("int8_sparse_per_feature")
    );
    let _ = std::fs::remove_dir_all(&dir);

    // 3. CPU latency benchmark verifies p95 < 300ms and GECToR sentence cache hits on goal change.
    let bench = run(
        &mut session,
        "model.benchmark_latency",
        json!({"lang": "all", "iterations": 12, "budget_ms": 300.0, "quantized": true}),
    )
    .expect("model.benchmark_latency succeeds");
    assert_eq!(bench["all_within_budget"], json!(true));
    assert!(
        bench["scenarios"]["cold_fast_only"]["p95_ms"]
            .as_f64()
            .expect("cold p95")
            < 300.0
    );
    assert!(
        bench["cache"]["goals_change_gector_hits"]
            .as_u64()
            .expect("goals_change_gector_hits")
            > 0
    );
}

#[test]
fn phase5_review_clarity_tone_is_optional_and_independent_of_hot_path() {
    let mut session = Session::new();
    let sample = "Maybe the report was written by the team in order to make a decision. Please ship immediately, thanks!";

    // 1. Hot-path delta check (`fast_only = true`) never touches clarity_tone cache or emits clarity/tone issues.
    let fast = session
        .check_delta_json(Some(sample), Some("en-US"), true, 0, 0, None)
        .expect("fast check succeeds");
    assert_eq!(session.clarity_tone_cache_stats(), (0, 0));
    let (hot_hits_before, hot_misses_before) = session.cache_stats();
    assert!(hot_misses_before > 0);
    assert!(
        !fast["issues"]
            .as_array()
            .expect("issues array")
            .iter()
            .any(|i| i["rule_id"]
                .as_str()
                .is_some_and(|r| r.starts_with("clarity.") || r.starts_with("tone."))),
        "fast_only emitted clarity/tone issues: {fast}"
    );

    // 2. Opt-in `review.clarity_tone` runs off-hot-path with its own cache and never disturbs hot-path cache.
    let ct1 = run(
        &mut session,
        "review.clarity_tone",
        json!({"text": sample, "lang": "en-US"}),
    )
    .expect("review.clarity_tone succeeds");
    assert_eq!(ct1["module"], json!("clarity_tone"));
    assert_eq!(ct1["off_hot_path"], json!(true));
    assert!(
        !ct1["issues"].as_array().expect("issues").is_empty(),
        "expected clarity issues"
    );
    assert!(
        !ct1["tone"]["dominant"]
            .as_array()
            .expect("dominant tones")
            .is_empty(),
        "expected tone signals"
    );
    assert_eq!(session.cache_stats(), (hot_hits_before, hot_misses_before));
    assert_eq!(session.clarity_tone_cache_stats(), (0, 1));

    // Second identical call hits clarity_tone cache.
    let ct2 = run(
        &mut session,
        "review.clarity_tone",
        json!({"text": sample, "lang": "en-US"}),
    )
    .expect("cached review.clarity_tone succeeds");
    assert_eq!(ct2["cache_hits"], json!(1));
    assert_eq!(session.clarity_tone_cache_stats(), (1, 1));

    // Disabling clarity keeps tone only.
    let tone_only = run(
        &mut session,
        "review.clarity_tone",
        json!({
            "text": sample,
            "lang": "en-US",
            "include_clarity": false,
            "include_tone": true,
            "include_inclusive_formality": false,
            "include_regional_variants": false
        }),
    )
    .expect("tone-only succeeds");
    assert!(
        !tone_only["issues"]
            .as_array()
            .expect("issues")
            .iter()
            .any(|i| i["rule_id"]
                .as_str()
                .is_some_and(|r| r.starts_with("clarity.")))
    );
}

#[test]
fn wordpiece_tokenizer_encodes_subwords_and_tracks_first_subword_positions() {
    use crate::gector_onnx::WordPieceTokenizer;

    let vocab = "[PAD]\n[UNK]\n[CLS]\n[SEP]\n$START\nrevis\n##ar\nrelatorio\n";
    let tok = WordPieceTokenizer::from_vocab_str(vocab, 2, 3, 1, false, 32);
    let words = vec![
        "$START".to_owned(),
        "revisar".to_owned(),
        "relatorio".to_owned(),
        "desconhecida".to_owned(),
    ];
    let enc = tok.encode_words(&words);
    // [CLS]=2, $START=4, revis=5, ##ar=6, relatorio=7, [UNK]=1, [SEP]=3
    assert_eq!(enc.input_ids, vec![2, 4, 5, 6, 7, 1, 3]);
    assert_eq!(enc.attention_mask, vec![1; 7]);
    assert_eq!(enc.word_positions, vec![Some(1), Some(2), Some(4), Some(5)]);
}

#[test]
fn review_rewrite_command_handles_pt_en_session_doc_and_bounds() {
    let mut session = Session::new();

    let pt = run(
        &mut session,
        "review.rewrite",
        json!({ "text": "Tendo em vista que o prazo acabou, precisamos reagendar." }),
    )
    .expect("pt rewrite");
    assert_eq!(pt["language"], "pt-BR");
    let pt_proposals = pt["proposals"].as_array().expect("proposals array");
    assert_eq!(pt_proposals.len(), 1);
    assert_eq!(
        pt_proposals[0]["rewritten"],
        "Porque o prazo acabou, precisamos reagendar."
    );

    run(
        &mut session,
        "doc.set_text",
        json!({ "text": "In order to ship faster, we simplified the build." }),
    )
    .expect("set text");
    let from_doc = run(&mut session, "review.rewrite", json!({})).expect("doc rewrite");
    assert_eq!(from_doc["language"], "en-US");
    let en_proposals = from_doc["proposals"].as_array().expect("proposals array");
    assert_eq!(en_proposals.len(), 1);
    assert_eq!(
        en_proposals[0]["rewritten"],
        "To ship faster, we simplified the build."
    );

    let oversized = "a".repeat(MAX_DOCUMENT_BYTES + 1);
    let err = run(&mut session, "review.rewrite", json!({ "text": oversized }))
        .expect_err("oversized text rejected");
    assert!(err.to_string().contains("longer than"));
}

#[test]
fn check_delta_json_resolves_auto_language_to_pt_br_for_full_and_fast_paths() {
    let mut session = Session::new();
    let text = "Nós vai revisar o proejto amanha.";
    for fast_only in [false, true] {
        let res = session
            .check_delta_json(Some(text), Some("auto"), fast_only, 0, 0, None)
            .expect("delta auto check");
        assert_eq!(res["language"], "pt-BR", "fast_only={fast_only}");
        let issues = res["issues"].as_array().expect("issues array");
        assert!(
            issues
                .iter()
                .any(|i| i["replacements"][0]["text"].as_str() == Some("vamos")),
            "expected `vai` -> `vamos` with auto lang (fast_only={fast_only}), got: {issues:?}"
        );
        assert!(
            issues
                .iter()
                .any(|i| i["replacements"][0]["text"].as_str() == Some("projeto")),
            "expected SymSpell `proejto` -> `projeto` with auto lang (fast_only={fast_only})"
        );
    }
}

#[test]
fn phrasebook_reports_partial_coverage_for_unknown_words() {
    use crate::translate::LocalOfflineTranslator;
    let known = LocalOfflineTranslator::translate_detailed("Bom dia.", None, "en").expect("known");
    assert!(!known.partial);
    assert!((known.coverage - 1.0).abs() < f64::EPSILON);

    let mixed = LocalOfflineTranslator::translate_detailed(
        "Por favor revisar o zorblax quantico hoje.",
        Some("pt"),
        "en",
    )
    .expect("partial hit");
    assert!(mixed.partial);
    assert!(mixed.coverage > 0.0 && mixed.coverage < 1.0);
}

#[test]
fn translate_live_marks_partial_and_identity_results() {
    let mut session = Session::new();
    run(
        &mut session,
        "translate.configure",
        json!({ "enabled": true, "target_lang": "en", "source_lang": "pt" }),
    )
    .expect("configure");
    let res = run(
        &mut session,
        "translate.live",
        json!({ "text": "Por favor revisar o zorblax quantico hoje." }),
    )
    .expect("partial translate");
    assert_eq!(res["backend"], "phrasebook");
    assert_eq!(res["partial"], true);
    assert!(res["coverage"].as_f64().is_some_and(|c| c < 1.0));

    let res = run(
        &mut session,
        "translate.live",
        json!({ "text": "Bom dia." }),
    )
    .expect("full translate");
    assert_eq!(res["partial"], false);

    run(
        &mut session,
        "translate.configure",
        json!({ "target_lang": "pt-BR" }),
    )
    .expect("same-language target");
    let res = run(
        &mut session,
        "translate.live",
        json!({ "text": "Bom dia." }),
    )
    .expect("identity");
    assert_eq!(res["backend"], "identity");
    assert_eq!(res["unchanged"], true);
    assert_eq!(res["translated_text"], "Bom dia.");
}

/// A session editing `body`, as after `doc.open` on a `.docx`.
fn rich_session(body: Vec<std::sync::Arc<craft_wordmodel::Block>>) -> Session {
    let mut word_doc = craft_wordmodel::Document::new();
    word_doc.body = body;
    let mut session = Session::new();
    let text = word_doc.plain_text(craft_wordmodel::StoryRef::Body);
    std::sync::Arc::make_mut(&mut session.doc)
        .set_text(&text)
        .expect("seed text");
    session.rich_docx = Some(std::sync::Arc::new(word_doc));
    session
}

fn bold() -> craft_wordmodel::CharProps {
    craft_wordmodel::CharProps {
        bold: Some(true),
        ..Default::default()
    }
}

fn plain_para(text: &str) -> std::sync::Arc<craft_wordmodel::Block> {
    craft_wordmodel::para_block(craft_wordmodel::Paragraph::with_text(
        text,
        Default::default(),
    ))
}

fn table_of(cells: &[&str]) -> std::sync::Arc<craft_wordmodel::Block> {
    use craft_wordmodel::table::{Cell, Row, Table};
    std::sync::Arc::new(craft_wordmodel::Block::Table(Table {
        props: Default::default(),
        grid: vec![90.0; cells.len()],
        rows: vec![Row {
            props: Default::default(),
            cells: cells.iter().map(|text| Cell::with_text(text)).collect(),
            controls: Default::default(),
        }],
        controls: Default::default(),
    }))
}

fn body_para(session: &Session, index: usize) -> craft_wordmodel::Paragraph {
    session.rich_docx().expect("rich docx").body[index]
        .as_para()
        .expect("paragraph")
        .clone()
}

fn set_text(session: &mut Session, text: &str) -> Result<Value, CmdError> {
    run(session, "doc.set_text", json!({ "text": text }))
}

#[test]
fn docx_correction_keeps_the_bookmark_next_to_it() {
    use craft_wordmodel::{InlineObject, Paragraph, para_block};
    let mut para = Paragraph::new();
    para.push_object(
        InlineObject::BookmarkStart {
            name: "mark".to_owned(),
        },
        &Default::default(),
    );
    para.push_text("teh cat sat.", &Default::default());
    let mut session = rich_session(vec![para_block(para)]);
    run(&mut session, "review.apply_all", json!({})).expect("apply");
    let after = body_para(&session, 0);
    assert!(after.plain_text().starts_with("The") || after.plain_text().starts_with("the"));
    assert_eq!(after.objects.len(), 1, "bookmark was deleted");
}

#[test]
fn docx_typing_in_a_cell_keeps_the_table() {
    let mut session = rich_session(vec![table_of(&["left", "right"]), plain_para("end")]);
    set_text(&mut session, "left side\tright\nend").expect("edit cell");
    let body = &session.rich_docx().expect("rich").body;
    let table = body[0].as_table().expect("table was destroyed");
    assert_eq!(table.rows[0].cells.len(), 2);
    let cell = |i: usize| {
        table.rows[0].cells[i].blocks[0]
            .as_para()
            .map(|p| p.plain_text())
    };
    assert_eq!(cell(0).as_deref(), Some("left side"));
    assert_eq!(cell(1).as_deref(), Some("right"));
}

#[test]
fn docx_soft_break_stays_in_its_paragraph() {
    use craft_wordmodel::{Paragraph, para_block};
    let soft = para_block(Paragraph::with_text("b\nc", bold()));
    let mut session = rich_session(vec![plain_para("a"), soft, plain_para("d")]);
    for text in ["a\nb\nc\nd!", "a\nbee\nc\nd!"] {
        set_text(&mut session, text).expect("edit");
        assert_eq!(session.rich_docx().expect("rich").body.len(), 3);
        let middle = body_para(&session, 1);
        assert!(middle.text.contains('\n') && middle.text.ends_with('c'));
        assert!(middle.runs.iter().all(|r| r.props.bold == Some(true)));
    }
}

#[test]
fn docx_cross_cell_edit_is_refused_and_changes_nothing() {
    let mut session = rich_session(vec![table_of(&["left", "right"]), plain_para("end")]);
    let text = session.doc().text().to_owned();
    let rich = session.rich_docx().cloned();
    for bad in ["leftright\nend", "le\nft\tright\nend", "end"] {
        set_text(&mut session, bad).expect_err("structural table change");
        assert_eq!(session.doc().text(), text);
        assert!(session.rich_docx().cloned() == rich);
        assert_eq!(session.undo_len(), 0);
    }
}

#[test]
fn docx_distant_edits_keep_what_lies_between_through_save_and_reopen() {
    use craft_wordmodel::{InlineObject, Paragraph, para_block};
    let mut para = Paragraph::new();
    para.push_text("one two ", &Default::default());
    para.push_object(
        InlineObject::BookmarkStart {
            name: "mid".to_owned(),
        },
        &Default::default(),
    );
    para.push_text("strong", &bold());
    para.push_text(" three four", &Default::default());
    let mut session = rich_session(vec![para_block(para), table_of(&["x", "y"])]);
    set_text(&mut session, "ONE two strong three FOUR\nx\ty").expect("edit");

    let bytes = craft_docx::write(session.rich_docx().expect("rich")).expect("write");
    let reopened = craft_docx::read(&bytes).expect("read");
    let first = reopened.body[0].as_para().expect("paragraph");
    assert_eq!(first.plain_text(), "ONE two strong three FOUR");
    assert_eq!(first.objects.len(), 1);
    assert!(
        first
            .run_ranges()
            .any(|(range, props)| props.bold == Some(true) && &first.text[range] == "strong")
    );
    assert!(reopened.body.iter().any(|block| block.as_table().is_some()));
}

#[test]
fn docx_paragraphs_split_merge_and_keep_objects() {
    use craft_wordmodel::{InlineObject, Paragraph, para_block};
    let mut middle = Paragraph::new();
    middle.push_object(
        InlineObject::BookmarkStart {
            name: "gone".to_owned(),
        },
        &Default::default(),
    );
    middle.push_text("second", &bold());
    let mut session = rich_session(vec![
        plain_para("first"),
        para_block(middle),
        plain_para("third"),
    ]);
    for text in [
        "first\nthird",
        "first\nnew line\nthird",
        "firstnew line\nthird",
        "first\nnew line\nthird",
        "third",
        "",
    ] {
        if set_text(&mut session, text).is_ok() {
            let rich = session.rich_docx().expect("rich");
            assert_eq!(rich.plain_text(craft_wordmodel::StoryRef::Body), text);
            let objects: usize = rich
                .body
                .iter()
                .filter_map(|b| b.as_para())
                .map(|p| p.objects.len())
                .sum();
            assert_eq!(objects, 1, "after {text:?}");
        } else {
            assert!(text.is_empty(), "refused {text:?}");
        }
    }
}

#[test]
fn docx_field_text_is_refused_and_an_image_survives_a_correction() {
    use craft_wordmodel::{InlineObject, Paragraph, para_block};
    let mut para = Paragraph::new();
    para.push_object(
        InlineObject::Image {
            media: "picture".to_owned(),
            w: 10.0,
            h: 10.0,
            alt: String::new(),
            float: Default::default(),
            crop: [0.0; 4],
            fx: Default::default(),
            ole: None,
        },
        &Default::default(),
    );
    para.push_text("teh page ", &Default::default());
    para.push_object(
        InlineObject::Field {
            instr: "PAGE".to_owned(),
            result: "12".to_owned(),
            locked: false,
            dirty: false,
            code: false,
            form: String::new(),
        },
        &Default::default(),
    );
    let mut session = rich_session(vec![para_block(para)]);
    let rich = session.rich_docx().cloned();
    for bad in ["teh page 13", "teh page "] {
        set_text(&mut session, bad).expect_err("field text");
        assert_eq!(session.doc().text(), "teh page 12");
        assert!(session.rich_docx().cloned() == rich);
    }
    set_text(&mut session, "the page 12").expect("correction");
    assert_eq!(body_para(&session, 0).objects.len(), 2);
}

/// Accepts reads but always fails to write back.
#[derive(Debug)]
struct RefusingBridge;

impl crate::OsTextBridge for RefusingBridge {
    fn adapter_name(&self) -> &'static str {
        "refusing"
    }
    fn capabilities(&self) -> crate::OsOverlayCapabilities {
        crate::MockOsTextBridge::new(None).capabilities()
    }
    fn capture_selection(&self) -> Result<Option<crate::OsSelection>, String> {
        Ok(None)
    }
    fn replace_selection(&self, _text: &str) -> Result<(), String> {
        Err("refused".to_owned())
    }
}

fn session_with_redo(dir: &std::path::Path, text: Option<&str>) -> Session {
    let mut session = Session::new();
    session.set_os_bridge(std::sync::Arc::new(crate::MockOsTextBridge::new(None)));
    let mut setup = vec![
        ("style.preset", json!({"preset": "concise"})),
        (
            "snippet.add",
            json!({"prefix": "/hi", "title": "Hi", "body": "Hello"}),
        ),
        ("dict.add", json!({"word": "alpha"})),
    ];
    if let Some(text) = text {
        setup.push(("doc.set_text", json!({ "text": text })));
    }
    setup.push(("dict.add", json!({"word": "beta"})));
    for (id, params) in setup {
        run(&mut session, id, params).expect(id);
    }
    run(&mut session, "history.undo", json!({})).expect("undo");
    std::fs::write(dir.join("same.dic"), "alpha\n").expect("write dictionary");
    session
}

#[test]
fn redo_survives_every_command_that_changes_nothing_or_fails() {
    let dir = std::env::temp_dir().join(format!("gc-engine-redo-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let text = "The cat sat.";
    let same_dic = dir.join("same.dic").to_string_lossy().into_owned();
    let guide = {
        let mut session = session_with_redo(&dir, None);
        let exported = run(&mut session, "style.export", json!({})).expect("export");
        exported["json"].as_str().expect("guide json").to_owned()
    };
    let missing = json!({"path": "/nonexistent/nowhere/foo.txt"});
    let cases = [
        ("doc.set_text", json!({ "text": text })),
        ("doc.set_text", json!({"text": ""})),
        ("doc.new", json!({"text": 7})),
        ("doc.open", missing.clone()),
        ("goals.set", json!({})),
        ("goals.set", json!({"audience": "nope"})),
        ("review.apply", json!({"issue_id": u64::MAX})),
        ("review.apply_all", json!({})),
        ("review.apply_all", json!({"category": "nope"})),
        ("review.dismiss", json!({"issue_id": u64::MAX})),
        ("dict.add", json!({"word": "alpha"})),
        ("dict.add", json!({"word": "two words"})),
        ("dict.remove", json!({"word": "missing"})),
        ("dict.import", json!({ "path": same_dic })),
        ("dict.import", missing),
        (
            "style.add_rule",
            json!({"id": "concise-to", "kind": "brand_casing", "exact": "X", "rationale": "x"}),
        ),
        ("style.add_rule", json!({"id": "r", "kind": "nope"})),
        ("style.remove_rule", json!({"id": "missing"})),
        ("style.import", json!({ "json": guide })),
        ("style.import", json!({})),
        ("style.preset", json!({"preset": "concise"})),
        ("style.preset", json!({"preset": "nope"})),
        (
            "snippet.add",
            json!({"prefix": "/hi", "title": "Hi", "body": "Hello"}),
        ),
        ("snippet.remove", json!({"prefix": "/missing"})),
        ("ai.selectModel", json!({"profile": "nope"})),
        ("ai.installModel", json!({"model_id": "nope"})),
        ("ai.consent", json!({})),
        ("ai.rewrite", json!({})),
        ("ai.adjustTone", json!({})),
        ("ai.summarize", json!({})),
        ("ai.expand", json!({})),
        ("ai.draft", json!({"prompt": "a note"})),
        ("ai.applyResult", json!({})),
        ("ai.discardResult", json!({})),
        ("translate.configure", json!({})),
        ("translate.live", json!({})),
        ("overlay.capture", json!({})),
        ("overlay.apply", json!({})),
        ("model.train_calibrate", json!({"lang": "nope"})),
        ("model.quantize", json!({"min_weight_abs": -1})),
    ];
    let mut cases: Vec<(&str, Value, Option<&str>)> = cases
        .into_iter()
        .map(|(id, params)| (id, params, Some(text)))
        .collect();
    cases.push(("doc.clear", json!({}), None));

    for spec in registry().all() {
        assert!(
            !spec.mutates
                || spec.id.starts_with("history.")
                || cases.iter().any(|(id, ..)| *id == spec.id),
            "`{}` has no no-op or failure case",
            spec.id
        );
    }

    let mut broken = Vec::new();
    for (id, params, text) in &cases {
        let mut session = session_with_redo(&dir, *text);
        let before = (session.undo_len(), session.redo_len());
        let _ = session.run(id, params);
        if (session.undo_len(), session.redo_len()) != before {
            broken.push(format!("{id} {params}"));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(broken.is_empty(), "history changed by: {broken:#?}");
}

#[test]
fn a_command_that_fails_after_editing_leaves_text_and_history_alone() {
    let mut session = Session::new();
    session.set_os_bridge(std::sync::Arc::new(RefusingBridge));
    run(
        &mut session,
        "doc.set_text",
        json!({"text": "I recieve it."}),
    )
    .expect("set");
    run(
        &mut session,
        "doc.set_text",
        json!({"text": "I recieve teh mail."}),
    )
    .expect("set");
    run(&mut session, "history.undo", json!({})).expect("undo");

    run(&mut session, "overlay.apply", json!({"apply_all": true})).expect_err("bridge refuses");

    assert_eq!(session.doc().text(), "I recieve it.");
    assert_eq!((session.undo_len(), session.redo_len()), (1, 1));
}

#[test]
fn history_of_a_large_document_drops_the_oldest_steps_first() {
    let mut session = Session::new();
    let body = "word ".repeat(MAX_DOCUMENT_BYTES / 5 - 4);
    let steps = 60;
    for step in 0..steps {
        run(
            &mut session,
            "doc.set_text",
            json!({ "text": format!("{step} {body}") }),
        )
        .expect("set");
    }
    let kept = session.undo_len();
    assert!(kept > 0 && kept < steps - 1, "kept {kept} steps");
    for back in 1..=kept {
        run(&mut session, "history.undo", json!({})).expect("undo");
        let expected = format!("{} ", steps - 1 - back);
        assert!(session.doc().text().starts_with(&expected));
    }
}

#[test]
fn every_undoable_part_round_trips_through_undo_and_redo() {
    let mut session = rich_session(vec![plain_para("I recieve it.")]);
    let steps = [
        ("doc.set_text", json!({"text": "I recieve teh mail."})),
        (
            "goals.set",
            json!({"audience": "specialized", "language": "en-GB"}),
        ),
        ("dict.add", json!({"word": "teh"})),
        ("review.apply_all", json!({})),
        ("style.preset", json!({"preset": "academic"})),
        (
            "snippet.add",
            json!({"prefix": "/hi", "title": "Hi", "body": "Hello"}),
        ),
        (
            "doc.set_text",
            json!({"text": "I recieve it.\nA second line."}),
        ),
        ("review.dismiss", json!({"issue_id": null})),
        ("doc.clear", json!({})),
    ];
    let mut states = vec![session.snapshot()];
    for (id, mut params) in steps {
        if id == "review.dismiss" {
            let report = run(&mut session, "review.check", json!({})).expect("check");
            params = json!({"issue_id": report["issues"][0]["id"]});
        }
        run(&mut session, id, params).expect(id);
        let state = session.snapshot();
        assert_ne!(states.last(), Some(&state), "{id} changed nothing");
        states.push(state);
    }
    for expected in states.iter().rev().skip(1) {
        run(&mut session, "history.undo", json!({})).expect("undo");
        assert_eq!(&session.snapshot(), expected);
    }
    for expected in states.iter().skip(1) {
        run(&mut session, "history.redo", json!({})).expect("redo");
        assert_eq!(&session.snapshot(), expected);
    }
}

#[test]
fn settings_changes_share_a_large_document_instead_of_copying_it() {
    let text = "word ".repeat(100_000);
    let mut session = rich_session(vec![plain_para(&text)]);
    let edited = format!("{text}end");
    run(&mut session, "doc.set_text", json!({ "text": edited })).expect("set");
    let original = session.snapshot();
    for index in 0..50 {
        run(
            &mut session,
            "dict.add",
            json!({"word": format!("term{index}")}),
        )
        .expect("add");
    }
    let now = session.snapshot();
    assert!(std::sync::Arc::ptr_eq(&original.doc, &now.doc));
    let shared_rich = original.rich_docx.as_ref().zip(now.rich_docx.as_ref());
    assert!(shared_rich.is_some_and(|(a, b)| std::sync::Arc::ptr_eq(a, b)));
    // All 51 steps are kept: copies would have run into the byte budget.
    assert_eq!(session.undo_len(), 51);
}

#[test]
fn the_dictionary_loaded_at_start_is_not_an_undo_step() {
    let path = std::env::temp_dir().join(format!("gc-engine-startup-{}.dic", std::process::id()));
    std::fs::write(&path, "xylophonia\n").expect("write dictionary");
    let mut session = Session::new();
    let added = session.load_personal_dictionary(&path.to_string_lossy());
    let _ = std::fs::remove_file(&path);
    assert_eq!(added.expect("load"), 1);
    assert!(!session.can_undo());
    run(&mut session, "dict.add", json!({"word": "quux"})).expect("add");
    run(&mut session, "history.undo", json!({})).expect("undo");
    assert!(session.personal_dict().contains("xylophonia"));
    assert!(!session.personal_dict().contains("quux"));
}

/// Snippets with full-size bodies, set directly: adding them by command keeps an undo copy each.
fn set_large_snippets(session: &mut Session, count: usize) {
    let body = "x".repeat(MAX_SNIPPET_BYTES);
    let mut snippets = SnippetCatalog::new();
    for index in 0..count {
        snippets
            .add(&format!("s{index}"), "Large", &body)
            .expect("add snippet");
    }
    session.snippets = Arc::new(snippets);
}

fn set_long_words(session: &mut Session, count: usize) {
    let tail = "x".repeat(240);
    let mut dict = PersonalDictionary::new();
    for index in 0..count {
        dict.add(&format!("w{index}{tail}")).expect("add word");
    }
    session.personal_dict = Arc::new(dict);
}

#[test]
fn a_large_saved_session_opens_again() {
    let path = std::env::temp_dir().join(format!("gc-engine-large-{}.json", std::process::id()));
    let path_str = path.to_string_lossy().into_owned();
    let mut session = Session::new();
    run(&mut session, "doc.set_text", json!({"text": "Kept text."})).expect("set");
    set_large_snippets(&mut session, 200);
    let saved = run(&mut session, "doc.save", json!({ "path": path_str }));
    let mut reopened = Session::new();
    let opened = run(&mut reopened, "doc.open", json!({ "path": path_str }));
    let _ = std::fs::remove_file(&path);
    saved.expect("save");
    opened.expect("open");
    assert_eq!(reopened.doc().text(), "Kept text.");
    assert_eq!(reopened.snippets(), session.snippets());
}

#[test]
fn a_save_too_large_to_open_leaves_the_file_alone() {
    let path = std::env::temp_dir().join(format!("gc-engine-over-{}.json", std::process::id()));
    let path_str = path.to_string_lossy().into_owned();
    std::fs::write(&path, "previous").expect("write");
    let mut session = Session::new();
    set_large_snippets(&mut session, 1_100);
    let saved = run(&mut session, "doc.save", json!({ "path": path_str }));
    let kept = std::fs::read(&path);
    let _ = std::fs::remove_file(&path);
    assert!(matches!(saved, Err(CmdError::Failed(_))), "{saved:?}");
    assert_eq!(kept.expect("read"), b"previous");
}

#[test]
fn an_exported_dictionary_imports_again_or_is_not_written() {
    let path = std::env::temp_dir().join(format!("gc-engine-large-{}.dic", std::process::id()));
    let path_str = path.to_string_lossy().into_owned();
    let mut session = Session::new();
    // About 8 MiB as UTF-8 and twice that as UTF-16LE.
    set_long_words(&mut session, 35_000);
    let exported = run(&mut session, "dict.export", json!({ "path": path_str }));
    let written = std::fs::read(&path);
    let mut other = Session::new();
    let imported = run(&mut other, "dict.import", json!({ "path": path_str }));
    let refused = run(
        &mut session,
        "dict.export",
        json!({ "path": path_str, "encoding": "utf16le" }),
    );
    let kept = std::fs::read(&path);
    let _ = std::fs::remove_file(&path);
    exported.expect("export");
    imported.expect("import");
    assert_eq!(other.personal_dict(), session.personal_dict());
    assert!(matches!(refused, Err(CmdError::Failed(_))), "{refused:?}");
    assert_eq!(kept.expect("read"), written.expect("read"));
}
