use craft::theme::Variant;
use craft::theme::variant::{Emphasis, Tone};
use craft::ui::choice::Checkbox;
use craft::ui::contract::{Bind, Entry, Props as _, Show as _, Sizing};
use craft::ui::display::{Badge, Divider, Progress};
use craft::ui::pickers::Select;
use craft::ui::text::TextField;
use grammarcraft_core::{
    AiConsentStatus, AiDiffOp, AiLocalityMode, AiMode, CitationStyle, Issue, IssueCategory,
    ReadabilityLevel, StyleRuleKind, ToneSignal, WritingGoals,
};
use serde_json::{Value, json};

use crate::state::{
    GrammarCraftApp, PaneFocusTarget, SidebarTab, StyleRuleDraftKind, craft_button, primary_button,
};
use crate::theme_bridge::category_style;

const CATEGORY_FILTERS: [(Option<IssueCategory>, &str); 6] = [
    (None, "All"),
    (Some(IssueCategory::SpellingAndGrammar), "Grammar"),
    (Some(IssueCategory::ClarityAndConciseness), "Clarity"),
    (Some(IssueCategory::StyleAndVocabulary), "Style"),
    (Some(IssueCategory::ToneAndAppropriateness), "Tone"),
    (Some(IssueCategory::StyleGuide), "Guide"),
];

pub fn show(app: &mut GrammarCraftApp, ui: &mut egui::Ui) {
    show_tab_strip(app, ui);
    Divider::horizontal().show(ui);

    egui::ScrollArea::vertical()
        .id_salt("sidebar_scroll")
        .show(ui, |ui| match app.active_tab {
            SidebarTab::Alerts => show_alerts_tab(app, ui),
            SidebarTab::GoalsAndScore => show_goals_tab(app, ui),
            SidebarTab::Tone => show_tone_tab(app, ui),
            SidebarTab::StyleAndSnippets => show_style_snippets_tab(app, ui),
            SidebarTab::AiAssist => show_ai_assist_tab(app, ui),
            SidebarTab::CitationsAndSimilarity => show_citations_similarity_tab(app, ui),
        });
}

fn show_tab_strip(app: &mut GrammarCraftApp, ui: &mut egui::Ui) {
    let tabs = [
        (
            SidebarTab::Alerts,
            format!("Alerts ({})", app.issues().len()),
        ),
        (SidebarTab::GoalsAndScore, "Goals & Score".to_owned()),
        (SidebarTab::Tone, "Tone Profile".to_owned()),
        (SidebarTab::StyleAndSnippets, "Style & Snippets".to_owned()),
        (SidebarTab::AiAssist, "AI Assist".to_owned()),
        (
            SidebarTab::CitationsAndSimilarity,
            "Citations & Similarity".to_owned(),
        ),
    ];
    ui.horizontal_wrapped(|ui| {
        for (idx, (tab, label)) in tabs.into_iter().enumerate() {
            let active = app.active_tab == tab;
            let btn = if active {
                primary_button(ui, label, true)
            } else {
                craft_button(ui, label, true)
            };
            if idx == 0 && app.focus_request == Some(PaneFocusTarget::Sidebar) {
                btn.response.request_focus();
                app.focus_request = None;
            }
            if btn.clicked() {
                app.active_tab = tab;
            }
        }
    });
}

fn show_alerts_tab(app: &mut GrammarCraftApp, ui: &mut egui::Ui) {
    show_category_filters(app, ui);
    ui.add_space(app.colors.space_inline);

    let filtered: Vec<Issue> = app
        .issues()
        .iter()
        .filter(|issue| app.category_filter.is_none_or(|c| issue.category == c))
        .cloned()
        .collect();

    if filtered.is_empty() {
        ui.label("No open alerts in this category.");
        return;
    }

    for issue in &filtered {
        show_issue_card(app, ui, issue);
        ui.add_space(app.colors.space_inline);
    }
}

fn show_category_filters(app: &mut GrammarCraftApp, ui: &mut egui::Ui) {
    ui.horizontal_wrapped(|ui| {
        for (cat, label) in CATEGORY_FILTERS {
            let selected = app.category_filter == cat;
            let btn = if selected {
                primary_button(ui, label, true)
            } else {
                craft_button(ui, label, true)
            };
            if btn.clicked() {
                app.category_filter = cat;
            }
        }
    });
}

pub(crate) fn show_issue_card(app: &mut GrammarCraftApp, ui: &mut egui::Ui, issue: &Issue) {
    let style = category_style(issue.category, issue.severity, &app.colors);
    let selected = app.selected_issue_id == Some(issue.id.get());
    let stroke_color = if selected {
        app.colors.accent
    } else {
        app.colors.border
    };
    let excerpt = issue
        .span
        .slice(app.session.doc().text())
        .unwrap_or("")
        .to_owned();
    let single_word = !excerpt.trim().is_empty() && !excerpt.trim().contains(char::is_whitespace);

    egui::Frame::group(ui.style())
        .stroke(egui::Stroke::new(
            if selected {
                app.colors.stroke_thick
            } else {
                app.colors.stroke_thin
            },
            stroke_color,
        ))
        .fill(if selected {
            app.colors.accent_soft
        } else {
            app.colors.bg_raised
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                Badge::new(format!("{} {}", style.severity_badge, style.category_label))
                    .variant(Variant::look(Emphasis::Soft, Tone::Info))
                    .show(ui);
                if craft_button(ui, format!("Select `{excerpt}`"), true).clicked() {
                    app.select_issue(issue.id.get(), (issue.span.start(), issue.span.end()));
                }
            });
            ui.strong(&issue.title);
            ui.label(&issue.explanation);

            show_issue_actions(app, ui, issue, &excerpt, single_word);
        });
}

fn show_issue_actions(
    app: &mut GrammarCraftApp,
    ui: &mut egui::Ui,
    issue: &Issue,
    excerpt: &str,
    single_word: bool,
) {
    let issue_id = issue.id.get();
    ui.horizontal_wrapped(|ui| {
        for (idx, rep) in issue.replacements.iter().take(3).enumerate() {
            let label = if idx == 0 {
                format!("Apply: {}", rep.text)
            } else {
                rep.text.clone()
            };
            let btn = if idx == 0 {
                primary_button(ui, label, true)
            } else {
                craft_button(ui, label, true)
            };
            if btn.clicked() {
                app.apply_suggestion(issue_id, idx);
            }
        }
        if craft_button(ui, "Dismiss Once", true).clicked() {
            app.dismiss_once(issue_id);
        }
        if craft_button(ui, "Dismiss Document", true).clicked() {
            app.dismiss_document(issue_id);
        }
        if single_word && craft_button(ui, "Add to Dictionary", true).clicked() {
            app.add_word_to_dictionary(excerpt);
        }
    });
}

fn show_goals_tab(app: &mut GrammarCraftApp, ui: &mut egui::Ui) {
    ui.heading("Writing Goals");
    let current = *app.session.goals();
    let mut updated = current;

    show_goal_selectors(&mut updated, ui);
    ui.add_space(app.colors.space_inline);
    Checkbox::new(Bind::bound(&mut updated.inclusive_language))
        .label("Inclusive language (opt-in)")
        .show(ui);
    if updated != current {
        app.set_goals(updated);
    }

    ui.add_space(app.colors.space_section);
    Divider::horizontal().show(ui);
    ui.heading("Writing Score");
    let score = app.writing_score();
    ui.strong(format!("Overall: {} / 100", score.score));
    ui.label(format!(
        "Spelling & Grammar: {} | Clarity: {} | Style: {} | Tone: {} | Style Guide: {}",
        score.breakdown.spelling_and_grammar,
        score.breakdown.clarity_and_conciseness,
        score.breakdown.style_and_vocabulary,
        score.breakdown.tone_and_appropriateness,
        score.breakdown.style_guide,
    ));

    ui.add_space(app.colors.space_section);
    Divider::horizontal().show(ui);
    ui.heading("Readability & Stats");
    let r = app.readability();
    let stats = app.session.doc().stats();
    ui.label(format!("Level: {}", readability_label(r.level)));
    ui.label(format!("Flesch Reading Ease: {:.1}", r.flesch_reading_ease));
    ui.label(format!(
        "Flesch-Kincaid Grade: {:.1}",
        r.flesch_kincaid_grade
    ));
    ui.label(format!("Gulpease Index: {:.1}", r.gulpease_index));
    ui.label(format!(
        "Reading time: {:.1} min | Speaking time: {:.1} min",
        r.reading_minutes, r.speaking_minutes
    ));
    ui.label(format!(
        "Words: {} | Sentences: {} | Paragraphs: {}",
        stats.words, stats.sentences, stats.paragraphs
    ));
}

fn show_goal_selectors(goals: &mut WritingGoals, ui: &mut egui::Ui) {
    let aud_entries: Vec<_> = GrammarCraftApp::audiences()
        .into_iter()
        .map(|aud| Entry::new(aud, aud.as_str()))
        .collect();
    let form_entries: Vec<_> = GrammarCraftApp::formalities()
        .into_iter()
        .map(|form| Entry::new(form, form.as_str()))
        .collect();
    let ctx_entries: Vec<_> = GrammarCraftApp::contexts()
        .into_iter()
        .map(|ctx| Entry::new(ctx, ctx.as_str()))
        .collect();
    let purp_entries: Vec<_> = GrammarCraftApp::purposes()
        .into_iter()
        .map(|purp| Entry::new(purp, purp.as_str()))
        .collect();

    egui::Grid::new("goals_grid")
        .num_columns(2)
        .spacing([8.0, 6.0])
        .show(ui, |ui| {
            ui.label("Audience");
            Select::new("Audience", Bind::bound(&mut goals.audience), &aud_entries).show(ui);
            ui.end_row();

            ui.label("Formality");
            Select::new(
                "Formality",
                Bind::bound(&mut goals.formality),
                &form_entries,
            )
            .show(ui);
            ui.end_row();

            ui.label("Context");
            Select::new("Context", Bind::bound(&mut goals.context), &ctx_entries).show(ui);
            ui.end_row();

            ui.label("Purpose");
            Select::new("Purpose", Bind::bound(&mut goals.purpose), &purp_entries).show(ui);
            ui.end_row();
        });
}

fn show_tone_tab(app: &mut GrammarCraftApp, ui: &mut egui::Ui) {
    ui.heading("Detected Tone");
    let tone = app.tone_profile();
    if tone.dominant.is_empty() {
        ui.label("Write at least a sentence to detect dominant tones.");
    } else {
        for signal in &tone.dominant {
            show_tone_signal(app, ui, signal);
            ui.add_space(app.colors.space_inline);
        }
    }

    ui.add_space(app.colors.space_section);
    Divider::horizontal().show(ui);
    show_clarity_tone_section(app, ui);
}

fn show_clarity_tone_section(app: &mut GrammarCraftApp, ui: &mut egui::Ui) {
    ui.heading("Clarity & Tone");
    ui.small("Optional off-hot-path clarity, tone, formality, and regional checks.");
    Checkbox::new(Bind::bound(&mut app.clarity_include_regional))
        .label("Regional variants (PT-BR / PT-PT)")
        .show(ui);
    ui.add_space(app.colors.space_tight);
    let has_doc = !app.session.doc().is_empty();
    if primary_button(ui, "Analyze Clarity & Tone", has_doc).clicked() {
        app.run_clarity_tone_analysis();
    }
    let Some(view) = app.clarity_tone_view.clone() else {
        return;
    };
    ui.add_space(app.colors.space_inline);
    Badge::new(format!(
        "{} finding(s) ({})",
        view.issues.len(),
        view.language
    ))
    .variant(Variant::look(Emphasis::Soft, Tone::Info))
    .show(ui);
    if view.issues.is_empty() {
        ui.label("No clarity or tone suggestions found.");
        return;
    }
    for (idx, item) in view.issues.iter().enumerate() {
        ui.add_space(app.colors.space_tight);
        show_clarity_tone_card(app, ui, idx, item);
    }
}

fn show_clarity_tone_card(
    app: &mut GrammarCraftApp,
    ui: &mut egui::Ui,
    idx: usize,
    item: &crate::state::ClarityToneItem,
) {
    egui::Frame::group(ui.style())
        .fill(app.colors.bg_raised)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                Badge::new(item.category.clone())
                    .variant(Variant::look(Emphasis::Soft, Tone::Info))
                    .show(ui);
                if craft_button(ui, format!("Select `{}`", item.excerpt), true).clicked() {
                    app.select_tone_span((item.start, item.end));
                }
            });
            ui.strong(&item.title);
            if !item.explanation.is_empty() {
                ui.label(&item.explanation);
            }
            if !item.replacements.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    for (rep_idx, rep) in item.replacements.iter().take(3).enumerate() {
                        let btn = if rep_idx == 0 {
                            primary_button(ui, format!("Apply: {rep}"), true)
                        } else {
                            craft_button(ui, rep.clone(), true)
                        };
                        if btn.clicked() {
                            app.apply_clarity_tone_replacement(idx, rep_idx);
                        }
                    }
                });
            }
        });
}

fn show_tone_signal(app: &mut GrammarCraftApp, ui: &mut egui::Ui, signal: &ToneSignal) {
    egui::Frame::group(ui.style())
        .fill(app.colors.bg_raised)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.strong(signal.kind.as_str());
                ui.label(format!("{}%", signal.strength));
            });
            Progress::new(f32::from(signal.strength) / 100.0)
                .sizing(Sizing::FillWidth)
                .show(ui);
            ui.horizontal_wrapped(|ui| {
                for (idx, span) in signal.evidence_spans.iter().enumerate() {
                    let excerpt = span.slice(app.session.doc().text()).unwrap_or("span");
                    let label = format!("Evidence #{}: `{excerpt}`", idx + 1);
                    if craft_button(ui, label, true).clicked() {
                        app.select_tone_span((span.start(), span.end()));
                    }
                }
            });
        });
}

fn show_style_snippets_tab(app: &mut GrammarCraftApp, ui: &mut egui::Ui) {
    ui.heading("Style Guide Rules");
    show_style_presets_and_io(app, ui);
    ui.add_space(app.colors.space_inline);
    show_style_form(app, ui);
    ui.add_space(app.colors.space_inline);
    let rules = app.session.style_guide().rules().to_vec();
    if rules.is_empty() {
        ui.label("No style rules configured.");
    } else {
        for rule in &rules {
            ui.horizontal_wrapped(|ui| {
                let desc = match &rule.kind {
                    StyleRuleKind::PreferredTerm {
                        discouraged,
                        preferred,
                        ..
                    } => format!("{}: `{discouraged}` -> `{preferred}`", rule.id),
                    StyleRuleKind::BrandCasing { exact, .. } => {
                        format!("{}: exact `{exact}`", rule.id)
                    }
                    StyleRuleKind::PatternRule { pattern, .. } => {
                        format!("{}: /{pattern}/", rule.id)
                    }
                };
                ui.label(desc);
                if craft_button(ui, format!("Remove {}", rule.id), true).clicked() {
                    app.remove_style_rule(&rule.id);
                }
            });
        }
    }

    ui.add_space(app.colors.space_section);
    Divider::horizontal().show(ui);
    ui.heading("Snippets");
    show_snippet_form(app, ui);
    ui.add_space(app.colors.space_inline);
    ui.horizontal(|ui| {
        ui.label("Vars (k=v, ...):");
        TextField::new(
            "Snippet Variables",
            Bind::bound(&mut app.snippet_draft.expand_vars),
        )
        .show(ui);
    });
    let snippets: Vec<_> = app.session.snippets().list().into_iter().cloned().collect();
    if snippets.is_empty() {
        ui.label("No snippets saved.");
    } else {
        for snippet in &snippets {
            ui.horizontal_wrapped(|ui| {
                ui.strong(&snippet.prefix);
                ui.label(&snippet.title);
                if primary_button(ui, format!("Insert {}", snippet.prefix), true).clicked() {
                    app.expand_and_insert_snippet(&snippet.prefix);
                }
                if craft_button(ui, format!("Delete {}", snippet.prefix), true).clicked() {
                    app.remove_snippet(&snippet.prefix);
                }
            });
        }
    }
}

fn show_style_form(app: &mut GrammarCraftApp, ui: &mut egui::Ui) {
    let kind_entries = [
        Entry::new(StyleRuleDraftKind::PreferredTerm, "Preferred Term"),
        Entry::new(StyleRuleDraftKind::BrandCasing, "Brand Casing"),
    ];
    Select::new(
        "Style Rule Kind",
        Bind::bound(&mut app.style_draft.kind),
        &kind_entries,
    )
    .show(ui);
    egui::Grid::new("style_rule_form")
        .num_columns(2)
        .spacing([6.0, 4.0])
        .show(ui, |ui| {
            ui.label("Rule ID");
            TextField::new("Style Rule ID", Bind::bound(&mut app.style_draft.id)).show(ui);
            ui.end_row();
            let term_label = match app.style_draft.kind {
                StyleRuleDraftKind::PreferredTerm => "Discouraged",
                StyleRuleDraftKind::BrandCasing => "Exact Brand",
            };
            ui.label(term_label);
            TextField::new(term_label, Bind::bound(&mut app.style_draft.term)).show(ui);
            ui.end_row();
            if app.style_draft.kind == StyleRuleDraftKind::PreferredTerm {
                ui.label("Preferred");
                TextField::new(
                    "Preferred Term",
                    Bind::bound(&mut app.style_draft.preferred),
                )
                .show(ui);
                ui.end_row();
            }
            ui.label("Rationale");
            TextField::new(
                "Style Rule Rationale",
                Bind::bound(&mut app.style_draft.rationale),
            )
            .show(ui);
            ui.end_row();
        });
    if primary_button(ui, "Add Style Rule", true).clicked() {
        app.add_draft_style_rule();
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum StylePresetChoice {
    #[default]
    Academic,
    Technical,
    Marketing,
    Concise,
}

impl StylePresetChoice {
    const ALL: [Self; 4] = [
        Self::Academic,
        Self::Technical,
        Self::Marketing,
        Self::Concise,
    ];

    const fn as_str(self) -> &'static str {
        match self {
            Self::Academic => "academic",
            Self::Technical => "technical",
            Self::Marketing => "marketing",
            Self::Concise => "concise",
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Academic => "Academic",
            Self::Technical => "Technical",
            Self::Marketing => "Marketing",
            Self::Concise => "Concise",
        }
    }
}

#[derive(Clone, Default)]
struct StyleGuidePanelState {
    preset: StylePresetChoice,
    json_buffer: String,
}

fn show_style_presets_and_io(app: &mut GrammarCraftApp, ui: &mut egui::Ui) {
    let state_id = ui.scope_id().with("style_guide_panel_state");
    let mut panel_state = ui
        .ctx()
        .data_mut(|d| d.get_temp::<StyleGuidePanelState>(state_id))
        .unwrap_or_default();

    let preset_entries: Vec<_> = StylePresetChoice::ALL
        .iter()
        .map(|&preset| Entry::new(preset, preset.label()))
        .collect();
    ui.horizontal_wrapped(|ui| {
        ui.label("Preset");
        Select::new(
            "Style Guide Preset",
            Bind::bound(&mut panel_state.preset),
            &preset_entries,
        )
        .show(ui);
        if craft_button(ui, "Apply Preset", true).clicked() {
            apply_style_preset(app, panel_state.preset);
        }
    });

    ui.add_space(app.colors.space_tight);
    ui.label("Style Guide JSON");
    TextField::new(
        "Style Guide JSON",
        Bind::bound(&mut panel_state.json_buffer),
    )
    .lines(4)
    .sizing(Sizing::FillWidth)
    .placeholder("Export or paste style guide JSON...")
    .show(ui);

    ui.horizontal_wrapped(|ui| {
        if craft_button(ui, "Export JSON", true).clicked() {
            export_style_guide_json(app, &mut panel_state.json_buffer);
        }
        let can_import = !panel_state.json_buffer.trim().is_empty();
        if craft_button(ui, "Import JSON", can_import).clicked() {
            import_style_guide_json(app, &panel_state.json_buffer);
        }
    });

    ui.ctx().data_mut(|d| d.insert_temp(state_id, panel_state));
}

fn apply_style_preset(app: &mut GrammarCraftApp, preset: StylePresetChoice) {
    match app.dispatch("style.preset", json!({ "preset": preset.as_str() })) {
        Ok(result) => {
            let count = result.get("count").and_then(Value::as_u64).unwrap_or(0);
            app.refresh_check();
            app.status_notice = Some((
                format!("Applied {} preset ({count} rule(s))", preset.label()),
                false,
            ));
        }
        Err(err) => {
            app.status_notice = Some((err.to_string(), true));
        }
    }
}

fn export_style_guide_json(app: &mut GrammarCraftApp, buffer: &mut String) {
    match app.dispatch("style.export", json!({})) {
        Ok(result) => {
            if let Some(exported) = result.get("json").and_then(Value::as_str) {
                *buffer = exported.to_owned();
            }
            let count = result.get("count").and_then(Value::as_u64).unwrap_or(0);
            app.status_notice = Some((format!("Exported {count} style rule(s) to JSON"), false));
        }
        Err(err) => {
            app.status_notice = Some((err.to_string(), true));
        }
    }
}

fn import_style_guide_json(app: &mut GrammarCraftApp, raw_json: &str) {
    match app.dispatch("style.import", json!({ "json": raw_json })) {
        Ok(result) => {
            let imported = result.get("imported").and_then(Value::as_u64).unwrap_or(0);
            app.refresh_check();
            app.status_notice = Some((
                format!("Imported {imported} style rule(s) from JSON"),
                false,
            ));
        }
        Err(err) => {
            app.status_notice = Some((err.to_string(), true));
        }
    }
}

fn show_snippet_form(app: &mut GrammarCraftApp, ui: &mut egui::Ui) {
    egui::Grid::new("snippet_form")
        .num_columns(2)
        .spacing([6.0, 4.0])
        .show(ui, |ui| {
            ui.label("Prefix");
            TextField::new("Snippet Prefix", Bind::bound(&mut app.snippet_draft.prefix)).show(ui);
            ui.end_row();
            ui.label("Title");
            TextField::new("Snippet Title", Bind::bound(&mut app.snippet_draft.title)).show(ui);
            ui.end_row();
            ui.label("Body");
            TextField::new("Snippet Body", Bind::bound(&mut app.snippet_draft.body)).show(ui);
            ui.end_row();
        });
    if primary_button(ui, "Add Snippet", true).clicked() {
        app.add_draft_snippet();
    }
}

fn readability_label(level: ReadabilityLevel) -> &'static str {
    match level {
        ReadabilityLevel::VeryEasy => "Very Easy",
        ReadabilityLevel::Easy => "Easy",
        ReadabilityLevel::Standard => "Standard",
        ReadabilityLevel::Difficult => "Difficult",
        ReadabilityLevel::Academic => "Academic",
    }
}

fn show_ai_assist_tab(app: &mut GrammarCraftApp, ui: &mut egui::Ui) {
    ui.heading("AI Writing Assistant");
    let locality = app.session.ai_locality_mode();
    let consent = app.session.ai_consent_status();
    let locality_label = match locality {
        AiLocalityMode::LocalOffline => "Mode: Local (Offline)",
        AiLocalityMode::CloudConsentRequired => "Mode: Cloud (Consent Required)",
    };
    ui.strong(locality_label);

    ui.horizontal_wrapped(|ui| {
        if craft_button(ui, "Use Local (Offline)", true).clicked() {
            app.set_ai_consent("local", false);
        }
        if craft_button(ui, "Use Cloud Mode", true).clicked() {
            app.set_ai_consent("cloud", false);
        }
        if locality == AiLocalityMode::CloudConsentRequired {
            let granted = matches!(consent, Ok(AiConsentStatus::Granted { .. }));
            if granted {
                if craft_button(ui, "Revoke Cloud Consent", true).clicked() {
                    app.set_ai_consent("cloud", false);
                }
            } else if primary_button(ui, "Grant Cloud Consent", true).clicked() {
                app.set_ai_consent("cloud", true);
            }
        }
    });

    if let Ok(status) = consent {
        let status_text = match status {
            AiConsentStatus::NotRequiredLocal => "Privacy: 100% local offline execution".to_owned(),
            AiConsentStatus::RequiredPending {
                destination,
                payload_bytes,
                ..
            } => format!("Consent pending for {destination} ({payload_bytes} bytes)"),
            AiConsentStatus::Granted { destination } => {
                format!("Consent granted for {destination}")
            }
        };
        ui.label(status_text);
    }

    ui.add_space(app.colors.space_inline);
    let mut selected_profile = app.session.selected_model_profile();
    let original_profile = selected_profile;
    let profile_entries: Vec<_> = grammarcraft_engine::LocalModelProfile::ALL
        .iter()
        .map(|&profile| Entry::new(profile, profile.display_label()))
        .collect();
    Select::new(
        "Local Model Profile",
        Bind::bound(&mut selected_profile),
        &profile_entries,
    )
    .show(ui);
    if selected_profile != original_profile {
        app.set_local_model_profile(selected_profile);
    }
    let runtime_note = runtime_status_note(&app.session);
    ui.small(selected_profile.estimated_footprint());
    ui.small(runtime_note);

    ui.add_space(app.colors.space_inline);
    Divider::horizontal().show(ui);
    show_deterministic_rewrite_section(app, ui);

    ui.add_space(app.colors.space_inline);
    Divider::horizontal().show(ui);
    ui.label("Instruction / Draft Prompt");
    TextField::new(
        "AI Instruction or Prompt",
        Bind::bound(&mut app.ai_instruction),
    )
    .show(ui);

    ui.horizontal(|ui| {
        ui.label("Target Tone");
        TextField::new("AI Target Tone", Bind::bound(&mut app.ai_tone)).show(ui);
    });

    let has_doc = !app.session.doc().is_empty();
    ui.horizontal_wrapped(|ui| {
        if primary_button(ui, "AI Rewrite", has_doc).clicked() {
            app.run_ai_action(AiMode::Rewrite);
        }
        if craft_button(ui, "AI Adjust Tone", has_doc).clicked() {
            app.run_ai_action(AiMode::AdjustTone);
        }
        if craft_button(ui, "AI Summarize", has_doc).clicked() {
            app.run_ai_action(AiMode::Summarize);
        }
        if craft_button(ui, "AI Expand", has_doc).clicked() {
            app.run_ai_action(AiMode::Expand);
        }
        if craft_button(ui, "AI Draft", true).clicked() {
            app.run_ai_action(AiMode::Draft);
        }
    });

    if let Some(proposal) = app.session.pending_ai_proposal().cloned() {
        show_pending_ai_proposal(app, ui, &proposal);
    }
}

pub(crate) fn runtime_status_note(session: &grammarcraft_engine::Session) -> String {
    let specialists = session.loaded_onnx_specialists();
    if !specialists.is_empty() {
        return format!("Active ONNX: {}", specialists.join(", "));
    }
    let engines = session.local_engines();
    if !engines.is_empty() {
        return format!(
            "Runtime: Local RTen ONNX weights active ({})",
            engines.join(", ")
        );
    }
    if session.gector_is_quantized() {
        return "Runtime: Built-in INT8 GECToR tagger active".to_owned();
    }
    if session.has_gector_tagger() {
        return "Runtime: Local FP32 GECToR tagger active".to_owned();
    }
    if session.selected_model_profile() == grammarcraft_engine::LocalModelProfile::Deterministic {
        "Runtime: Deterministic Rust rules (active)".to_owned()
    } else {
        "Runtime: Weights not downloaded yet (deterministic fallback active)".to_owned()
    }
}

fn show_deterministic_rewrite_section(app: &mut GrammarCraftApp, ui: &mut egui::Ui) {
    ui.strong("Deterministic Rewrite");
    let has_doc = !app.session.doc().is_empty();
    ui.horizontal_wrapped(|ui| {
        if primary_button(ui, "Rewrite", has_doc).clicked() {
            app.run_deterministic_rewrite();
        }
        if !app.rewrite_proposals.is_empty() {
            Badge::new(format!("{} suggestion(s)", app.rewrite_proposals.len()))
                .variant(Variant::look(Emphasis::Soft, Tone::Info))
                .show(ui);
        }
    });
    let proposals = app.rewrite_proposals.clone();
    for (idx, proposal) in proposals.iter().enumerate() {
        ui.add_space(app.colors.space_tight);
        egui::Frame::group(ui.style())
            .fill(app.colors.bg_raised)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    if proposal.savings_chars > 0 {
                        Badge::new(format!("-{} chars", proposal.savings_chars))
                            .variant(Variant::look(Emphasis::Soft, Tone::Info))
                            .show(ui);
                    }
                    ui.small(&proposal.reason);
                });
                ui.label(format!("Before: {}", proposal.original));
                ui.strong(format!("After: {}", proposal.rewritten));
                ui.horizontal_wrapped(|ui| {
                    if primary_button(ui, format!("Apply Rewrite #{}", idx + 1), true).clicked() {
                        app.apply_rewrite_proposal(idx);
                    }
                    if craft_button(ui, format!("Select Rewrite #{}", idx + 1), true).clicked() {
                        app.select_tone_span((proposal.start, proposal.end));
                    }
                });
            });
    }
}

fn show_pending_ai_proposal(
    app: &mut GrammarCraftApp,
    ui: &mut egui::Ui,
    proposal: &grammarcraft_core::AiProposal,
) {
    ui.add_space(app.colors.space_row);
    Divider::horizontal().show(ui);
    ui.strong(format!(
        "Staged {} Proposal ({})",
        proposal.mode.label(),
        proposal.provider_label
    ));
    egui::Frame::group(ui.style())
        .fill(app.colors.bg_raised)
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for hunk in &proposal.hunks {
                    match hunk.op {
                        AiDiffOp::Equal => {
                            ui.label(&hunk.text);
                        }
                        AiDiffOp::Insert => {
                            ui.colored_label(app.colors.status_good, format!("+{}", hunk.text));
                        }
                        AiDiffOp::Delete => {
                            ui.colored_label(app.colors.status_bad, format!("-{}", hunk.text));
                        }
                    }
                }
            });
        });
    ui.horizontal(|ui| {
        if primary_button(ui, "Apply AI Proposal", true).clicked() {
            app.apply_ai_proposal();
        }
        if craft_button(ui, "Discard Proposal", true).clicked() {
            app.discard_ai_proposal();
        }
    });
}

fn show_citations_similarity_tab(app: &mut GrammarCraftApp, ui: &mut egui::Ui) {
    ui.heading("Citations (12 Styles & BibTeX)");
    let style_entries: Vec<_> = CitationStyle::ALL
        .iter()
        .map(|&style| Entry::new(style, style.display_name()))
        .collect();
    Select::new(
        "Citation Style",
        Bind::bound(&mut app.citation_style),
        &style_entries,
    )
    .show(ui);

    TextField::new("BibTeX Input", Bind::bound(&mut app.bibtex_input))
        .lines(5)
        .sizing(Sizing::FillWidth)
        .show(ui);

    ui.horizontal(|ui| {
        if craft_button(ui, "Validate Citations", true).clicked() {
            app.validate_citations();
        }
        if primary_button(ui, "Format Bibliography", true).clicked() {
            app.format_citations();
        }
    });

    for issue in app.session.last_citation_issues() {
        ui.colored_label(
            app.colors.status_warn,
            format!("[{}] {}: {}", issue.key, issue.field, issue.message),
        );
    }
    for formatted in app.session.last_citations() {
        ui.label(formatted);
    }

    ui.add_space(app.colors.space_section);
    Divider::horizontal().show(ui);
    ui.heading("Local Similarity Check");
    ui.horizontal(|ui| {
        ui.label("Corpus Dir");
        TextField::new("Corpus Directory", Bind::bound(&mut app.similarity_dir)).show(ui);
    });
    if primary_button(ui, "Check Similarity", !app.session.doc().is_empty()).clicked() {
        app.check_similarity();
    }
    if let Some(report) = app.session.last_similarity() {
        ui.strong(format!(
            "Overall Similarity: {}% ({} local source(s))",
            report.overall_percent, report.sources_scanned
        ));
        for m in &report.matches {
            ui.label(format!(
                "• {} ({}%, {} shingles): \"{}\"",
                m.source_name, m.jaccard_percent, m.shared_shingles, m.matched_excerpt
            ));
        }
    }
}
