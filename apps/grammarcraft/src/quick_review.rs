use craft::theme::Variant;
use craft::theme::variant::{Emphasis, Tone};
use craft::ui::contract::{Props as _, Show as _};
use craft::ui::display::{Badge, Divider};
use grammarcraft_core::Issue;

use crate::editor;
use crate::i18n::{tr, tr_fmt};
use crate::sidebar;
use crate::state::{GrammarCraftApp, craft_button, primary_button};

pub fn show(app: &mut GrammarCraftApp, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    ui.vertical(|ui| {
        show_header(app, ui);
        ui.add_space(app.colors.space_tight);
        show_action_bar(app, ui, &ctx);
        if app.path_bar_mode.is_some() {
            ui.add_space(app.colors.space_tight);
            crate::toolbar::show_path_bar(app, ui);
        }

        if let Some((msg, is_error)) = &app.status_notice {
            ui.add_space(app.colors.space_tight);
            let color = if *is_error {
                app.colors.status_bad
            } else {
                app.colors.status_good
            };
            ui.colored_label(color, msg);
        }

        ui.add_space(app.colors.space_tight);
        editor::show_with_rows(app, ui, 6, 150.0);
        ui.add_space(app.colors.space_inline);
        Divider::horizontal().show(ui);

        let issues: Vec<Issue> = app.issues().to_vec();
        egui::ScrollArea::vertical()
            .id_salt("quick_review_alerts")
            .show(ui, |ui| {
                if issues.is_empty() {
                    ui.label(tr("No issues detected."));
                    return;
                }
                for issue in &issues {
                    sidebar::show_issue_card(app, ui, issue);
                    ui.add_space(app.colors.space_inline);
                }
            });
    });
}

fn show_header(app: &mut GrammarCraftApp, ui: &mut egui::Ui) {
    ui.horizontal_wrapped(|ui| {
        let title = if app.overlay_mode {
            tr("OS Overlay")
        } else {
            tr("Quick Review")
        };
        ui.strong(title);
        ui.label(app.document_title());
        let score = app.writing_score().score;
        let tone = if score >= 85 {
            Tone::Good
        } else if score >= 60 {
            Tone::Warn
        } else {
            Tone::Bad
        };
        Badge::new(tr_fmt(
            "Score: {score}/100",
            &[("score", &score.to_string())],
        ))
        .variant(Variant::look(Emphasis::Soft, tone))
        .show(ui);
        let theme_label = tr_fmt("Theme: {mode}", &[("mode", app.theme_mode.label())]);
        if craft_button(ui, theme_label, true).clicked() {
            app.toggle_theme();
        }
        if craft_button(ui, tr("Undo"), app.session.can_undo()).clicked() {
            app.undo();
        }
        crate::toolbar::show_live_translate_selector(app, ui);
    });
}

fn show_action_bar(app: &mut GrammarCraftApp, ui: &mut egui::Ui, ctx: &egui::Context) {
    let has_fixable = app.issues().iter().any(|i| !i.replacements.is_empty());
    let has_text = !app.session.doc().is_empty();
    ui.horizontal_wrapped(|ui| {
        if primary_button(ui, tr("Apply All & Copy"), has_fixable && has_text).clicked() {
            app.apply_all_and_copy(ctx);
        }
        if craft_button(ui, tr("Apply All"), has_fixable).clicked() {
            app.apply_all_suggestions();
        }
        if craft_button(ui, tr("Save"), true).clicked() {
            app.cancel_file_entry();
            app.save(ctx);
        }
        if craft_button(ui, tr("Paste & Review"), true).clicked() {
            app.paste_clipboard_and_review(ctx);
        }
        if craft_button(ui, tr("Copy Text"), has_text).clicked() {
            app.copy_text_to_clipboard(ctx);
        }
        if craft_button(ui, tr("Capture Selection"), true).clicked() {
            app.capture_os_selection(ctx);
        }
        if craft_button(ui, tr("Replace in App"), has_text).clicked() {
            app.replace_os_selection();
        }
    });
}
