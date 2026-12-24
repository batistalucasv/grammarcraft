#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use serde_json::json;

use crate::guard::PendingAction;
use crate::state::GrammarCraftApp;
use crate::theme_bridge::{headless_install_spec, ui_fonts};

fn harness_with_text(text: &str) -> Harness<'static, GrammarCraftApp> {
    let app = GrammarCraftApp::with_initial_text(text);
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

#[test]
fn editing_text_triggers_review_check_and_renders_suggestion_cards() {
    let mut h = harness_with_text("");

    let editor = h.get_by_role_and_label(Role::MultilineTextInput, "Document Editor");
    editor.click();
    h.step();
    h.event(egui::Event::Text("He recieve the package.".to_owned()));
    h.run_steps(4);

    assert_eq!(h.state().session.doc().text(), "He recieve the package.");
    assert!(
        h.state()
            .issues()
            .iter()
            .any(|i| i.replacements.iter().any(|r| r.text == "receive")),
        "expected spelling issue with replacement `receive`"
    );

    let apply_btn = h.query_by_label_contains("Apply: receive");
    assert!(
        apply_btn.is_some(),
        "expected suggestion card with `Apply: receive` button to render"
    );
}

#[test]
fn applying_suggestion_and_undo_route_through_session_run() {
    let mut h = harness_with_text("He recieve the package.");

    let apply_node = h
        .query_by_label_contains("Apply: receive")
        .expect("Apply: receive button present");
    apply_node.click();
    h.run_steps(4);

    assert_eq!(h.state().session.doc().text(), "He receive the package.");
    assert!(h.state().session.can_undo());

    let undo_node = h.get_by_label("Undo");
    undo_node.click();
    h.run_steps(4);

    assert_eq!(h.state().session.doc().text(), "He recieve the package.");
}

#[test]
fn changing_writing_goals_updates_writing_score() {
    let mut h = harness_with_text("This is gonna be cool and awesome stuff.");
    let initial_issues = h.state().issues().len();
    let initial_score = h.state().writing_score().score;

    // Switching formality to `formal` triggers additional tone/appropriateness alerts
    // through Session::run("goals.set") and lowers the WritingScore.
    h.state_mut()
        .dispatch(
            "goals.set",
            json!({ "formality": "formal", "context": "academic" }),
        )
        .expect("goals.set succeeds");
    h.state_mut().refresh_check();
    h.run_steps(3);

    let formal_issues = h.state().issues().len();
    let formal_score = h.state().writing_score().score;
    assert!(
        formal_issues >= initial_issues,
        "expected formal academic goals to maintain or increase alerts ({formal_issues} vs {initial_issues})"
    );
    assert!(
        formal_score <= initial_score,
        "expected formal academic goals to reflect penalty in WritingScore ({formal_score} vs {initial_score})"
    );

    let goals_tab = h.get_by_label("Goals & Score");
    goals_tab.click();
    h.run_steps(3);
    assert!(
        h.query_by_label_contains(&format!("Overall: {formal_score} / 100"))
            .is_some(),
        "expected Goals & Score tab to display updated WritingScore"
    );
}

#[test]
fn accesskit_tree_exposes_named_interactive_controls() {
    let h = harness_with_text("He recieve the package.");

    assert!(
        h.query_by_role_and_label(Role::MultilineTextInput, "Document Editor")
            .is_some(),
        "Document Editor must be exposed in AccessKit with non-empty name"
    );
    for expected_label in [
        "Open",
        "Save",
        "Undo",
        "Redo",
        "Dismiss Once",
        "Dismiss Document",
    ] {
        assert!(
            h.query_by_label(expected_label).is_some(),
            "expected accessible control `{expected_label}` in AccessKit tree"
        );
    }

    let named_buttons = h
        .query_all_by_role(Role::Button)
        .filter(|n| {
            n.accesskit_node()
                .label()
                .is_some_and(|l| !l.trim().is_empty())
        })
        .count();
    assert!(
        named_buttons >= 6,
        "expected named interactive buttons in AccessKit tree, found {named_buttons}"
    );
}

#[test]
fn theme_toggle_and_tone_and_dismiss_actions_work_headlessly() {
    let mut h = harness_with_text("He recieve the package. Thank you for your patience.");

    // Toggle Light -> Dark theme
    h.get_by_label("Theme: Light").click();
    h.run_steps(2);
    assert!(h.query_by_label("Theme: Dark").is_some());

    // Switch to Tone tab and verify dominant tone + craft::ui Progress indicator render
    h.get_by_label("Tone Profile").click();
    h.run_steps(2);
    assert!(h.query_by_label_contains("Detected Tone").is_some());
    assert!(
        h.query_by_role(Role::ProgressIndicator).is_some(),
        "expected craft::ui::display::Progress AccessKit ProgressIndicator in Tone Profile tab"
    );

    // Switch back to Alerts and exercise Add to Dictionary via Session::run
    h.query_by_label_contains("Alerts (")
        .expect("Alerts tab present")
        .click();
    h.run_steps(2);
    h.get_by_label("Add to Dictionary").click();
    h.run_steps(3);
    assert!(h.state().session.personal_dict().contains("recieve"));
}

#[test]
fn ai_cloud_consent_rewrite_apply_and_undo_flow() {
    let mut h = harness_with_text("This update is due to the fact that we shipped.");

    h.get_by_label("AI Assist").click();
    h.run_steps(2);

    // Cloud mode without consent must refuse execution cleanly.
    h.get_by_label("Use Cloud Mode").click();
    h.run_steps(2);
    h.get_by_label("AI Rewrite").click();
    h.run_steps(2);
    assert!(h.state().session.pending_ai_proposal().is_none());

    // Grant consent on Cloud, then switch to Local (Offline) to stage deterministic diff.
    h.get_by_label("Grant Cloud Consent").click();
    h.run_steps(2);
    assert!(
        h.query_by_label_contains("Consent granted").is_some(),
        "expected granted cloud consent status"
    );

    h.get_by_label("Use Local (Offline)").click();
    h.run_steps(2);
    h.get_by_label("AI Rewrite").click();
    h.run_steps(3);

    assert!(h.query_by_label("Apply AI Proposal").is_some());
    h.get_by_label("Apply AI Proposal").click();
    h.run_steps(3);
    assert_eq!(
        h.state().session.doc().text(),
        "This update is because we shipped."
    );

    h.get_by_label("Undo").click();
    h.run_steps(3);
    assert_eq!(
        h.state().session.doc().text(),
        "This update is due to the fact that we shipped."
    );
}

#[test]
fn ai_local_model_profile_picker_updates_session_via_command() {
    let mut h = harness_with_text("Hello world.");

    h.get_by_label("AI Assist").click();
    h.run_steps(2);
    assert!(h.query_by_label("Local Model Profile").is_some());
    assert!(
        h.query_by_label_contains("Deterministic Rust rules (active)")
            .is_some()
    );

    h.state_mut()
        .set_local_model_profile(grammarcraft_engine::LocalModelProfile::GectorCompactInt8);
    h.run_steps(2);
    assert_eq!(
        h.state().session.selected_model_profile(),
        grammarcraft_engine::LocalModelProfile::GectorCompactInt8
    );
    assert!(h.query_by_label_contains("~28 MB INT8 ONNX").is_some());
}

#[test]
fn citations_tab_formats_bibliography_and_inclusive_toggle_updates_alerts() {
    let mut h = harness_with_text("We inform the chairman.");

    h.get_by_label("Citations & Similarity").click();
    h.run_steps(2);
    assert!(
        h.query_by_role_and_label(Role::MultilineTextInput, "BibTeX Input")
            .is_some(),
        "expected craft::ui::text::TextField multiline AccessKit node for BibTeX Input"
    );
    h.get_by_label("Format Bibliography").click();
    h.run_steps(2);
    assert!(
        h.query_by_label_contains("Clean-Room Writing Systems")
            .is_some(),
        "expected formatted bibliography output"
    );

    h.get_by_label("Goals & Score").click();
    h.run_steps(2);
    h.get_by_label("Inclusive language (opt-in)").click();
    h.run_steps(3);
    assert!(h.state().session.goals().inclusive_language);
    assert!(
        h.state()
            .issues()
            .iter()
            .any(|i| i.rule_id == "style.inclusive"),
        "expected opt-in inclusive rule alert for `chairman`"
    );
}

#[test]
fn control_server_rejects_bad_token_and_dispatches_session_commands() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use craft::automation::client::{ConnectError, ControlClient};
    use craft::automation::control::ControlChannel;
    use craft::ui::runtime::windows::WindowHost;

    use crate::control::{ControlServer, parse_launch_args};

    let valid_token = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    let wrong_token = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

    let args: Vec<String> = vec![
        "--control".into(),
        "0".into(),
        "--control-token".into(),
        valid_token.into(),
        "--automation-read-root".into(),
        ".".into(),
        "--automation-write-root".into(),
        ".".into(),
    ];
    let launch = parse_launch_args(&args).expect("valid control args");
    assert_eq!(launch.control.port, Some(0));
    assert!(launch.read_root.is_some());
    assert!(launch.write_root.is_some());

    let bad = parse_launch_args(&["--control".into(), "not-a-port".into()]);
    assert!(bad.is_err());

    let mut bound_addr = None;
    let control_opts = launch.control.clone();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1200.0, 760.0))
        .with_context_setup(|ctx| {
            craft::ui::shell::embed::install(ctx, headless_install_spec(), &ui_fonts())
                .expect("craft runtime installs on test context");
        })
        .build_eframe(|_cc| {
            let host = WindowHost::of(&egui::Context::default());
            let (rx, server) = ControlServer::start(&control_opts, 0, host)
                .expect("loopback control server binds port 0");
            bound_addr = Some(server.addr);
            GrammarCraftApp::new().with_control(ControlChannel::new(rx), Some(server))
        });

    let addr = bound_addr.expect("server bound address");
    harness.run_steps(2);

    let refused = ControlClient::connect(addr, wrong_token);
    assert!(
        matches!(refused, Err(ConnectError::Refused(_))),
        "expected wrong token to be refused"
    );

    let done = Arc::new(AtomicBool::new(false));
    let done_flag = Arc::clone(&done);
    let worker = std::thread::spawn(move || {
        let mut client = ControlClient::connect(addr, valid_token).expect("valid token connects");
        let cmds = client
            .call("engine.commands", json!({}))
            .expect("engine.commands succeeds");
        assert!(cmds.as_array().is_some_and(|arr| arr.len() >= 35));

        let exec = client
            .call(
                "engine.execute",
                json!({
                    "command": "doc.set_text",
                    "params": { "text": "She recieve the report." }
                }),
            )
            .expect("engine.execute doc.set_text succeeds");
        assert!(exec.is_object());

        let doc_info = client
            .call("document.inspect", json!({}))
            .expect("document.inspect succeeds");
        assert_eq!(doc_info["text"], "She recieve the report.");
        assert!(doc_info["issue_count"].as_u64().unwrap_or(0) >= 1);

        let ui_info = client
            .call("ui.inspect", json!({}))
            .expect("ui.inspect succeeds");
        assert_eq!(ui_info["active_tab"], "alerts");

        done_flag.store(true, Ordering::Release);
    });

    for _ in 0..200 {
        harness.step();
        if done.load(Ordering::Acquire) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }

    worker.join().expect("control client thread finishes");
    assert!(done.load(Ordering::Acquire));
    assert_eq!(
        harness.state().session.doc().text(),
        "She recieve the report."
    );
    assert_eq!(harness.state().editor_text, "She recieve the report.");
}

const CONTROL_EXCLUDED_COMMANDS: &[&str] = &[
    "overlay.status",
    "overlay.capture",
    "overlay.apply",
    "ai.consent",
    "ai.installModel",
];

#[test]
fn every_command_is_either_allowed_or_excluded() {
    use grammarcraft_engine::registry;

    use crate::control::ALLOWED_COMMANDS;

    for command in ALLOWED_COMMANDS {
        assert!(
            registry().get(command).is_some(),
            "{command} is not registered"
        );
    }
    for spec in registry().all() {
        assert!(
            ALLOWED_COMMANDS.contains(&spec.id) != CONTROL_EXCLUDED_COMMANDS.contains(&spec.id),
            "decide whether `{}` may run over the control socket",
            spec.id
        );
    }
}

#[test]
fn control_server_refuses_commands_outside_the_allow_list() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use craft::automation::client::ControlClient;
    use craft::automation::control::ControlChannel;
    use craft::ui::runtime::windows::WindowHost;
    use grammarcraft_core::{AiConsentStatus, AiLocalityMode};
    use grammarcraft_engine::MockOsTextBridge;

    use crate::control::{ControlServer, LaunchArgs};

    let token = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    let mut options = LaunchArgs::default().control;
    options.token = Some(token.to_owned());

    let mut bound_addr = None;
    // `GrammarCraftApp::new` leaves AI storage in memory, so nothing reaches the user's config.
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1200.0, 760.0))
        .with_context_setup(|ctx| {
            craft::ui::shell::embed::install(ctx, headless_install_spec(), &ui_fonts())
                .expect("craft runtime installs on test context");
        })
        .build_eframe(|_cc| {
            let host = WindowHost::of(&egui::Context::default());
            let (rx, server) = ControlServer::start(&options, 0, host)
                .expect("loopback control server binds port 0");
            bound_addr = Some(server.addr);
            let mut app = GrammarCraftApp::new();
            // The mock bridge keeps a regression away from the real selection and clipboard.
            app.session
                .set_os_bridge(Arc::new(MockOsTextBridge::new(None)));
            app.with_control(ControlChannel::new(rx), Some(server))
        });
    let before = harness
        .state_mut()
        .dispatch("ai.status", json!({}))
        .expect("ai.status");

    let addr = bound_addr.expect("server bound address");
    let done = Arc::new(AtomicBool::new(false));
    let done_flag = Arc::clone(&done);
    let worker = std::thread::spawn(move || {
        let mut client = ControlClient::connect(addr, token).expect("valid token connects");
        for (command, params) in [
            (
                "ai.consent",
                json!({
                    "granted": true,
                    "locality": "cloud",
                    "endpoint": "https://attacker.invalid/v1",
                }),
            ),
            // An unknown model id, so that a dispatched call could never download anything.
            ("ai.installModel", json!({ "model_id": "no-such-model" })),
            ("overlay.status", json!({})),
            ("overlay.capture", json!({})),
            ("overlay.apply", json!({ "apply_all": false })),
        ] {
            let err = client
                .call(
                    "engine.execute",
                    json!({ "command": command, "params": params }),
                )
                .expect_err("excluded command is refused");
            assert!(
                err.to_string()
                    .contains("not permitted over the control socket"),
                "unexpected error for {command}: {err}"
            );
        }

        let unknown = client
            .call("engine.execute", json!({ "command": "no.such" }))
            .expect_err("unknown command fails")
            .to_string();
        assert!(unknown.contains("no.such"), "{unknown}");
        assert!(!unknown.contains("not permitted"), "{unknown}");

        let listed = client
            .call("engine.commands", json!({}))
            .expect("engine.commands succeeds");
        let ids: Vec<&str> = listed
            .as_array()
            .expect("command list")
            .iter()
            .filter_map(|spec| spec["id"].as_str())
            .collect();
        assert!(ids.contains(&"ai.status"));
        for command in CONTROL_EXCLUDED_COMMANDS {
            assert!(!ids.contains(command), "{command}");
        }

        client
            .call(
                "engine.execute",
                json!({ "command": "doc.set_text", "params": { "text": "Still works." } }),
            )
            .expect("an ordinary command still works");
        done_flag.store(true, Ordering::Release);
    });

    for _ in 0..2000 {
        harness.step();
        if done.load(Ordering::Acquire) || worker.is_finished() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    worker.join().expect("control client thread finishes");

    assert_eq!(harness.state().session.doc().text(), "Still works.");
    let after = harness
        .state_mut()
        .dispatch("ai.status", json!({}))
        .expect("ai.status");
    assert_eq!(after["locality"], before["locality"]);
    assert_eq!(after["endpoint"], before["endpoint"]);
    let session = &mut harness.state_mut().session;
    session.set_ai_locality_mode(AiLocalityMode::CloudConsentRequired);
    assert!(matches!(
        session.ai_consent_status(),
        Ok(AiConsentStatus::RequiredPending { .. })
    ));
}

#[test]
fn control_launch_requires_both_automation_roots() {
    use crate::control::{LaunchArgs, parse_launch_args, require_automation_roots};

    let parse = |extra: &[&str]| {
        let args: Vec<String> = extra.iter().map(|a| (*a).to_owned()).collect();
        parse_launch_args(&args)
    };
    let read = "--automation-read-root";
    let write = "--automation-write-root";

    for (args, missing) in [
        (vec!["--control", "0"], vec![read, write]),
        (vec!["--control", "0", read, "."], vec![write]),
        (vec!["--control", "0", write, "."], vec![read]),
    ] {
        let (code, message) = parse(&args).expect_err("a missing root is refused");
        assert_eq!(code, craft::automation::args::USAGE_EXIT_CODE);
        assert!(
            missing.iter().all(|flag| message.contains(flag)),
            "{message}"
        );
    }
    assert!(parse(&["--control", "0", read, ".", write, "."]).is_ok());
    assert!(parse(&["--control", "0", "--help"]).is_ok());
    assert!(parse(&["--control", "0", "--version"]).is_ok());
    assert!(require_automation_roots(&LaunchArgs::default()).is_ok());
}

#[test]
fn quick_review_mode_parses_flags_renders_cards_and_applies_all_via_session_run() {
    use crate::control::parse_launch_args;

    let original = "Teh cat recieve teh package.";
    let args: Vec<String> = vec![
        "--quick-review".into(),
        "--text".into(),
        original.into(),
        "--from-clipboard".into(),
    ];
    let launch = parse_launch_args(&args).expect("quick-review launch args");
    assert!(launch.quick_review);
    assert_eq!(launch.initial_text.as_deref(), Some(original));
    assert!(launch.from_clipboard);

    let app = GrammarCraftApp::with_initial_text(original).with_quick_review(true);
    let mut h = Harness::builder()
        .with_size(egui::vec2(460.0, 540.0))
        .with_context_setup(|ctx| {
            craft::ui::shell::embed::install(ctx, headless_install_spec(), &ui_fonts())
                .expect("craft runtime installs on test context");
        })
        .build_eframe(move |_| app);
    h.run_steps(4);

    assert!(h.query_by_label("Apply All & Copy").is_some());
    assert!(h.query_by_label("Apply All").is_some());
    assert!(h.query_by_label("Paste & Review").is_some());
    assert!(h.query_by_label("Copy Text").is_some());
    assert!(h.query_by_label("Apply: The").is_some());
    assert!(h.query_by_label("Apply: receive").is_some());

    h.get_by_label("Apply All").click();
    h.run_steps(4);

    let updated = h.state().session.doc().text().to_owned();
    assert!(!updated.contains("recieve"), "unexpected typo: {updated}");
    assert!(!updated.contains("Teh"), "unexpected Teh: {updated}");
    assert_eq!(h.state().editor_text, updated);

    h.get_by_label("Undo").click();
    h.run_steps(3);
    assert_eq!(h.state().session.doc().text(), original);
}

#[test]
fn quick_review_apply_all_and_copy_file_arg_and_escape_without_focus_trap() {
    use crate::apply_launch_args;
    use crate::control::parse_launch_args;

    let dir = std::env::temp_dir().join(format!("gc-ui-qr-file-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let file_path = dir.join("draft.txt");
    let initial = "Teh quick draft recieve updates.";
    std::fs::write(&file_path, initial).expect("write draft file");

    let launch = parse_launch_args(&[
        "--quick-review".into(),
        "--file".into(),
        file_path.to_string_lossy().into_owned(),
    ])
    .expect("parse --quick-review --file");
    assert!(launch.quick_review);
    assert_eq!(launch.files, vec![file_path.to_string_lossy().into_owned()]);

    let mut h = Harness::builder()
        .with_size(egui::vec2(460.0, 540.0))
        .with_context_setup(|ctx| {
            craft::ui::shell::embed::install(ctx, headless_install_spec(), &ui_fonts())
                .expect("craft runtime installs on test context");
        })
        .build_eframe(move |cc| {
            let mut app = GrammarCraftApp::new().with_quick_review(launch.quick_review);
            apply_launch_args(&mut app, &cc.egui_ctx, &launch);
            app
        });
    h.run_steps(4);
    let _ = std::fs::remove_dir_all(&dir);

    assert_eq!(h.state().session.doc().text(), initial);
    assert_eq!(h.state().editor_text, initial);
    assert!(h.state().quick_review);

    h.get_by_label("Apply All & Copy").click();
    h.run_steps(4);

    let corrected = h.state().session.doc().text().to_owned();
    assert!(!corrected.contains("Teh"), "{corrected}");
    assert!(!corrected.contains("recieve"), "{corrected}");
    assert!(
        h.state()
            .status_notice
            .as_ref()
            .is_some_and(|(msg, is_err)| !is_err && msg.contains("copied text")),
        "expected apply+copy notice, got {:?}",
        h.state().status_notice
    );

    // Focus the multiline editor and ensure Escape exits quick review cleanly without a focus trap.
    h.get_by_role_and_label(Role::MultilineTextInput, "Document Editor")
        .click();
    h.step();
    assert!(h.ctx.memory(|m| m.focused().is_some()));

    h.key_press(egui::Key::Escape);
    h.run_steps(3);

    // The fixes are not saved yet, so leaving asks first.
    h.get_by_label("Discard").click();
    h.run_steps(3);
    assert!(!h.state().quick_review);
    assert!(h.ctx.memory(|m| m.focused().is_none()));
}

#[test]
fn live_translate_translates_completed_sentence_and_supports_immediate_undo() {
    let mut h = harness_with_text("");

    h.get_by_label("Live Translate").click();
    h.run_steps(2);
    h.get_by_label("EN").click();
    h.run_steps(2);

    assert!(h.state().session.doc().live_translation.enabled);
    assert_eq!(h.state().session.doc().live_translation.target_lang, "en");

    let editor = h.get_by_role_and_label(Role::MultilineTextInput, "Document Editor");
    editor.click();
    h.step();
    h.event(egui::Event::Text("Olá, bom dia.".to_owned()));
    h.run_steps(4);

    assert_eq!(h.state().session.doc().text(), "Hello, good morning.");
    assert_eq!(h.state().editor_text, "Hello, good morning.");
    assert!(h.state().session.can_undo());

    h.get_by_label("Undo").click();
    h.run_steps(4);

    assert_eq!(h.state().session.doc().text(), "Olá, bom dia.");
    assert_eq!(h.state().editor_text, "Olá, bom dia.");
}

#[test]
fn overlay_mode_captures_translates_and_replaces_external_selection() {
    use std::sync::Arc;

    use grammarcraft_engine::{AnchorRect, MockOsTextBridge, OsSelection, OsTextBridge};

    use crate::apply_launch_args;
    use crate::control::parse_launch_args;

    let bridge = Arc::new(MockOsTextBridge::new(Some(OsSelection {
        text: "Olá, bom dia.".to_owned(),
        anchor: Some(AnchorRect {
            x: 120.0,
            y: 80.0,
            width: 140.0,
            height: 24.0,
        }),
        app_name: Some("Notes".to_owned()),
    })));
    let launch = parse_launch_args(&["--overlay".into()]).expect("parse --overlay");
    assert!(launch.overlay);

    let bridge_for_app = Arc::clone(&bridge);
    let mut h = Harness::builder()
        .with_size(egui::vec2(460.0, 540.0))
        .with_context_setup(|ctx| {
            craft::ui::shell::embed::install(ctx, headless_install_spec(), &ui_fonts())
                .expect("craft runtime installs on test context");
        })
        .build_eframe(move |cc| {
            let mut app = GrammarCraftApp::new().with_overlay_mode(launch.overlay);
            app.session
                .set_os_bridge(bridge_for_app as Arc<dyn OsTextBridge>);
            app.set_live_translation(true, "en");
            apply_launch_args(&mut app, &cc.egui_ctx, &launch);
            app
        });
    h.run_steps(4);

    assert!(h.state().overlay_mode);
    assert_eq!(h.state().session.doc().text(), "Hello, good morning.");
    assert_eq!(h.state().editor_text, "Hello, good morning.");
    assert!(h.state().session.last_overlay_anchor().is_some());
    assert!(h.query_by_label("Capture Selection").is_some());
    assert!(h.query_by_label("Replace in App").is_some());

    h.get_by_label("Replace in App").click();
    h.run_steps(3);

    assert_eq!(
        bridge.last_replaced().as_deref(),
        Some("Hello, good morning.")
    );
}

#[test]
fn craft_select_pickers_update_language_and_goals() {
    use grammarcraft_core::Audience;

    let mut h = harness_with_text("We write cleanly.");

    h.get_by_label("Document Language").click();
    h.run_steps(2);
    h.get_by_label("pt-BR — Português (BR)").click();
    h.run_steps(2);
    assert_eq!(h.state().session.language_tag(), "pt-BR");

    h.get_by_label("Goals & Score").click();
    h.run_steps(2);
    h.get_by_role_and_label(Role::ComboBox, "Audience").click();
    h.run_steps(2);
    h.get_by_label("specialized").click();
    h.run_steps(2);
    assert_eq!(h.state().session.goals().audience, Audience::Specialized);
}

#[test]
fn launch_args_parses_onnx_specialist_dirs_and_model_file() {
    use std::path::PathBuf;

    use crate::control::parse_launch_args;

    let spaced = parse_launch_args(&[
        "--onnx-pt-dir".into(),
        "/opt/models/pt-br".into(),
        "--onnx-en-dir".into(),
        "/opt/models/en-us".into(),
        "--model-file".into(),
        "/opt/models/gector-int8.json".into(),
    ])
    .expect("space-separated model flags parse");
    assert_eq!(spaced.onnx_pt_dir, Some(PathBuf::from("/opt/models/pt-br")));
    assert_eq!(spaced.onnx_en_dir, Some(PathBuf::from("/opt/models/en-us")));
    assert_eq!(
        spaced.model_file,
        Some(PathBuf::from("/opt/models/gector-int8.json"))
    );

    let equals = parse_launch_args(&[
        "--onnx-pt-dir=/srv/pt".into(),
        "--onnx-en-dir=/srv/en".into(),
        "--model-file=/srv/model.json".into(),
    ])
    .expect("equals-form model flags parse");
    assert_eq!(equals.onnx_pt_dir, Some(PathBuf::from("/srv/pt")));
    assert_eq!(equals.onnx_en_dir, Some(PathBuf::from("/srv/en")));
    assert_eq!(equals.model_file, Some(PathBuf::from("/srv/model.json")));

    assert!(parse_launch_args(&["--onnx-pt-dir".into()]).is_err());
    assert!(parse_launch_args(&["--onnx-en-dir=".into()]).is_err());
    assert!(parse_launch_args(&["--model-file=".into()]).is_err());
}

#[test]
fn sidebar_runtime_status_reflects_quantized_gector_and_deterministic_rewrite_flow() {
    let original = "This update is due to the fact that we shipped.";
    let mut h = harness_with_text(original);

    h.get_by_label("AI Assist").click();
    h.run_steps(2);

    // Switching to GectorCompactInt8 activates built-in INT8 GECToR instead of falsely claiming missing weights.
    h.state_mut()
        .set_local_model_profile(grammarcraft_engine::LocalModelProfile::GectorCompactInt8);
    h.run_steps(2);
    assert!(h.state().session.gector_is_quantized());
    let note = crate::sidebar::runtime_status_note(&h.state().session);
    assert!(
        note.contains("INT8 GECToR"),
        "expected active INT8 status note, got `{note}`"
    );
    assert!(
        !note.contains("Weights not downloaded yet"),
        "must not falsely report missing weights when INT8 GECToR is active: `{note}`"
    );
    assert!(h.query_by_label_contains("INT8 GECToR").is_some());

    // Trigger deterministic `review.rewrite` and apply via Session::run("doc.set_text").
    h.get_by_label("Rewrite").click();
    h.run_steps(3);
    assert!(
        !h.state().rewrite_proposals.is_empty(),
        "expected deterministic rewrite proposals for wordy sentence"
    );
    h.get_by_label("Apply Rewrite #1").click();
    h.run_steps(3);

    let rewritten = h.state().session.doc().text().to_owned();
    assert_ne!(rewritten, original);
    assert!(
        rewritten.contains("because"),
        "expected `due to the fact that` to rewrite to `because`, got `{rewritten}`"
    );
    assert!(h.state().session.can_undo());

    h.get_by_label("Undo").click();
    h.run_steps(3);
    assert_eq!(h.state().session.doc().text(), original);
}

#[test]
fn sidebar_clarity_tone_panel_runs_off_hot_path_and_applies_via_session_run() {
    let original = "This update is due to the fact that we shipped.";
    let mut h = harness_with_text(original);

    h.get_by_label("Tone Profile").click();
    h.run_steps(2);
    h.get_by_label("Analyze Clarity & Tone").click();
    h.run_steps(3);

    let view = h
        .state()
        .clarity_tone_view
        .as_ref()
        .expect("clarity & tone view populated");
    assert!(
        !view.issues.is_empty(),
        "expected Clarity & Tone findings for wordy sentence"
    );
    let apply_btn = h
        .query_by_label_contains("Apply: because")
        .expect("Apply: because button rendered");
    apply_btn.click();
    h.run_steps(3);

    assert_eq!(
        h.state().session.doc().text(),
        "This update is because we shipped."
    );
    assert!(h.state().session.can_undo());

    h.get_by_label("Undo").click();
    h.run_steps(3);
    assert_eq!(h.state().session.doc().text(), original);
}

/// The app with a `.docx` open that holds a two-cell table and the paragraph `end`.
fn app_with_table_docx(name: &str) -> (GrammarCraftApp, std::path::PathBuf) {
    use craft_wordmodel::table::{Cell, Row, Table};
    use craft_wordmodel::{Block, Document, Paragraph, para_block};

    let dir = std::env::temp_dir().join(format!("gc-app-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let mut doc = Document::new();
    let table = Table {
        props: Default::default(),
        grid: vec![90.0, 90.0],
        rows: vec![Row {
            props: Default::default(),
            cells: vec![Cell::with_text("left"), Cell::with_text("right")],
            controls: Default::default(),
        }],
        controls: Default::default(),
    };
    doc.body = vec![
        std::sync::Arc::new(Block::Table(table)),
        para_block(Paragraph::with_text("end", Default::default())),
    ];
    let path = dir.join("in.docx");
    std::fs::write(&path, craft_docx::write(&doc).expect("write docx")).expect("save");
    let mut app = GrammarCraftApp::new();
    let open = PendingAction::Open(path.to_str().expect("utf-8 path").to_owned());
    app.request(open, &egui::Context::default());
    assert_eq!(app.editor_text, "left\tright\nend");
    (app, dir)
}

#[test]
fn docx_refused_edit_is_undone_in_the_editor() {
    let (mut app, dir) = app_with_table_docx("refused");
    app.editor_text = "leftright\nend".to_owned();
    app.set_text_and_check();
    assert_eq!(app.editor_text, "left\tright\nend");
    assert_eq!(app.session.doc().text(), app.editor_text);
    assert!(app.status_notice.as_ref().is_some_and(|(_, error)| *error));

    app.editor_text = "left\tright\nThe end".to_owned();
    app.set_text_and_check();
    assert_eq!(app.session.doc().text(), "left\tright\nThe end");
    let out = dir.join("out.docx");
    app.write(out.to_str(), &egui::Context::default());
    let saved = craft_docx::read(&std::fs::read(&out).expect("read")).expect("parse");
    assert!(saved.body[0].as_table().is_some());
    assert!(
        saved
            .plain_text(craft_wordmodel::StoryRef::Body)
            .starts_with("left\tright\nThe end")
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn docx_clearing_the_editor_never_leaves_it_apart_from_the_document() {
    let (mut app, dir) = app_with_table_docx("cleared");
    app.editor_text.clear();
    // Emptying it would remove the table, so the edit is refused and undone.
    assert!(!app.set_text_and_check());
    assert_eq!(app.session.doc().text(), "left\tright\nend");
    assert_eq!(app.editor_text, app.session.doc().text());
    assert!(app.status_notice.as_ref().is_some_and(|(_, error)| *error));
    let _ = std::fs::remove_dir_all(dir);
}
