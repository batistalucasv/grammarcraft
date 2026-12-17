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

use crate::i18n::{tr, tr_fmt, trn};
use crate::state::{
    GrammarCraftApp, PaneFocusTarget, SidebarTab, StyleRuleDraftKind, ai_mode_label, craft_button,
    primary_button,
};
use crate::theme_bridge::category_style;

/// The alert filter buttons, labelled in the active language.
fn category_filters() -> [(Option<IssueCategory>, &'static str); 6] {
    [
        (None, tr("All")),
        (Some(IssueCategory::SpellingAndGrammar), tr("Grammar")),
        (Some(IssueCategory::ClarityAndConciseness), tr("Clarity")),
        (Some(IssueCategory::StyleAndVocabulary), tr("Style")),
        (Some(IssueCategory::ToneAndAppropriateness), tr("Tone")),
        (Some(IssueCategory::StyleGuide), tr("Guide")),
    ]
}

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
            tr_fmt(
                "Alerts ({count})",
                &[("count", &app.issues().len().to_string())],
            ),
        ),
        (SidebarTab::GoalsAndScore, tr("Goals & Score").to_owned()),
        (SidebarTab::Tone, tr("Tone Profile").to_owned()),
        (
            SidebarTab::StyleAndSnippets,
            tr("Style & Snippets").to_owned(),
        ),
        (SidebarTab::AiAssist, tr("AI Assist").to_owned()),
        (
            SidebarTab::CitationsAndSimilarity,
            tr("Citations & Similarity").to_owned(),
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
        ui.label(tr("No open alerts in this category."));
        return;
    }

    for issue in &filtered {
        show_issue_card(app, ui, issue);
        ui.add_space(app.colors.space_inline);
    }
}

fn show_category_filters(app: &mut GrammarCraftApp, ui: &mut egui::Ui) {
    ui.horizontal_wrapped(|ui| {
        for (cat, label) in category_filters() {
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
                if craft_button(
                    ui,
                    tr_fmt("Select `{excerpt}`", &[("excerpt", &excerpt)]),
                    true,
                )
                .clicked()
                {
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
                tr_fmt("Apply: {replacement}", &[("replacement", &rep.text)])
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
        if craft_button(ui, tr("Dismiss Once"), true).clicked() {
            app.dismiss_once(issue_id);
        }
        if craft_button(ui, tr("Dismiss Document"), true).clicked() {
            app.dismiss_document(issue_id);
        }
        if single_word && craft_button(ui, tr("Add to Dictionary"), true).clicked() {
            app.add_word_to_dictionary(excerpt);
        }
    });
}

fn show_goals_tab(app: &mut GrammarCraftApp, ui: &mut egui::Ui) {
    ui.heading(tr("Writing Goals"));
    let current = *app.session.goals();
    let mut updated = current;

    show_goal_selectors(&mut updated, ui);
    ui.add_space(app.colors.space_inline);
    Checkbox::new(Bind::bound(&mut updated.inclusive_language))
        .label(tr("Inclusive language (opt-in)"))
        .show(ui);
    if updated != current {
        app.set_goals(updated);
    }

    ui.add_space(app.colors.space_section);
    Divider::horizontal().show(ui);
    ui.heading(tr("Writing Score"));
    let score = app.writing_score();
    ui.strong(tr_fmt(
        "Overall: {score} / 100",
        &[("score", &score.score.to_string())],
    ));
    ui.label(tr_fmt(
        "Spelling & Grammar: {spelling} | Clarity: {clarity} | Style: {style} | Tone: {tone} | Style Guide: {guide}",
        &[
            ("spelling", &score.breakdown.spelling_and_grammar.to_string()),
            ("clarity", &score.breakdown.clarity_and_conciseness.to_string()),
            ("style", &score.breakdown.style_and_vocabulary.to_string()),
            ("tone", &score.breakdown.tone_and_appropriateness.to_string()),
            ("guide", &score.breakdown.style_guide.to_string()),
        ],
    ));

    ui.add_space(app.colors.space_section);
    Divider::horizontal().show(ui);
    ui.heading(tr("Readability & Stats"));
    let r = app.readability();
    let stats = app.session.doc().stats();
    ui.label(tr_fmt(
        "Level: {level}",
        &[("level", readability_label(r.level))],
    ));
    ui.label(tr_fmt(
        "Flesch Reading Ease: {value}",
        &[("value", &format!("{:.1}", r.flesch_reading_ease))],
    ));
    ui.label(tr_fmt(
        "Flesch-Kincaid Grade: {value}",
        &[("value", &format!("{:.1}", r.flesch_kincaid_grade))],
    ));
    ui.label(tr_fmt(
        "Gulpease Index: {value}",
        &[("value", &format!("{:.1}", r.gulpease_index))],
    ));
    ui.label(tr_fmt(
        "Reading time: {reading} min | Speaking time: {speaking} min",
        &[
            ("reading", &format!("{:.1}", r.reading_minutes)),
            ("speaking", &format!("{:.1}", r.speaking_minutes)),
        ],
    ));
    ui.label(tr_fmt(
        "Words: {words} | Sentences: {sentences} | Paragraphs: {paragraphs}",
        &[
            ("words", &stats.words.to_string()),
            ("sentences", &stats.sentences.to_string()),
            ("paragraphs", &stats.paragraphs.to_string()),
        ],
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
            ui.label(tr("Audience"));
            Select::new(
                tr("Audience"),
                Bind::bound(&mut goals.audience),
                &aud_entries,
            )
            .show(ui);
            ui.end_row();

            ui.label(tr("Formality"));
            Select::new(
                tr("Formality"),
                Bind::bound(&mut goals.formality),
                &form_entries,
            )
            .show(ui);
            ui.end_row();

            ui.label(tr("Context"));
            Select::new(tr("Context"), Bind::bound(&mut goals.context), &ctx_entries).show(ui);
            ui.end_row();

            ui.label(tr("Purpose"));
            Select::new(
                tr("Purpose"),
                Bind::bound(&mut goals.purpose),
                &purp_entries,
            )
            .show(ui);
            ui.end_row();
        });
}

fn show_tone_tab(app: &mut GrammarCraftApp, ui: &mut egui::Ui) {
    ui.heading(tr("Detected Tone"));
    let tone = app.tone_profile();
    if tone.dominant.is_empty() {
        ui.label(tr("Write at least a sentence to detect dominant tones."));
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
    ui.heading(tr("Clarity & Tone"));
    ui.small(tr(
        "Optional off-hot-path clarity, tone, formality, and regional checks.",
    ));
    Checkbox::new(Bind::bound(&mut app.clarity_include_regional))
        .label(tr("Regional variants (PT-BR / PT-PT)"))
        .show(ui);
    ui.add_space(app.colors.space_tight);
    let has_doc = !app.session.doc().is_empty();
    if primary_button(ui, tr("Analyze Clarity & Tone"), has_doc).clicked() {
        app.run_clarity_tone_analysis();
    }
    let Some(view) = app.clarity_tone_view.clone() else {
        return;
    };
    ui.add_space(app.colors.space_inline);
    Badge::new(tr_fmt(
        "{findings} ({language})",
        &[
            (
                "findings",
                &trn(view.issues.len(), "{n} finding", "{n} findings"),
            ),
            ("language", &view.language),
        ],
    ))
    .variant(Variant::look(Emphasis::Soft, Tone::Info))
    .show(ui);
    if view.issues.is_empty() {
        ui.label(tr("No clarity or tone suggestions found."));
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
                if craft_button(
                    ui,
                    tr_fmt("Select `{excerpt}`", &[("excerpt", &item.excerpt)]),
                    true,
                )
                .clicked()
                {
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
                            primary_button(
                                ui,
                                tr_fmt("Apply: {replacement}", &[("replacement", rep)]),
                                true,
                            )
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
                    let excerpt = span.slice(app.session.doc().text()).unwrap_or(tr("span"));
                    let label = tr_fmt(
                        "Evidence #{n}: `{excerpt}`",
                        &[("n", &(idx + 1).to_string()), ("excerpt", excerpt)],
                    );
                    if craft_button(ui, label, true).clicked() {
                        app.select_tone_span((span.start(), span.end()));
                    }
                }
            });
        });
}

fn show_style_snippets_tab(app: &mut GrammarCraftApp, ui: &mut egui::Ui) {
    ui.heading(tr("Style Guide Rules"));
    show_style_presets_and_io(app, ui);
    ui.add_space(app.colors.space_inline);
    show_style_form(app, ui);
    ui.add_space(app.colors.space_inline);
    let rules = app.session.style_guide().rules().to_vec();
    if rules.is_empty() {
        ui.label(tr("No style rules configured."));
    } else {
        for rule in &rules {
            ui.horizontal_wrapped(|ui| {
                let desc = match &rule.kind {
                    StyleRuleKind::PreferredTerm {
                        discouraged,
                        preferred,
                        ..
                    } => tr_fmt(
                        "{id}: `{discouraged}` -> `{preferred}`",
                        &[
                            ("id", &rule.id),
                            ("discouraged", discouraged),
                            ("preferred", preferred),
                        ],
                    ),
                    StyleRuleKind::BrandCasing { exact, .. } => tr_fmt(
                        "{id}: exact `{exact}`",
                        &[("id", &rule.id), ("exact", exact)],
                    ),
                    StyleRuleKind::PatternRule { pattern, .. } => tr_fmt(
                        "{id}: /{pattern}/",
                        &[("id", &rule.id), ("pattern", pattern)],
                    ),
                };
                ui.label(desc);
                if craft_button(ui, tr_fmt("Remove {id}", &[("id", &rule.id)]), true).clicked() {
                    app.remove_style_rule(&rule.id);
                }
            });
        }
    }

    ui.add_space(app.colors.space_section);
    Divider::horizontal().show(ui);
    ui.heading(tr("Snippets"));
    show_snippet_form(app, ui);
    ui.add_space(app.colors.space_inline);
    ui.horizontal(|ui| {
        ui.label(tr("Vars (k=v, ...):"));
        TextField::new(
            tr("Snippet Variables"),
            Bind::bound(&mut app.snippet_draft.expand_vars),
        )
        .show(ui);
    });
    let snippets: Vec<_> = app.session.snippets().list().into_iter().cloned().collect();
    if snippets.is_empty() {
        ui.label(tr("No snippets saved."));
    } else {
        for snippet in &snippets {
            ui.horizontal_wrapped(|ui| {
                ui.strong(&snippet.prefix);
                ui.label(&snippet.title);
                if primary_button(
                    ui,
                    tr_fmt("Insert {prefix}", &[("prefix", &snippet.prefix)]),
                    true,
                )
                .clicked()
                {
                    app.expand_and_insert_snippet(&snippet.prefix);
                }
                if craft_button(
                    ui,
                    tr_fmt("Delete {prefix}", &[("prefix", &snippet.prefix)]),
                    true,
                )
                .clicked()
                {
                    app.remove_snippet(&snippet.prefix);
                }
            });
        }
    }
}

fn show_style_form(app: &mut GrammarCraftApp, ui: &mut egui::Ui) {
    let kind_entries = [
        Entry::new(StyleRuleDraftKind::PreferredTerm, tr("Preferred Term")),
        Entry::new(StyleRuleDraftKind::BrandCasing, tr("Brand Casing")),
    ];
    Select::new(
        tr("Style Rule Kind"),
        Bind::bound(&mut app.style_draft.kind),
        &kind_entries,
    )
    .show(ui);
    egui::Grid::new("style_rule_form")
        .num_columns(2)
        .spacing([6.0, 4.0])
        .show(ui, |ui| {
            ui.label(tr("Rule ID"));
            TextField::new(tr("Style Rule ID"), Bind::bound(&mut app.style_draft.id)).show(ui);
            ui.end_row();
            let term_label = match app.style_draft.kind {
                StyleRuleDraftKind::PreferredTerm => tr("Discouraged"),
                StyleRuleDraftKind::BrandCasing => tr("Exact Brand"),
            };
            ui.label(term_label);
            TextField::new(term_label, Bind::bound(&mut app.style_draft.term)).show(ui);
            ui.end_row();
            if app.style_draft.kind == StyleRuleDraftKind::PreferredTerm {
                ui.label(tr("Preferred"));
                TextField::new(
                    tr("Preferred Term"),
                    Bind::bound(&mut app.style_draft.preferred),
                )
                .show(ui);
                ui.end_row();
            }
            ui.label(tr("Rationale"));
            TextField::new(
                tr("Style Rule Rationale"),
                Bind::bound(&mut app.style_draft.rationale),
            )
            .show(ui);
            ui.end_row();
        });
    if primary_button(ui, tr("Add Style Rule"), true).clicked() {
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

    fn label(self) -> &'static str {
        match self {
            Self::Academic => tr("Academic"),
            Self::Technical => tr("Technical"),
            Self::Marketing => tr("Marketing"),
            Self::Concise => tr("Concise"),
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
        ui.label(tr("Preset"));
        Select::new(
            tr("Style Guide Preset"),
            Bind::bound(&mut panel_state.preset),
            &preset_entries,
        )
        .show(ui);
        if craft_button(ui, tr("Apply Preset"), true).clicked() {
            apply_style_preset(app, panel_state.preset);
        }
    });

    ui.add_space(app.colors.space_tight);
    ui.label(tr("Style Guide JSON"));
    TextField::new(
        tr("Style Guide JSON"),
        Bind::bound(&mut panel_state.json_buffer),
    )
    .lines(4)
    .sizing(Sizing::FillWidth)
    .placeholder(tr("Export or paste style guide JSON..."))
    .show(ui);

    ui.horizontal_wrapped(|ui| {
        if craft_button(ui, tr("Export JSON"), true).clicked() {
            export_style_guide_json(app, &mut panel_state.json_buffer);
        }
        let can_import = !panel_state.json_buffer.trim().is_empty();
        if craft_button(ui, tr("Import JSON"), can_import).clicked() {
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
                tr_fmt(
                    "Applied {preset} preset ({rules})",
                    &[
                        ("preset", preset.label()),
                        (
                            "rules",
                            &trn(
                                usize::try_from(count).unwrap_or(usize::MAX),
                                "{n} rule",
                                "{n} rules",
                            ),
                        ),
                    ],
                ),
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
            app.status_notice = Some((
                trn(
                    usize::try_from(count).unwrap_or(usize::MAX),
                    "Exported {n} style rule to JSON",
                    "Exported {n} style rules to JSON",
                ),
                false,
            ));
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
                trn(
                    usize::try_from(imported).unwrap_or(usize::MAX),
                    "Imported {n} style rule from JSON",
                    "Imported {n} style rules from JSON",
                ),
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
            ui.label(tr("Prefix"));
            TextField::new(
                tr("Snippet Prefix"),
                Bind::bound(&mut app.snippet_draft.prefix),
            )
            .show(ui);
            ui.end_row();
            ui.label(tr("Title"));
            TextField::new(
                tr("Snippet Title"),
                Bind::bound(&mut app.snippet_draft.title),
            )
            .show(ui);
            ui.end_row();
            ui.label(tr("Body"));
            TextField::new(tr("Snippet Body"), Bind::bound(&mut app.snippet_draft.body)).show(ui);
            ui.end_row();
        });
    if primary_button(ui, tr("Add Snippet"), true).clicked() {
        app.add_draft_snippet();
    }
}

fn readability_label(level: ReadabilityLevel) -> &'static str {
    match level {
        ReadabilityLevel::VeryEasy => tr("Very Easy"),
        ReadabilityLevel::Easy => tr("Easy"),
        ReadabilityLevel::Standard => tr("Standard"),
        ReadabilityLevel::Difficult => tr("Difficult"),
        ReadabilityLevel::Academic => tr("Academic"),
    }
}

fn show_ai_assist_tab(app: &mut GrammarCraftApp, ui: &mut egui::Ui) {
    ui.heading(tr("AI Writing Assistant"));
    let locality = app.session.ai_locality_mode();
    let consent = app.session.ai_consent_status();
    let locality_label = match locality {
        AiLocalityMode::LocalOffline => tr("Mode: Local (Offline)"),
        AiLocalityMode::CloudConsentRequired => tr("Mode: Cloud (Consent Required)"),
    };
    ui.strong(locality_label);

    ui.horizontal_wrapped(|ui| {
        if craft_button(ui, tr("Use Local (Offline)"), true).clicked() {
            app.set_ai_consent("local", false);
        }
        if craft_button(ui, tr("Use Cloud Mode"), true).clicked() {
            app.set_ai_consent("cloud", false);
        }
        if locality == AiLocalityMode::CloudConsentRequired {
            let granted = matches!(consent, Ok(AiConsentStatus::Granted { .. }));
            if granted {
                if craft_button(ui, tr("Revoke Cloud Consent"), true).clicked() {
                    app.set_ai_consent("cloud", false);
                }
            } else if primary_button(ui, tr("Grant Cloud Consent"), true).clicked() {
                app.set_ai_consent("cloud", true);
            }
        }
    });

    if let Ok(status) = consent {
        let status_text = match status {
            AiConsentStatus::NotRequiredLocal => {
                tr("Privacy: 100% local offline execution").to_owned()
            }
            AiConsentStatus::RequiredPending {
                destination,
                payload_bytes,
                ..
            } => tr_fmt(
                "Consent pending for {destination} ({bytes})",
                &[
                    ("destination", &destination),
                    ("bytes", &trn(payload_bytes, "{n} byte", "{n} bytes")),
                ],
            ),
            AiConsentStatus::Granted { destination } => tr_fmt(
                "Consent granted for {destination}",
                &[("destination", &destination)],
            ),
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
        tr("Local Model Profile"),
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
    ui.label(tr("Instruction / Draft Prompt"));
    TextField::new(
        tr("AI Instruction or Prompt"),
        Bind::bound(&mut app.ai_instruction),
    )
    .show(ui);

    ui.horizontal(|ui| {
        ui.label(tr("Target Tone"));
        TextField::new(tr("AI Target Tone"), Bind::bound(&mut app.ai_tone)).show(ui);
    });

    let has_doc = !app.session.doc().is_empty();
    ui.horizontal_wrapped(|ui| {
        if primary_button(ui, tr("AI Rewrite"), has_doc).clicked() {
            app.run_ai_action(AiMode::Rewrite);
        }
        if craft_button(ui, tr("AI Adjust Tone"), has_doc).clicked() {
            app.run_ai_action(AiMode::AdjustTone);
        }
        if craft_button(ui, tr("AI Summarize"), has_doc).clicked() {
            app.run_ai_action(AiMode::Summarize);
        }
        if craft_button(ui, tr("AI Expand"), has_doc).clicked() {
            app.run_ai_action(AiMode::Expand);
        }
        if craft_button(ui, tr("AI Draft"), true).clicked() {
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
        return tr_fmt(
            "Active ONNX: {models}",
            &[("models", &specialists.join(", "))],
        );
    }
    let engines = session.local_engines();
    if !engines.is_empty() {
        return tr_fmt(
            "Runtime: Local RTen ONNX weights active ({engines})",
            &[("engines", &engines.join(", "))],
        );
    }
    if session.gector_is_quantized() {
        return tr("Runtime: Built-in INT8 GECToR tagger active").to_owned();
    }
    if session.has_gector_tagger() {
        return tr("Runtime: Local FP32 GECToR tagger active").to_owned();
    }
    if session.selected_model_profile() == grammarcraft_engine::LocalModelProfile::Deterministic {
        tr("Runtime: Deterministic Rust rules (active)").to_owned()
    } else {
        tr("Runtime: Weights not downloaded yet (deterministic fallback active)").to_owned()
    }
}

fn show_deterministic_rewrite_section(app: &mut GrammarCraftApp, ui: &mut egui::Ui) {
    ui.strong(tr("Deterministic Rewrite"));
    let has_doc = !app.session.doc().is_empty();
    ui.horizontal_wrapped(|ui| {
        if primary_button(ui, tr("Rewrite"), has_doc).clicked() {
            app.run_deterministic_rewrite();
        }
        if !app.rewrite_proposals.is_empty() {
            Badge::new(trn(
                app.rewrite_proposals.len(),
                "{n} suggestion",
                "{n} suggestions",
            ))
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
                        Badge::new(trn(proposal.savings_chars, "-{n} char", "-{n} chars"))
                            .variant(Variant::look(Emphasis::Soft, Tone::Info))
                            .show(ui);
                    }
                    ui.small(&proposal.reason);
                });
                ui.label(tr_fmt("Before: {text}", &[("text", &proposal.original)]));
                ui.strong(tr_fmt("After: {text}", &[("text", &proposal.rewritten)]));
                ui.horizontal_wrapped(|ui| {
                    if primary_button(
                        ui,
                        tr_fmt("Apply Rewrite #{n}", &[("n", &(idx + 1).to_string())]),
                        true,
                    )
                    .clicked()
                    {
                        app.apply_rewrite_proposal(idx);
                    }
                    if craft_button(
                        ui,
                        tr_fmt("Select Rewrite #{n}", &[("n", &(idx + 1).to_string())]),
                        true,
                    )
                    .clicked()
                    {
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
    ui.strong(tr_fmt(
        "Staged {mode} Proposal ({provider})",
        &[
            ("mode", ai_mode_label(proposal.mode)),
            ("provider", &proposal.provider_label),
        ],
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
        if primary_button(ui, tr("Apply AI Proposal"), true).clicked() {
            app.apply_ai_proposal();
        }
        if craft_button(ui, tr("Discard Proposal"), true).clicked() {
            app.discard_ai_proposal();
        }
    });
}

fn show_citations_similarity_tab(app: &mut GrammarCraftApp, ui: &mut egui::Ui) {
    ui.heading(tr("Citations (12 Styles & BibTeX)"));
    let style_entries: Vec<_> = CitationStyle::ALL
        .iter()
        .map(|&style| Entry::new(style, style.display_name()))
        .collect();
    Select::new(
        tr("Citation Style"),
        Bind::bound(&mut app.citation_style),
        &style_entries,
    )
    .show(ui);

    TextField::new(tr("BibTeX Input"), Bind::bound(&mut app.bibtex_input))
        .lines(5)
        .sizing(Sizing::FillWidth)
        .show(ui);

    ui.horizontal(|ui| {
        if craft_button(ui, tr("Validate Citations"), true).clicked() {
            app.validate_citations();
        }
        if primary_button(ui, tr("Format Bibliography"), true).clicked() {
            app.format_citations();
        }
    });

    for issue in app.session.last_citation_issues() {
        ui.colored_label(
            app.colors.status_warn,
            tr_fmt(
                "[{key}] {field}: {message}",
                &[
                    ("key", &issue.key),
                    ("field", issue.field),
                    ("message", &issue.message),
                ],
            ),
        );
    }
    for formatted in app.session.last_citations() {
        ui.label(formatted);
    }

    ui.add_space(app.colors.space_section);
    Divider::horizontal().show(ui);
    ui.heading(tr("Local Similarity Check"));
    ui.horizontal(|ui| {
        ui.label(tr("Corpus Dir"));
        TextField::new(tr("Corpus Directory"), Bind::bound(&mut app.similarity_dir)).show(ui);
    });
    if primary_button(ui, tr("Check Similarity"), !app.session.doc().is_empty()).clicked() {
        app.check_similarity();
    }
    if let Some(report) = app.session.last_similarity() {
        ui.strong(tr_fmt(
            "Overall Similarity: {percent}% ({sources})",
            &[
                ("percent", &report.overall_percent.to_string()),
                (
                    "sources",
                    &trn(
                        report.sources_scanned,
                        "{n} local source",
                        "{n} local sources",
                    ),
                ),
            ],
        ));
        for m in &report.matches {
            ui.label(tr_fmt(
                "• {source} ({percent}%, {shingles} shingles): \"{excerpt}\"",
                &[
                    ("source", &m.source_name),
                    ("percent", &m.jaccard_percent.to_string()),
                    ("shingles", &m.shared_shingles.to_string()),
                    ("excerpt", &m.matched_excerpt),
                ],
            ));
        }
    }
}
