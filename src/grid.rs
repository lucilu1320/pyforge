//! The table view: a file of rows and columns, such as CSV, drawn as a table
//! to be looked at. Editing happens in the text, as for prose.

use egui::{Align, Align2, Layout, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use egui_extras::{Column, TableBuilder};

use crate::editor::Buffer;
use crate::fonts;
use crate::kind::Kind;
use crate::lexer::Tok;
use crate::table::{MAX_COLUMNS, Table};
use crate::widgets::{self, Env, icon};

/// Room left of the table and of the heading above it.
const MARGIN: f32 = 20.0;
/// The narrowest and the widest a column starts out. It can be dragged wider.
const NARROWEST: f32 = 56.0;
const WIDEST: f32 = 340.0;

/// Draws a table file's table. Returns the row, counted from 0 below the
/// header, that was double-clicked to be edited in the text.
pub fn show(
    ui: &mut Ui,
    env: &Env,
    buf: &mut Buffer,
    rect: Rect,
    top_inset: f32,
    font_size: f32,
) -> Option<usize> {
    let t = env.theme;
    // The text can only change in the editor, so the table read from it
    // holds until the text's hash moves.
    let hash = buf.hl.hash();
    if buf.sheet.as_ref().is_none_or(|(of, _)| *of != hash) {
        buf.sheet = Some((hash, Table::read(&buf.title, &buf.text)));
    }
    let (_, table) = buf.sheet.as_ref()?;
    let text = buf.text.as_str();

    let mut child = widgets::child(ui, rect, Layout::top_down(Align::Min), ("table", buf.id));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    let ui = &mut child;
    ui.add_space(top_inset + 14.0);

    // What is being looked at, and how large it is.
    let width = (rect.width() - MARGIN * 2.0).max(120.0);
    let (head, _) = ui.allocate_exact_size(vec2(rect.width(), 50.0), Sense::hover());
    let head = Rect::from_min_size(pos2(head.left() + MARGIN, head.top()), vec2(width, 50.0));
    let p = ui.painter().clone();
    let kind = Kind::of(&buf.title, false);
    icon::file(
        &p,
        pos2(head.left() + 5.0, head.top() + 13.0),
        kind,
        t.kind(kind),
    );
    widgets::text(
        &p,
        pos2(head.left() + 19.0, head.top() + 13.0),
        Align2::LEFT_CENTER,
        &buf.title,
        fonts::strong(14.0),
        t.label,
    );
    let mut summary = table.summary();
    if table.columns > MAX_COLUMNS {
        summary.push_str(&format!("  ·  the first {MAX_COLUMNS} shown"));
    }
    widgets::text(
        &p,
        pos2(head.left() + 19.0, head.top() + 33.0),
        Align2::LEFT_CENTER,
        &summary,
        fonts::ui(12.0),
        t.label3,
    );
    p.line_segment(
        [head.left_bottom(), head.right_bottom()],
        Stroke::new(1.0_f32, t.separator),
    );
    ui.add_space(10.0);

    if table.header.is_empty() {
        widgets::text(
            &p,
            pos2(head.left() + 5.0, head.bottom() + 30.0),
            Align2::LEFT_CENTER,
            "This file has no rows yet. Choose Edit to add some.",
            fonts::ui(13.0),
            t.label2,
        );
        return None;
    }

    let body = fonts::ui(font_size);
    let figures = fonts::mono(font_size);
    let heading = fonts::strong(font_size);
    let row_h = (font_size * 2.0).round();
    // About how wide a character is, to turn a count of them into a width.
    let char_w = widgets::text_width(&p, "0", figures.clone());
    let digits = table.rows().max(1).to_string().len();
    let gutter = (digits as f32 * char_w + 22.0).round();

    let mut edit: Option<usize> = None;
    let rest = ui.available_rect_before_wrap();
    let mut area = widgets::child(ui, rest, Layout::top_down(Align::Min), "table body");
    area.set_clip_rect(rest.intersect(ui.clip_rect()));
    // The table's own colours: the app's text colour is forced otherwise,
    // and the stripes follow the theme instead of egui's grey.
    area.style_mut().visuals.override_text_color = None;
    area.style_mut().visuals.faint_bg_color = t.fill3;
    area.style_mut().interaction.selectable_labels = true;
    egui::ScrollArea::horizontal()
        .id_salt(buf.id.with("table across"))
        .auto_shrink([false, false])
        .show(&mut area, |ui| {
            ui.add_space(MARGIN - 8.0);
            let mut builder = TableBuilder::new(ui)
                .id_salt(buf.id.with("table"))
                .striped(true)
                .sense(Sense::click())
                .cell_layout(Layout::left_to_right(Align::Center))
                .auto_shrink([false, false])
                .column(Column::exact(gutter));
            for chars in &table.widths {
                let wide = (*chars as f32 * char_w + 26.0).clamp(NARROWEST, WIDEST);
                builder = builder.column(
                    Column::initial(wide.round())
                        .at_least(36.0)
                        .clip(true)
                        .resizable(true),
                );
            }
            builder
                .header(row_h + 2.0, |mut row| {
                    row.col(|_| {});
                    for (name, numeric) in table.header.iter().zip(&table.numeric) {
                        row.col(|ui| {
                            cell(ui, name, heading.clone(), t.label, *numeric);
                        });
                    }
                })
                .body(|body_rows| {
                    body_rows.rows(row_h, table.rows(), |mut row| {
                        let index = row.index();
                        row.col(|ui| {
                            cell(
                                ui,
                                &(index + 1).to_string(),
                                figures.clone(),
                                t.label3,
                                true,
                            );
                        });
                        let cells = table.row(text, index);
                        for (column, numeric) in table.numeric.iter().enumerate() {
                            let value = cells.get(column).map_or("", String::as_str);
                            row.col(|ui| {
                                if *numeric {
                                    cell(ui, value, figures.clone(), t.syntax(Tok::Number), true);
                                } else {
                                    cell(ui, value, body.clone(), t.label, false);
                                }
                            });
                        }
                        if row.response().double_clicked() {
                            edit = Some(index);
                        }
                    });
                });
        });
    edit
}

/// One cell: a line of text, cut short where the column ends. Numbers sit
/// against the right edge, so that their digits line up by place.
fn cell(ui: &mut Ui, value: &str, font: egui::FontId, color: egui::Color32, to_the_right: bool) {
    // A cell is one row high: a line break in it is shown as a space.
    let value = if value.contains(['\n', '\r']) {
        value.replace(['\n', '\r'], " ")
    } else {
        value.to_string()
    };
    let label = egui::Label::new(RichText::new(value).font(font).color(color)).truncate();
    if to_the_right {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(6.0);
            ui.add(label);
        });
    } else {
        ui.add_space(6.0);
        ui.add(label);
    }
}
