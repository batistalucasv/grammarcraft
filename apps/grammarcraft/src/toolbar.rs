use craft::theme::Variant;
use craft::theme::variant::{Emphasis, Tone};
use craft::ui::contract::{Bind, Entry, Props as _, Show as _};
use craft::ui::display::{Badge, Divider};
use craft::ui::pickers::Select;
use craft::ui::text::TextField;

use crate::guard::PendingAction;
use crate::i18n::{tr, tr_fmt};
use crate::state::{FileAction, GrammarCraftApp, PaneFocusTarget, craft_button, primary_button};

const SUPPORTED_LANGUAGES: [(&str, &str); 4] = [
    ("en-US", "English (US)"),
    ("en-GB", "English (UK)"),
    ("pt-BR", "Português (BR)"),
    ("es", "Español"),
];

pub fn show(app: &mut GrammarCraftApp, ui: &mut egui::Ui) {
    ui.horizontal_wrapped(|ui| {
        if craft_button(ui, tr("New"), true).clicked() {
            app.request(PendingAction::New, ui.ctx());
        }
        let open_btn = craft_button(ui, tr("Open"), true);
        if app.focus_request == Some(PaneFocusTarget::Toolbar) {
            open_btn.response.request_focus();
            app.focus_request = None;
        }
        if open_btn.clicked() {
            app.cancel_file_entry();
            app.path_input = app.session.bound_path().unwrap_or_default().to_owned();
            app.path_bar_mode = Some(FileAction::Open);
        }

        if craft_button(ui, tr("Save"), true).clicked() {
            app.cancel_file_entry();
            app.save(ui.ctx());
        }
        if craft_button(ui, tr("Save As..."), true).clicked() {
            app.cancel_file_entry();
            app.save_as();
        }

        Divider::vertical().show(ui);

        if craft_button(ui, tr("Undo"), app.session.can_undo()).clicked() {
            app.undo();
        }
        if craft_button(ui, tr("Redo"), app.session.can_redo()).clicked() {
            app.redo();
        }

        Divider::vertical().show(ui);
        show_language_selector(app, ui);
        show_live_translate_selector(app, ui);

        let theme_label = tr_fmt("Theme: {mode}", &[("mode", app.theme_mode.label())]);
        if craft_button(ui, theme_label, true).clicked() {
            app.toggle_theme();
        }

        Divider::vertical().show(ui);
        show_score_badge(app, ui);
        ui.label(app.document_title());
    });

    if app.path_bar_mode.is_some() {
        ui.add_space(app.colors.space_tight);
        show_path_bar(app, ui);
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
}

fn show_language_selector(app: &mut GrammarCraftApp, ui: &mut egui::Ui) {
    let current_lang = app.session.language_tag().to_owned();
    let mut selected_lang = current_lang.clone();
    let entries: Vec<Entry<String>> = SUPPORTED_LANGUAGES
        .iter()
        .map(|(tag, label)| {
            Entry::new((*tag).to_owned(), format!("{tag} — {label}"))
                .closed_label(tr_fmt("Lang: {tag}", &[("tag", tag)]))
        })
        .collect();
    Select::new(
        tr("Document Language"),
        Bind::bound(&mut selected_lang),
        &entries,
    )
    .show(ui);
    if selected_lang != current_lang {
        app.set_language(&selected_lang);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LiveTranslateChoice {
    Off,
    En,
    PtBr,
    Es,
}

impl LiveTranslateChoice {
    fn from_app(app: &GrammarCraftApp) -> Self {
        let cfg = &app.session.doc().live_translation;
        if !cfg.enabled {
            return Self::Off;
        }
        let lower = cfg.target_lang.to_ascii_lowercase();
        if lower.starts_with("pt") {
            Self::PtBr
        } else if lower.starts_with("es") {
            Self::Es
        } else {
            Self::En
        }
    }

    fn button_text(self) -> &'static str {
        match self {
            Self::Off => tr("Live: Off"),
            Self::En => tr("Live: EN"),
            Self::PtBr => tr("Live: PT-BR"),
            Self::Es => tr("Live: ES"),
        }
    }

    fn option_label(self) -> &'static str {
        match self {
            Self::Off => tr("Off"),
            Self::En => tr("EN"),
            Self::PtBr => tr("PT-BR"),
            Self::Es => tr("ES"),
        }
    }
}

pub(crate) fn show_live_translate_selector(app: &mut GrammarCraftApp, ui: &mut egui::Ui) {
    let current = LiveTranslateChoice::from_app(app);
    let mut selected = current;
    let entries = [
        LiveTranslateChoice::Off,
        LiveTranslateChoice::En,
        LiveTranslateChoice::PtBr,
        LiveTranslateChoice::Es,
    ]
    .map(|choice| Entry::new(choice, choice.option_label()).closed_label(choice.button_text()));
    Select::new(tr("Live Translate"), Bind::bound(&mut selected), &entries)
        .id_salt(ui.scope_id().with("live_translate_selector"))
        .show(ui);
    if selected != current {
        match selected {
            LiveTranslateChoice::Off => {
                let keep_target = app.session.doc().live_translation.target_lang.clone();
                app.set_live_translation(false, &keep_target);
            }
            LiveTranslateChoice::En => app.set_live_translation(true, "en"),
            LiveTranslateChoice::PtBr => app.set_live_translation(true, "pt-BR"),
            LiveTranslateChoice::Es => app.set_live_translation(true, "es"),
        }
    }
}

fn show_score_badge(app: &GrammarCraftApp, ui: &mut egui::Ui) {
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
}

pub(crate) fn show_path_bar(app: &mut GrammarCraftApp, ui: &mut egui::Ui) {
    let Some(mode) = app.path_bar_mode else {
        return;
    };
    ui.horizontal(|ui| {
        let action_label = match mode {
            FileAction::Open => tr("Open path:"),
            FileAction::Save => tr("Save path (.txt, .md, .docx, .grammarcraft.json):"),
        };
        ui.label(action_label);
        TextField::new(tr("Document Path"), Bind::bound(&mut app.path_input))
            .placeholder(tr("document.docx"))
            .show(ui);

        let confirm_label = match mode {
            FileAction::Open => tr("Confirm Open"),
            FileAction::Save => tr("Confirm Save"),
        };
        if primary_button(ui, confirm_label, !app.path_input.trim().is_empty()).clicked() {
            let path = app.path_input.trim().to_owned();
            match mode {
                FileAction::Open => {
                    app.cancel_file_entry();
                    app.request(PendingAction::Open(path), ui.ctx());
                }
                FileAction::Save => app.save_typed(&path, ui.ctx()),
            }
        }
        if craft_button(ui, tr("Browse..."), true).clicked() {
            app.request_native_file_dialog(mode);
        }
        if craft_button(ui, tr("Cancel"), true).clicked() {
            app.cancel_file_entry();
        }
    });
}
