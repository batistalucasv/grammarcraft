use craft::theme::Variant;
use craft::theme::variant::{Emphasis, Tone};
use craft::ui::contract::{Props as _, Show as _};
use craft::ui::display::Badge;
use egui::text::CCursor;
use egui::{Color32, Pos2, Rect, Shape, Stroke, Vec2};
use grammarcraft_core::Issue;

use crate::i18n::{tr, tr_fmt, trn};
use crate::state::{GrammarCraftApp, PaneFocusTarget};
use crate::theme_bridge::{AppColors, UnderlinePattern, category_style, with_alpha};

pub fn show(app: &mut GrammarCraftApp, ui: &mut egui::Ui) {
    let avail = ui.available_size();
    let editor_height = (avail.y - 8.0).max(200.0);
    show_with_rows(app, ui, 18, editor_height);
}

#[allow(clippy::disallowed_types)] // Proofing underlines require `TextEditOutput::galley`, `galley_pos`, and `text_clip_rect`.
pub(crate) fn show_with_rows(
    app: &mut GrammarCraftApp,
    ui: &mut egui::Ui,
    rows: usize,
    max_height: f32,
) {
    ui.vertical(|ui| {
        ui.horizontal(|ui| {
            ui.strong(tr("Document"));
            let stats = app.session.doc().stats();
            ui.label(tr_fmt(
                "• {words} • {sentences} • {issues}",
                &[
                    ("words", &trn(stats.words, "{n} word", "{n} words")),
                    (
                        "sentences",
                        &trn(stats.sentences, "{n} sentence", "{n} sentences"),
                    ),
                    (
                        "issues",
                        &trn(app.issues().len(), "{n} issue", "{n} issues"),
                    ),
                ],
            ));
        });
        ui.add_space(app.colors.space_tight);

        egui::ScrollArea::vertical()
            .id_salt("editor_scroll")
            .max_height(max_height)
            .show(ui, |ui| {
                let output = egui::TextEdit::multiline(&mut app.editor_text)
                    // Per document, so the field's own undo cannot bring another
                    // document's text into this one.
                    .id_source(("document_editor", app.session.document_id()))
                    .desired_width(f32::INFINITY)
                    .desired_rows(rows)
                    .hint_text(tr("Type or paste your text here for live proofing..."))
                    .show(ui);

                ui.ctx().accesskit_node_builder(output.response.id, |node| {
                    node.set_label(tr("Document Editor"));
                });

                if app.focus_request == Some(PaneFocusTarget::Editor) {
                    output.response.request_focus();
                    app.focus_request = None;
                }

                // The field drops its focus on Escape and craft routes that key
                // to nobody, so it is noted here for `handle_escape`.
                if output.response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    app.editor_escaped = true;
                }

                if output.response.changed() {
                    app.set_text_and_check();
                }

                paint_issue_overlays(app, ui, &output);
                handle_editor_pointer(app, ui, &output);
            });

        show_active_issue_callout(app, ui);
    });
}

fn paint_issue_overlays(
    app: &GrammarCraftApp,
    ui: &egui::Ui,
    output: &egui::text_edit::TextEditOutput,
) {
    let painter = ui.painter_at(output.text_clip_rect);
    let text = &app.editor_text;

    if let Some((hl_start, hl_end)) = app.highlight_span {
        for rect in span_rects(&output.galley, output.galley_pos, text, hl_start, hl_end) {
            painter.rect_filled(
                rect.expand(1.5),
                app.colors.radius_sm,
                with_alpha(app.colors.accent, 44),
            );
        }
    }

    for issue in app.issues() {
        let style = category_style(issue.category, issue.severity, &app.colors);
        let start = issue.span.start();
        let end = issue.span.end();
        let is_selected = app.selected_issue_id == Some(issue.id.get());

        for rect in span_rects(&output.galley, output.galley_pos, text, start, end) {
            if is_selected {
                painter.rect_filled(
                    rect.expand(1.0),
                    app.colors.radius_sm,
                    with_alpha(style.color, 36),
                );
            }
            paint_redundant_underline(&painter, rect, style.color, style.pattern, &app.colors);
        }
    }
}

fn handle_editor_pointer(
    app: &mut GrammarCraftApp,
    ui: &egui::Ui,
    output: &egui::text_edit::TextEditOutput,
) {
    let Some(pointer) = ui.input(|i| i.pointer.hover_pos()) else {
        app.hovered_issue_id = None;
        return;
    };
    if !output.text_clip_rect.contains(pointer) {
        app.hovered_issue_id = None;
        return;
    }
    let hovered = hit_test_issue(app, &output.galley, output.galley_pos, pointer)
        .map(|(issue, _, _)| (issue.id.get(), (issue.span.start(), issue.span.end())));
    app.hovered_issue_id = hovered.map(|(id, _)| id);
    if let Some((issue_id, span)) = hovered
        && ui.input(|i| i.pointer.primary_clicked())
    {
        app.select_issue(issue_id, span);
    }
}

fn show_active_issue_callout(app: &GrammarCraftApp, ui: &mut egui::Ui) {
    let active_id = app.hovered_issue_id.or(app.selected_issue_id);
    let Some(issue) = active_id.and_then(|id| app.issues().iter().find(|i| i.id.get() == id))
    else {
        return;
    };
    let style = category_style(issue.category, issue.severity, &app.colors);
    ui.add_space(app.colors.space_tight);
    ui.horizontal_wrapped(|ui| {
        Badge::new(format!("{} {}", style.severity_badge, style.category_label))
            .variant(Variant::look(Emphasis::Soft, Tone::Info))
            .show(ui);
        ui.strong(&issue.title);
        ui.label(format!("— {}", issue.explanation));
    });
}

fn hit_test_issue<'a>(
    app: &'a GrammarCraftApp,
    galley: &egui::Galley,
    origin: Pos2,
    pointer: Pos2,
) -> Option<(&'a Issue, &'static str, &'static str)> {
    let text = &app.editor_text;
    for issue in app.issues() {
        let rects = span_rects(galley, origin, text, issue.span.start(), issue.span.end());
        if rects.iter().any(|r| r.expand(3.0).contains(pointer)) {
            let st = category_style(issue.category, issue.severity, &app.colors);
            return Some((issue, st.category_label, st.severity_badge));
        }
    }
    None
}

fn span_rects(
    galley: &egui::Galley,
    origin: Pos2,
    text: &str,
    byte_start: usize,
    byte_end: usize,
) -> Vec<Rect> {
    if byte_start >= byte_end || byte_end > text.len() {
        return Vec::new();
    }
    if !text.is_char_boundary(byte_start) || !text.is_char_boundary(byte_end) {
        return Vec::new();
    }
    let Some(prefix) = text.get(..byte_start) else {
        return Vec::new();
    };
    let Some(span_text) = text.get(byte_start..byte_end) else {
        return Vec::new();
    };
    let char_start = prefix.chars().count();
    let char_end = char_start + span_text.chars().count();

    let start_pos = galley.pos_from_cursor(CCursor::new(char_start));
    let end_pos = galley.pos_from_cursor(CCursor::new(char_end));

    let min_x = origin.x + start_pos.min.x;
    let max_x = origin.x + end_pos.min.x.max(start_pos.min.x + 6.0);
    let min_y = origin.y + start_pos.min.y;
    let max_y = origin.y + start_pos.max.y.max(start_pos.min.y + 14.0);

    if (start_pos.min.y - end_pos.min.y).abs() < 2.0 {
        vec![Rect::from_min_max(
            Pos2::new(min_x, min_y),
            Pos2::new(max_x, max_y),
        )]
    } else {
        vec![Rect::from_min_max(
            Pos2::new(min_x, min_y),
            Pos2::new(origin.x + galley.rect.width().max(min_x + 12.0), max_y),
        )]
    }
}

fn paint_redundant_underline(
    painter: &egui::Painter,
    rect: Rect,
    color: Color32,
    pattern: UnderlinePattern,
    colors: &AppColors,
) {
    let y = rect.bottom() - 1.0;
    let x0 = rect.left();
    let x1 = rect.right();
    if x1 <= x0 {
        return;
    }

    match pattern {
        UnderlinePattern::Wavy => {
            let mut pts = Vec::new();
            let step = 3.0;
            let mut x = x0;
            let mut up = true;
            while x < x1 {
                let offset = if up { -1.2 } else { 1.2 };
                pts.push(Pos2::new(x, y + offset));
                x += step;
                up = !up;
            }
            pts.push(Pos2::new(x1, y));
            painter.add(Shape::line(pts, Stroke::new(colors.stroke_medium, color)));
        }
        UnderlinePattern::Double => {
            painter.line_segment(
                [Pos2::new(x0, y - 1.5), Pos2::new(x1, y - 1.5)],
                Stroke::new(colors.stroke_thin, color),
            );
            painter.line_segment(
                [Pos2::new(x0, y + 1.0), Pos2::new(x1, y + 1.0)],
                Stroke::new(colors.stroke_thin, color),
            );
        }
        UnderlinePattern::Dashed => {
            let mut x = x0;
            while x < x1 {
                let end = (x + 5.0).min(x1);
                painter.line_segment(
                    [Pos2::new(x, y), Pos2::new(end, y)],
                    Stroke::new(colors.stroke_medium, color),
                );
                x += 8.0;
            }
        }
        UnderlinePattern::Dotted => {
            let mut x = x0 + 1.0;
            while x <= x1 {
                painter.circle_filled(Pos2::new(x, y), 1.1, color);
                x += 4.0;
            }
        }
        UnderlinePattern::SolidBracket => {
            painter.line_segment(
                [Pos2::new(x0, y), Pos2::new(x1, y)],
                Stroke::new(colors.stroke_thick, color),
            );
            painter.line_segment(
                [Pos2::new(x0, y - 2.5), Pos2::new(x0, y)],
                Stroke::new(colors.stroke_medium, color),
            );
            painter.line_segment(
                [Pos2::new(x1, y - 2.5), Pos2::new(x1, y)],
                Stroke::new(colors.stroke_medium, color),
            );
        }
    }
    let _ = Vec2::ZERO;
}
