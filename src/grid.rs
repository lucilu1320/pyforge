//! The table view: rows and columns drawn as a table to be looked at. It
//! shows a CSV file, which is edited as text like any other, and the sheets
//! of an Excel workbook, which Stoke shows and does not change.

use egui::{Align, Align2, Id, Layout, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use egui_extras::{Column, TableBuilder};

use crate::editor::Buffer;
use crate::fonts;
use crate::kind::Kind;
use crate::lexer::Tok;
use crate::table::{MAX_COLUMNS, Table};
use crate::theme::Theme;
use crate::widgets::{self, Env, icon};

/// Room left of the table and of the heading above it.
const MARGIN: f32 = 20.0;
/// The narrowest and the widest a column starts out. It can be dragged wider.
const NARROWEST: f32 = 56.0;
const WIDEST: f32 = 340.0;

/// Draws a CSV file's table. Returns the row, counted from 0 below the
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

    let mut child = widgets::child(ui, rect, Layout::top_down(Align::Min), ("table", buf.id));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    let ui = &mut child;
    ui.add_space(top_inset + 14.0);

    let mut summary = table.summary();
    if table.columns > MAX_COLUMNS {
        summary.push_str(&format!("  ·  the first {MAX_COLUMNS} shown"));
    }
    let head = heading(ui, t, rect.width(), &buf.title, &summary);
    ui.add_space(10.0);
    if table.header.is_empty() {
        note(
            ui,
            t,
            head,
            "This file has no rows yet. Choose Edit to add some.",
        );
        return None;
    }
    body(ui, t, buf.id, table, &buf.text, font_size)
}

/// Draws a workbook: its name, a tab for each sheet, and the sheet chosen.
pub fn show_book(
    ui: &mut Ui,
    env: &Env,
    buf: &mut Buffer,
    rect: Rect,
    top_inset: f32,
    font_size: f32,
) {
    let t = env.theme;
    let (id, title) = (buf.id, buf.title.clone());
    let Some(book) = buf.book.as_mut() else {
        return;
    };
    // The sheets come from a helper process. Until it answers, look again
    // shortly: nothing else would wake the window.
    if book.reading() {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(60));
    }

    let mut child = widgets::child(ui, rect, Layout::top_down(Align::Min), ("book", id));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    let ui = &mut child;
    ui.add_space(top_inset + 14.0);

    let summary = match (book.pages(), book.failure()) {
        (Some(pages), _) => {
            let s = if pages.len() == 1 { "" } else { "s" };
            format!("Workbook  ·  {} sheet{s}  ·  View only", pages.len())
        }
        (None, Some(_)) => "Workbook".to_string(),
        (None, None) => "Workbook  ·  Reading…".to_string(),
    };
    let head = heading(ui, t, rect.width(), &title, &summary);
    ui.add_space(6.0);

    if let Some(why) = book.failure() {
        note(ui, t, head, why);
        return;
    }
    let active = book.active;
    let Some(pages) = book.pages() else {
        return;
    };
    if pages.is_empty() {
        note(ui, t, head, "This workbook has no sheets with cells.");
        return;
    }
    let active = active.min(pages.len() - 1);

    // A tab for each sheet, in the workbook's own order.
    let mut chosen = active;
    egui::ScrollArea::horizontal()
        .id_salt(id.with("sheet tabs"))
        .auto_shrink([false, true])
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add_space(MARGIN);
                ui.spacing_mut().item_spacing.x = 4.0;
                for (i, page) in pages.iter().enumerate() {
                    let name = if page.hidden {
                        format!("{} (hidden)", page.name)
                    } else {
                        page.name.clone()
                    };
                    let font = if i == active {
                        fonts::strong(12.5)
                    } else {
                        fonts::ui(12.5)
                    };
                    let w = widgets::text_width(ui.painter(), &name, font.clone()) + 20.0;
                    let (r, resp) = ui.allocate_exact_size(vec2(w, 28.0), Sense::click());
                    let ink = match (i == active, page.hidden) {
                        (true, _) => t.accent,
                        (false, true) => t.label3,
                        (false, false) => t.label2,
                    };
                    if resp.hovered() && i != active {
                        ui.painter().rect_filled(r, 6.0, t.fill3);
                    }
                    widgets::text(
                        ui.painter(),
                        r.center(),
                        Align2::CENTER_CENTER,
                        &name,
                        font,
                        ink,
                    );
                    if i == active {
                        ui.painter().line_segment(
                            [
                                pos2(r.left() + 8.0, r.bottom() - 1.0),
                                pos2(r.right() - 8.0, r.bottom() - 1.0),
                            ],
                            Stroke::new(2.0_f32, t.accent),
                        );
                    }
                    if resp.clicked() {
                        chosen = i;
                    }
                }
            });
        });

    let page = &pages[active];
    let mut size = page.table.size();
    if page.cut || page.table.columns > MAX_COLUMNS {
        size.push_str("  ·  only part of this sheet is shown");
    }
    let (line, _) = ui.allocate_exact_size(vec2(rect.width(), 24.0), Sense::hover());
    widgets::text(
        ui.painter(),
        pos2(line.left() + MARGIN + 5.0, line.center().y),
        Align2::LEFT_CENTER,
        &size,
        fonts::ui(12.0),
        t.label3,
    );
    if page.table.header.is_empty() {
        note(ui, t, line, "This sheet is empty.");
    } else {
        body(
            ui,
            t,
            id.with(("sheet", active)),
            &page.table,
            &page.text,
            font_size,
        );
    }
    if chosen != active
        && let Some(book) = buf.book.as_mut()
    {
        book.active = chosen;
    }
}

/// What is being looked at and how large it is, over a hairline. Returns the
/// block's rectangle.
pub fn heading(ui: &mut Ui, t: Theme, width: f32, title: &str, summary: &str) -> Rect {
    let (block, _) = ui.allocate_exact_size(vec2(width, 50.0), Sense::hover());
    let head = Rect::from_min_size(
        pos2(block.left() + MARGIN, block.top()),
        vec2((width - MARGIN * 2.0).max(120.0), 50.0),
    );
    let p = ui.painter();
    let kind = Kind::of(title, false);
    icon::file(
        p,
        pos2(head.left() + 5.0, head.top() + 13.0),
        kind,
        t.kind(kind),
    );
    widgets::text(
        p,
        pos2(head.left() + 19.0, head.top() + 13.0),
        Align2::LEFT_CENTER,
        title,
        fonts::strong(14.0),
        t.label,
    );
    widgets::text(
        p,
        pos2(head.left() + 19.0, head.top() + 33.0),
        Align2::LEFT_CENTER,
        summary,
        fonts::ui(12.0),
        t.label3,
    );
    p.line_segment(
        [head.left_bottom(), head.right_bottom()],
        Stroke::new(1.0_f32, t.separator),
    );
    head
}

/// Draws a tab that has only its name and a line of words to show: a file
/// that is still being read, or that could not be.
pub fn show_notice(
    ui: &mut Ui,
    env: &Env,
    (title, summary, words): (&str, &str, &str),
    rect: Rect,
    top_inset: f32,
) {
    let mut child = widgets::child(ui, rect, Layout::top_down(Align::Min), ("notice", title));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    child.add_space(top_inset + 14.0);
    let head = heading(&mut child, env.theme, rect.width(), title, summary);
    note(&child, env.theme, head, words);
}

/// A line of words where the table would be, below `above`.
fn note(ui: &Ui, t: Theme, above: Rect, words: &str) {
    widgets::text(
        ui.painter(),
        pos2(above.left() + 5.0, above.bottom() + 30.0),
        Align2::LEFT_CENTER,
        words,
        fonts::ui(13.0),
        t.label2,
    );
}

/// Draws a table's rows in what is left of `ui`. `text` is what the table
/// was read from. Returns the row that was double-clicked, counted from 0.
fn body(ui: &mut Ui, t: Theme, id: Id, table: &Table, text: &str, font_size: f32) -> Option<usize> {
    let plain = fonts::ui(font_size);
    let figures = fonts::mono(font_size);
    let strong = fonts::strong(font_size);
    let row_h = (font_size * 2.0).round();
    // About how wide a character is, to turn a count of them into a width.
    let char_w = widgets::text_width(ui.painter(), "0", figures.clone());
    let digits = table.rows().max(1).to_string().len();
    let gutter = (digits as f32 * char_w + 22.0).round();

    let mut edit: Option<usize> = None;
    let rest = ui.available_rect_before_wrap();
    let mut area = widgets::child(ui, rest, Layout::top_down(Align::Min), id.with("rows"));
    area.set_clip_rect(rest.intersect(ui.clip_rect()));
    // The table's own colours: the app's text colour is forced otherwise,
    // and the stripes follow the theme instead of egui's grey.
    area.style_mut().visuals.override_text_color = None;
    area.style_mut().visuals.faint_bg_color = t.fill3;
    area.style_mut().interaction.selectable_labels = true;
    egui::ScrollArea::horizontal()
        .id_salt(id.with("across"))
        .auto_shrink([false, false])
        .show(&mut area, |ui| {
            ui.add_space(MARGIN - 8.0);
            let mut builder = TableBuilder::new(ui)
                .id_salt(id.with("table"))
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
                            cell(ui, name, strong.clone(), t.label, *numeric);
                        });
                    }
                })
                .body(|rows| {
                    rows.rows(row_h, table.rows(), |mut row| {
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
                            // A number sits to the right in its own colour.
                            // A heading over a column of numbers does not.
                            let number = *numeric && value.trim().parse::<f64>().is_ok();
                            row.col(|ui| {
                                if number {
                                    cell(ui, value, figures.clone(), t.syntax(Tok::Number), true);
                                } else {
                                    cell(ui, value, plain.clone(), t.label, *numeric);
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
