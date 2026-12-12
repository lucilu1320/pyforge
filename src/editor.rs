//! The code editor: the content layer. Deliberately plain — no glass here.
//!
//! egui's `TextEdit` supplies caret, selection, clipboard, IME and undo. This
//! module adds what makes it a code editor: a line gutter, current-line and
//! bracket highlighting, indent guides, Python-aware typing, and search
//! marks. All decoration is painted only for the lines on screen.

use std::path::{Path, PathBuf};

use egui::text::{CCursor, CCursorRange};
use egui::text_edit::TextEditState;
use egui::{Align, Align2, Event, Id, Key, Layout, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};

use crate::fonts;
use crate::grammar;
use crate::highlight::Colouring;
use crate::highlight::{Highlighter, Hit};
use crate::kind::Kind;
use crate::lang::{self, Lang};
use crate::text_ops as ops;
use crate::widgets::{self, Env};

#[derive(Clone, Copy, PartialEq)]
pub enum Reveal {
    Caret,
    Center,
}

pub struct Buffer {
    pub id: Id,
    pub path: Option<PathBuf>,
    pub title: String,
    pub text: String,
    pub dirty: bool,
    pub crlf: bool,
    /// The language the file is written in.
    pub lang: Lang,
    /// How typing behaves in that language.
    pub rules: ops::Rules,
    /// How the text is coloured.
    pub colouring: Colouring,
    /// Prose to be read, such as Markdown or a text file, not code.
    pub prose: bool,
    /// Whether the reading view, or for a table the table view, is showing
    /// instead of the editor.
    pub reading: bool,
    /// Whether this is a file of rows and columns, such as CSV, which has a
    /// table view.
    pub table: bool,
    /// The table read from the text, and the hash of the text it was read
    /// from, kept between frames.
    pub sheet: Option<(u64, crate::table::Table)>,
    /// The workbook this tab shows, if it shows one. Such a tab has no text
    /// of its own: the file is looked at and never written.
    pub book: Option<crate::book::Book>,
    /// What kind of document this is, if it is one Stoke does not show
    /// itself and hands to another app. Such a tab has no text either.
    pub outside: Option<crate::outside::Kind>,
    /// The Word document this tab shows, if it shows one. The tab's text is
    /// then what Stoke made of the document to show it, and must never be
    /// written back over the document.
    pub doc: Option<crate::book::Doc>,
    pub hl: Highlighter,
    saved_hash: u64,
    /// Selection as (anchor, head) char offsets, refreshed every frame.
    pub sel: (usize, usize),
    pub line: usize,
    pub col: usize,
    pub want_focus: bool,
    pub reveal: Option<Reveal>,
    /// A selection to apply on the next frame, and how to bring it into view.
    pending: Option<((usize, usize), Reveal)>,
    last_sig: (usize, usize, usize),
    /// Input held back for one frame to keep keystrokes in order.
    deferred: Vec<Event>,
}

/// The largest file that is opened as text.
const MAX_FILE: u64 = 8 * 1024 * 1024;

impl Buffer {
    pub fn untitled(serial: u64, n: usize) -> Self {
        let mut b = Self {
            id: Id::unique(("buffer", serial)),
            path: None,
            title: if n <= 1 {
                "Untitled".into()
            } else {
                format!("Untitled {n}")
            },
            text: String::new(),
            dirty: false,
            crlf: false,
            // A new file with no name yet is taken to be Python.
            lang: Lang::Python,
            rules: ops::Rules::PYTHON,
            colouring: Colouring::Python,
            prose: false,
            reading: false,
            table: false,
            sheet: None,
            book: None,
            outside: None,
            doc: None,
            hl: Highlighter::default(),
            saved_hash: 0,
            sel: (0, 0),
            line: 1,
            col: 1,
            want_focus: true,
            reveal: None,
            pending: None,
            last_sig: (0, 0, 0),
            deferred: Vec::new(),
        };
        b.hl.sync(&b.text, b.colouring);
        b.saved_hash = b.hl.hash();
        b
    }

    pub fn open(serial: u64, path: &Path) -> Result<Self, String> {
        // A named pipe or a device can be dropped on the window like any
        // file, and reading one never ends. So only a regular file is read,
        // and no more of it than the limit, however long it claims to be.
        use std::io::Read;
        let file = crate::files::open_regular(path).map_err(|e| e.to_string())?;
        let mut bytes = Vec::new();
        file.take(MAX_FILE + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 > MAX_FILE {
            return Err("file is larger than 8 MB".into());
        }
        let raw = String::from_utf8(bytes).map_err(|_| "not a UTF-8 text file".to_string())?;
        let crlf = raw.contains("\r\n");
        let text = if crlf { raw.replace("\r\n", "\n") } else { raw };
        let mut b = Self::untitled(serial, 1);
        b.title = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "file".into());
        b.path = Some(path.to_path_buf());
        b.text = text;
        b.crlf = crlf;
        b.classify();
        // Prose is opened to be read; the toolbar switches to editing.
        b.reading = b.prose || b.table;
        b.hl = Highlighter::default();
        b.hl.sync(&b.text, b.colouring);
        b.saved_hash = b.hl.hash();
        b.pending = Some(((0, 0), Reveal::Caret));
        Ok(b)
    }

    /// A tab for a workbook, which `book` is reading or has read.
    pub fn open_book(serial: u64, path: &Path, book: crate::book::Book) -> Self {
        let mut b = Self::untitled(serial, 1);
        b.title = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "workbook".into());
        b.path = Some(path.to_path_buf());
        b.classify();
        b.book = Some(book);
        b
    }

    /// A tab for a document that is handed to another app.
    pub fn open_outside(serial: u64, path: &Path, kind: crate::outside::Kind) -> Self {
        let mut b = Self::untitled(serial, 1);
        b.title = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "document".into());
        b.path = Some(path.to_path_buf());
        b.classify();
        // Whatever its name suggests, it is not read or edited here.
        b.prose = false;
        b.table = false;
        b.reading = false;
        b.outside = Some(kind);
        b
    }

    /// A tab for a Word document, which `doc` is reading or has read.
    pub fn open_doc(serial: u64, path: &Path, doc: crate::book::Doc) -> Self {
        let mut b = Self::untitled(serial, 1);
        b.title = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "document".into());
        b.path = Some(path.to_path_buf());
        b.classify();
        b.prose = false;
        b.table = false;
        b.reading = false;
        b.doc = Some(doc);
        b
    }

    /// Puts a Word document's text, as read, into its tab to be shown.
    pub fn show_document(&mut self, markdown: String) {
        self.text = markdown;
        // The text is as it came, so there is nothing unsaved about it.
        self.hl.sync(&self.text, self.colouring);
        self.saved_hash = self.hl.hash();
        self.dirty = false;
    }

    /// Whether the tab only shows a file, and holds none of it as text.
    pub fn view_only(&self) -> bool {
        self.book.is_some() || self.outside.is_some() || self.doc.is_some()
    }

    pub fn save(&mut self) -> Result<(), String> {
        // Such a tab holds none of its file. Writing the tab's text would
        // put nothing where the file was.
        if self.view_only() {
            return Err("this file is shown here, not edited".into());
        }
        let Some(path) = self.path.clone() else {
            return Err("no file name".into());
        };
        let out = if self.crlf {
            self.text.replace('\n', "\r\n")
        } else {
            self.text.clone()
        };
        std::fs::write(&path, out).map_err(|e| e.to_string())?;
        self.hl.sync(&self.text, self.colouring);
        self.saved_hash = self.hl.hash();
        self.dirty = false;
        Ok(())
    }

    pub fn set_path(&mut self, path: PathBuf) {
        self.title = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "file".into());
        self.path = Some(path);
        self.classify();
        // The view is not switched under the user while they are typing.
        self.reading &= self.prose || self.table;
        self.hl = Highlighter::default();
    }

    /// Works out what the file is from its name and its first line: whether
    /// it is prose, what language it is in, and so how it is coloured and
    /// how typing behaves in it.
    fn classify(&mut self) {
        let first_line = self.text.lines().next().unwrap_or("");
        self.table = crate::table::is_table(&self.title);
        self.prose = !self.table && Kind::of(&self.title, false) == Kind::Doc;
        self.lang = if self.prose {
            Lang::Other
        } else {
            Lang::of(&self.title, first_line)
        };
        // A small settings file, which no grammar knows and Stoke colours
        // with a tokenizer of its own.
        let settings = crate::conf::Flavour::of(&self.title)
            .filter(|_| self.lang == Lang::Other && !self.prose && !self.table);
        self.colouring = match (self.lang, settings) {
            (Lang::Python, _) => Colouring::Python,
            (_, Some(flavour)) => Colouring::Conf(flavour),
            _ => grammar::for_file(&self.title, first_line)
                .map_or(Colouring::Plain, Colouring::Grammar),
        };
        self.rules = ops::Rules {
            // Every one of those settings files takes `#` for a note.
            comment: settings
                .map(|_| "#")
                .or_else(|| lang::comment_marker(&self.title, self.lang)),
            colon_blocks: self.lang == Lang::Python,
        };
    }

    pub fn goto_line(&mut self, line: usize) {
        self.hl.sync(&self.text, self.colouring);
        let starts = self.hl.line_starts();
        let idx = line.saturating_sub(1).min(starts.len().saturating_sub(1));
        let c = ops::byte_to_char(&self.text, starts[idx]);
        self.pending = Some(((c, c), Reveal::Center));
        self.want_focus = true;
    }

    pub fn selected_text(&self) -> Option<String> {
        let (a, z) = ops::norm(self.sel);
        if a == z {
            return None;
        }
        let (ba, bz) = (
            ops::char_to_byte(&self.text, a),
            ops::char_to_byte(&self.text, z),
        );
        let s = &self.text[ba..bz];
        if s.contains('\n') || s.len() > 200 {
            None
        } else {
            Some(s.to_string())
        }
    }

    fn refresh_dirty(&mut self) {
        self.hl.sync(&self.text, self.colouring);
        self.dirty = self.hl.hash() != self.saved_hash;
    }
}

#[derive(Default)]
pub struct Find {
    pub open: bool,
    pub query: String,
    pub replace: String,
    pub case: bool,
    pub with_replace: bool,
    pub hits: Vec<Hit>,
    pub current: Option<usize>,
    pub focus: bool,
    key: u64,
}

impl Find {
    /// Recomputes matches when the query, options or text changed.
    pub fn sync(&mut self, buf: &Buffer) {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        buf.hl.hash().hash(&mut h);
        self.query.hash(&mut h);
        self.case.hash(&mut h);
        self.open.hash(&mut h);
        buf.id.hash(&mut h);
        let key = h.finish();
        if key == self.key {
            return;
        }
        self.key = key;
        self.hits = if self.open {
            crate::highlight::find_all(&buf.text, &self.query, self.case)
        } else {
            Vec::new()
        };
        if self.hits.is_empty() {
            self.current = None;
        } else if let Some(c) = self.current {
            self.current = Some(c.min(self.hits.len() - 1));
        }
    }

    /// Moves to the next/previous match relative to the caret.
    pub fn step(&mut self, buf: &mut Buffer, forward: bool) {
        if self.hits.is_empty() {
            return;
        }
        let caret = ops::norm(buf.sel);
        let n = self.hits.len();
        let idx = if forward {
            let from = if caret.0 != caret.1 { caret.1 } else { caret.0 };
            self.hits.iter().position(|h| h.start >= from).unwrap_or(0)
        } else {
            self.hits
                .iter()
                .rposition(|h| h.start < caret.0)
                .unwrap_or(n - 1)
        };
        self.current = Some(idx);
        let h = self.hits[idx];
        buf.pending = Some(((h.start, h.end), Reveal::Center));
    }

    pub fn replace_current(&mut self, buf: &mut Buffer) {
        let Some(i) = self.current else {
            self.step(buf, true);
            return;
        };
        let Some(h) = self.hits.get(i).copied() else {
            return;
        };
        let (a, z) = (
            ops::char_to_byte(&buf.text, h.start),
            ops::char_to_byte(&buf.text, h.end),
        );
        buf.text.replace_range(a..z, &self.replace);
        let c = h.start + self.replace.chars().count();
        buf.sel = (c, c);
        buf.refresh_dirty();
        self.sync(buf);
        self.step(buf, true);
    }

    pub fn replace_all(&mut self, buf: &mut Buffer) -> usize {
        let n = self.hits.len();
        for h in self.hits.clone().iter().rev() {
            let (a, z) = (
                ops::char_to_byte(&buf.text, h.start),
                ops::char_to_byte(&buf.text, h.end),
            );
            buf.text.replace_range(a..z, &self.replace);
        }
        buf.refresh_dirty();
        self.sync(buf);
        n
    }
}

fn set_cursor(ctx: &egui::Context, id: Id, sel: (usize, usize)) {
    let mut st = TextEditState::load(ctx, id).unwrap_or_default();
    st.cursor.set_char_range(Some(CCursorRange::two(
        CCursor::new(sel.0),
        CCursor::new(sel.1),
    )));
    st.store(ctx, id);
}

fn delete_selection(text: &mut String, sel: (usize, usize)) -> usize {
    let (a, z) = ops::norm(sel);
    if a != z {
        let (ba, bz) = (ops::char_to_byte(text, a), ops::char_to_byte(text, z));
        text.replace_range(ba..bz, "");
    }
    a
}

/// True for events this module may want to handle itself.
fn is_candidate(ev: &Event) -> bool {
    match ev {
        Event::Key {
            key,
            pressed: true,
            modifiers: m,
            ..
        } => {
            let plain = !m.command && !m.ctrl && !m.alt && !m.mac_cmd;
            match key {
                Key::Enter | Key::Tab | Key::Backspace | Key::PageUp | Key::PageDown => plain,
                Key::Slash | Key::D => m.command && !m.shift && !m.alt,
                Key::ArrowUp | Key::ArrowDown => m.alt && !m.command && !m.ctrl && !m.shift,
                _ => false,
            }
        }
        Event::Text(t) => {
            let mut it = t.chars();
            matches!(
                (it.next(), it.next()),
                (Some('(' | ')' | '[' | ']' | '{' | '}' | '"' | '\''), None)
            )
        }
        _ => false,
    }
}

/// True for events `TextEdit` will act on in a way that moves the caret or
/// changes the text.
fn edits_text(ev: &Event) -> bool {
    match ev {
        Event::Text(_) | Event::Paste(_) | Event::Cut | Event::Ime(_) => true,
        Event::PointerButton { pressed: true, .. } => true,
        // A printable key also sends a bare key-press, which `TextEdit`
        // ignores; only navigation, deletion and chorded keys count.
        Event::Key {
            key,
            pressed: true,
            modifiers: m,
            ..
        } => {
            m.command
                || m.ctrl
                || m.mac_cmd
                || m.alt
                || matches!(
                    key,
                    Key::ArrowLeft
                        | Key::ArrowRight
                        | Key::ArrowUp
                        | Key::ArrowDown
                        | Key::Home
                        | Key::End
                        | Key::Backspace
                        | Key::Delete
                        | Key::Enter
                        | Key::Tab
                        | Key::PageUp
                        | Key::PageDown
                )
        }
        _ => false,
    }
}

/// Intercepts the keys that need code-aware behaviour before `TextEdit` sees
/// them. Returns true if the buffer or caret was changed here.
///
/// Several events can arrive in one frame and their order is the order the
/// user typed in. This function runs before `TextEdit` does, so it may only
/// act on an event if nothing earlier in the frame is still waiting for
/// `TextEdit`. Otherwise `range(` typed fast would become `rang(e`. Anything
/// it cannot take in order is held back and replayed on the next frame.
fn handle_keys(ui: &mut Ui, buf: &mut Buffer, page_rows: usize) -> bool {
    let ctx = ui.ctx().clone();
    let mut events = std::mem::take(&mut buf.deferred);
    events.extend(ui.input_mut(|i| std::mem::take(&mut i.events)));

    let range = TextEditState::load(&ctx, buf.id).and_then(|s| s.cursor.char_range());
    let Some(range) = range else {
        ui.input_mut(|i| i.events = events);
        return false;
    };
    let mut sel = (range.secondary.index.0, range.primary.index.0);
    let mut touched = false;
    let mut left_for_egui = false;
    let rules = buf.rules;
    let text = &mut buf.text;

    let mut keep = Vec::with_capacity(events.len());
    let mut iter = events.into_iter();
    while let Some(ev) = iter.next() {
        if !is_candidate(&ev) {
            left_for_egui |= edits_text(&ev);
            keep.push(ev);
            continue;
        }
        if left_for_egui {
            // Out of turn: hold this and everything after it for next frame.
            buf.deferred.push(ev);
            buf.deferred.extend(iter);
            ctx.request_repaint();
            break;
        }
        let mut consumed = false;
        match &ev {
            Event::Key {
                key, modifiers: m, ..
            } => match key {
                Key::Enter if !m.shift => {
                    let c = delete_selection(text, sel);
                    let c = ops::smart_newline(text, c, &rules);
                    sel = (c, c);
                    consumed = true;
                }
                Key::Tab => {
                    sel = if m.shift {
                        ops::dedent(text, sel)
                    } else {
                        ops::indent(text, sel)
                    };
                    consumed = true;
                }
                Key::Backspace if !m.shift && sel.0 == sel.1 => {
                    if let Some(c) = ops::backspace_pair(text, sel.0)
                        .or_else(|| ops::smart_backspace(text, sel.0))
                    {
                        sel = (c, c);
                        consumed = true;
                    }
                }
                Key::Slash => {
                    sel = ops::toggle_comment(text, sel, &rules);
                    consumed = true;
                }
                Key::D => {
                    let c = ops::duplicate_line(text, sel.1);
                    sel = (c, c);
                    consumed = true;
                }
                Key::ArrowUp | Key::ArrowDown => {
                    let c = ops::move_line(text, sel.1, *key == Key::ArrowUp);
                    sel = (c, c);
                    consumed = true;
                }
                Key::PageUp | Key::PageDown => {
                    let (line, col) = ops::locate(text, sel.1);
                    let total = text.matches('\n').count() + 1;
                    let target = if *key == Key::PageUp {
                        line.saturating_sub(page_rows).max(1)
                    } else {
                        (line + page_rows).min(total)
                    };
                    let mut b = 0usize;
                    for _ in 1..target {
                        b = ops::line_end(text, b) + 1;
                    }
                    let b = b.min(text.len());
                    let le = ops::line_end(text, b);
                    let len = text[b..le].chars().count();
                    let c = ops::byte_to_char(text, b) + (col - 1).min(len);
                    sel = if m.shift { (sel.0, c) } else { (c, c) };
                    consumed = true;
                }
                _ => {}
            },
            Event::Text(t) => {
                if let Some(ch) = t.chars().next() {
                    sel = ops::type_char(text, sel, ch);
                    consumed = true;
                }
            }
            _ => {}
        }
        if consumed {
            touched = true;
        } else {
            // A candidate this module declined (plain Backspace, Shift+Enter).
            left_for_egui |= edits_text(&ev);
            keep.push(ev);
        }
    }
    ui.input_mut(|i| i.events = keep);
    if touched {
        set_cursor(&ctx, buf.id, sel);
        buf.reveal = Some(Reveal::Caret);
    }
    touched
}

pub fn show(
    ui: &mut Ui,
    env: &Env,
    buf: &mut Buffer,
    rect: Rect,
    top_inset: f32,
    font_size: f32,
    find: &Find,
) {
    let t = env.theme;
    let ctx = ui.ctx().clone();
    let font = fonts::mono(font_size);
    let line_h = (font_size * 1.55).round();
    let char_w = ui.fonts_mut(|f| f.glyph_width(&font, 'm'));
    let page_rows = (((rect.height() - top_inset) / line_h) as usize)
        .saturating_sub(2)
        .max(1);

    let mut ui = widgets::child(ui, rect, Layout::top_down(Align::Min), buf.id);
    ui.set_clip_rect(rect);

    let mut changed = false;
    if ui.memory(|m| m.has_focus(buf.id)) {
        changed |= handle_keys(&mut ui, buf, page_rows);
    } else {
        buf.deferred.clear();
    }
    if let Some((sel, how)) = buf.pending.take() {
        set_cursor(&ctx, buf.id, sel);
        buf.sel = sel;
        buf.reveal = Some(how);
    }
    if buf.want_focus {
        ui.memory_mut(|m| m.request_focus(buf.id));
        buf.want_focus = false;
    }

    buf.hl.sync(&buf.text, buf.colouring);
    if buf.hl.unfinished() {
        // A slow grammar colours a long file a slice at a time, one slice a
        // frame, so that the window never waits on it.
        ui.ctx().request_repaint();
    }
    let digits = buf.hl.line_count().to_string().len().max(2);
    let num_font = fonts::mono((font_size * 0.86).max(9.0));
    let gutter_w = (18.0 + digits as f32 * char_w + 16.0).round();
    let viewport = rect;
    let gutter_id = buf.id.with("gutter");

    // One scroll area for both axes. The gutter is not a second pane: it is
    // painted over the text at the viewport's left edge, so it stays put
    // while lines slide beneath it and scroll-to-caret works on both axes.
    egui::ScrollArea::both()
        .id_salt(buf.id.with("scroll"))
        .auto_shrink([false, false])
        .show(&mut ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            ui.add_space(top_inset);
            let band = ui.painter().add(Shape::Noop);

            ui.horizontal_top(|ui| {
                ui.add_space(gutter_w);
                let under_text = ui.painter().add(Shape::Noop);
                let text_w = (viewport.width() - gutter_w).max(80.0);
                let rows = (((viewport.height() - top_inset) / line_h).ceil() as usize).max(4);

                let Buffer {
                    text,
                    hl,
                    colouring,
                    id,
                    ..
                } = buf;
                let colouring = *colouring;
                let mut layouter = |ui: &Ui, s: &dyn egui::TextBuffer, _w: f32| {
                    hl.layout(ui, s.as_str(), &t, &font, line_h, colouring)
                };
                let out = egui::TextEdit::multiline(text)
                    .id(*id)
                    .font(font.clone())
                    .frame(egui::Frame::NONE)
                    .lock_focus(true)
                    .desired_width(text_w - 28.0)
                    .desired_rows(rows)
                    .margin(egui::Margin {
                        left: 0,
                        right: 28,
                        top: 0,
                        bottom: 0,
                    })
                    .layouter(&mut layouter)
                    .show(ui);

                if out.response.changed() {
                    changed = true;
                }
                let galley = out.galley.clone();
                let gpos = out.galley_pos;
                let clip = ui.clip_rect();
                let painter = ui.painter().clone();

                // Visible row window.
                let n_rows = galley.rows.len();
                let first = (((clip.top() - gpos.y) / line_h).floor().max(0.0) as usize)
                    .min(n_rows.saturating_sub(1));
                let last = (((clip.bottom() - gpos.y) / line_h).ceil().max(0.0) as usize)
                    .min(n_rows.saturating_sub(1));
                let mut under: Vec<Shape> = Vec::new();

                // `TextEdit` only reports a caret while it has focus. The buffer
                // keeps its own copy so the current line, the status read-out
                // and "reveal" keep working while focus is in the find field.
                if let Some(cr) = out.cursor_range {
                    buf.sel = (cr.secondary.index.0, cr.primary.index.0);
                }
                let (a, b) = buf.sel;
                let primary = CCursor::new(b);
                let caret_row = galley.layout_from_cursor(primary).row;
                let caret = galley.pos_from_cursor(primary).translate(gpos.to_vec2());

                let sig = (a, b, buf.text.len());
                if buf.reveal.is_some() || sig != buf.last_sig {
                    // Keep the caret clear of the pinned gutter and the
                    // floating toolbar, not merely inside the viewport.
                    let target = Rect::from_min_max(
                        pos2(
                            caret.left() - gutter_w - char_w * 4.0,
                            caret.top() - top_inset - line_h,
                        ),
                        pos2(caret.right() + char_w * 8.0, caret.bottom() + line_h * 2.5),
                    );
                    if buf.reveal == Some(Reveal::Center) {
                        ui.scroll_to_rect(target, Some(Align::Center));
                    } else {
                        // Following the caret must be immediate, or held
                        // arrow keys outrun the animation.
                        ui.scroll_to_rect_animation(
                            target,
                            None,
                            egui::style::ScrollAnimation::none(),
                        );
                    }
                    let (line, col) = ops::locate(&buf.text, b);
                    buf.line = line;
                    buf.col = col;
                }
                buf.last_sig = sig;
                buf.reveal = None;

                // Matching bracket pair.
                if a == b {
                    let caret_byte = ops::char_to_byte(&buf.text, b);
                    if let Some((x, y)) = ops::bracket_match(buf.hl.brackets(), caret_byte) {
                        for byte in [x, y] {
                            let ci = ops::byte_to_char(&buf.text, byte);
                            let r = galley
                                .pos_from_cursor(CCursor::new(ci))
                                .translate(gpos.to_vec2());
                            let cell = Rect::from_min_size(
                                pos2(r.left() - 0.5, r.top() + 1.0),
                                vec2(char_w + 1.0, r.height() - 2.0),
                            );
                            under.push(Shape::rect_filled(cell, 3.0, t.bracket));
                        }
                    }
                }

                // Search marks, visible lines only.
                if !find.hits.is_empty() {
                    let lo = find.hits.partition_point(|h| h.line < first);
                    for (i, h) in find.hits.iter().enumerate().skip(lo) {
                        if h.line > last {
                            break;
                        }
                        let r0 = galley
                            .pos_from_cursor(CCursor::new(h.start))
                            .translate(gpos.to_vec2());
                        let r1 = galley
                            .pos_from_cursor(CCursor::new(h.end))
                            .translate(gpos.to_vec2());
                        let cell = Rect::from_min_max(
                            pos2(r0.left(), r0.top() + 1.0),
                            pos2(r1.left(), r0.bottom() - 1.0),
                        )
                        .expand2(vec2(1.0, 0.0));
                        under.push(Shape::rect_filled(cell, 3.0, t.find_hit));
                        if find.current == Some(i) {
                            // The match you are on is ringed, not flooded, so
                            // the syntax colours inside it stay readable.
                            under.push(Shape::rect_stroke(
                                cell,
                                3.0,
                                Stroke::new(1.5_f32, t.find_ring),
                                egui::StrokeKind::Inside,
                            ));
                        }
                    }
                }
                painter.set(under_text, Shape::Vec(under));

                // Indent guides.
                if n_rows > 0 && char_w > 0.0 {
                    let starts = buf.hl.line_starts();
                    let bytes = buf.text.as_bytes();
                    let indent_of = |line: usize| -> Option<usize> {
                        let s = *starts.get(line)?;
                        let mut n = 0;
                        let mut i = s;
                        while i < bytes.len() && bytes[i] == b' ' {
                            n += 1;
                            i += 1;
                        }
                        if i >= bytes.len() || bytes[i] == b'\n' {
                            None // blank line
                        } else {
                            Some(n)
                        }
                    };
                    for line in first..=last {
                        let cols = match indent_of(line) {
                            Some(n) => n,
                            None => {
                                // Blank: bridge the gap between neighbours.
                                let up = (0..line).rev().take(200).find_map(indent_of).unwrap_or(0);
                                let down = (line + 1..starts.len())
                                    .take(200)
                                    .find_map(indent_of)
                                    .unwrap_or(0);
                                up.min(down)
                            }
                        };
                        let Some(row) = galley.rows.get(line) else {
                            continue;
                        };
                        let y0 = gpos.y + row.rect().top();
                        let mut k = ops::INDENT;
                        while k < cols {
                            let x = (gpos.x + k as f32 * char_w).round() + 0.5;
                            painter.line_segment(
                                [pos2(x, y0), pos2(x, y0 + line_h)],
                                Stroke::new(1.0_f32, t.guide),
                            );
                            k += ops::INDENT;
                        }
                    }
                }

                // Current-line band under the text…
                let row_y = |line: usize| galley.rows.get(line).map(|r| gpos.y + r.rect().top());
                let band_rect = row_y(caret_row).filter(|_| a == b).map(|y| {
                    Rect::from_min_max(pos2(viewport.left(), y), pos2(viewport.right(), y + line_h))
                });
                if let Some(r) = band_rect {
                    painter.set(band, Shape::rect_filled(r, 0.0, t.current_line));
                }

                // …then the gutter over it, pinned to the viewport edge.
                let gutter = Rect::from_min_max(
                    pos2(viewport.left(), clip.top()),
                    pos2(viewport.left() + gutter_w - 2.0, clip.bottom()),
                );
                painter.rect_filled(gutter, 0.0, t.bg);
                if let Some(r) = band_rect {
                    painter.rect_filled(r.intersect(gutter), 0.0, t.current_line);
                }
                for line in first..=last {
                    let Some(y) = row_y(line) else { continue };
                    painter.text(
                        pos2(gutter.right() - 14.0, y + line_h * 0.5),
                        Align2::RIGHT_CENTER,
                        (line + 1).to_string(),
                        num_font.clone(),
                        if line == caret_row {
                            t.label2
                        } else {
                            t.label4
                        },
                    );
                }

                // Clicking a line number selects that line.
                let resp = ui.interact(gutter, gutter_id, Sense::click());
                if let (true, Some(p)) = (resp.clicked(), resp.interact_pointer_pos()) {
                    let line = (((p.y - gpos.y) / line_h).floor().max(0.0) as usize)
                        .min(n_rows.saturating_sub(1));
                    let starts = buf.hl.line_starts();
                    let s = ops::byte_to_char(&buf.text, starts[line.min(starts.len() - 1)]);
                    let e = match starts.get(line + 1) {
                        Some(next) => ops::byte_to_char(&buf.text, *next),
                        None => buf.text.chars().count(),
                    };
                    buf.pending = Some(((s, e), Reveal::Caret));
                    buf.want_focus = true;
                }
            });

            // Room to scroll the last line up off the bottom edge; clicking
            // it puts the caret at the end, as people expect.
            let (_, resp) =
                ui.allocate_exact_size(vec2(10.0, viewport.height() * 0.45), Sense::hover());
            let below = Rect::from_min_max(
                pos2(viewport.left(), resp.rect.top()),
                pos2(viewport.right(), resp.rect.bottom()),
            );
            if ui
                .interact(below, buf.id.with("below"), Sense::click())
                .clicked()
            {
                let end = buf.text.chars().count();
                buf.pending = Some(((end, end), Reveal::Caret));
                buf.want_focus = true;
            }
        });

    if changed {
        buf.refresh_dirty();
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_documents_tab_is_never_written_over_the_document() {
        // Work on a copy: this test is about not destroying the file.
        let dir = std::env::temp_dir().join(format!("stoke-doc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("sample.docx");
        let original = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join("sample.docx");
        std::fs::copy(&original, &path).unwrap();
        let before = std::fs::read(&path).unwrap();

        let doc = crate::book::Doc::failed("not read by the helper in this test");
        let mut b = Buffer::open_doc(1, &path, doc);
        b.show_document("# Hiring report\n".to_string());
        assert_eq!(b.title, "sample.docx");
        assert!(b.view_only());
        // The tab now holds text, but it is Stoke's rendering of the
        // document, not the document. It is not something to save.
        assert!(!b.text.is_empty() && !b.dirty);
        assert!(b.save().is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_document_handed_to_another_app_is_never_written() {
        let dir = std::env::temp_dir().join(format!("stoke-handed-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("talk.pptx");
        let before = b"PK\x03\x04 slides, as far as this test goes".to_vec();
        std::fs::write(&path, &before).unwrap();

        let mut b = Buffer::open_outside(1, &path, crate::outside::Kind::Slides);
        assert_eq!(b.title, "talk.pptx");
        assert!(b.view_only());
        assert!(b.text.is_empty() && !b.dirty && !b.prose && !b.table);
        // The tab holds none of the file. Saving it would empty the file.
        assert!(b.save().is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
        // An ordinary tab is not view only.
        assert!(!Buffer::untitled(2, 1).view_only());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_workbook_is_looked_at_and_never_written() {
        // Work on a copy: this test is about not destroying the file.
        let dir = std::env::temp_dir().join(format!("stoke-book-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("sample.xlsx");
        let original = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join("sample.xlsx");
        std::fs::copy(&original, &path).unwrap();
        let before = std::fs::read(&path).unwrap();

        let book = crate::book::Book::failed("not read in this test");
        let mut b = Buffer::open_book(1, &path, book);
        assert!(b.book.is_some());
        assert_eq!(b.title, "sample.xlsx");
        // Nothing of the editor applies to it.
        assert!(b.text.is_empty() && !b.dirty && !b.prose && !b.table);

        // The tab holds no text. Saving it like any other tab would write
        // that nothing over the workbook.
        assert!(b.save().is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_files_get_colours_and_a_comment_mark_of_their_own() {
        use crate::conf::Flavour;
        let dir = std::env::temp_dir().join(format!("stoke-conf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, flavour) in [
            (".env", Flavour::Env),
            (".gitignore", Flavour::Paths),
            ("pyproject.toml", Flavour::Toml),
            ("setup.cfg", Flavour::Ini),
            ("requirements.txt", Flavour::Requirements),
            ("Dockerfile", Flavour::Docker),
            ("Cargo.lock", Flavour::Toml),
        ] {
            let path = dir.join(name);
            std::fs::write(&path, "# note\n").unwrap();
            let b = Buffer::open(1, &path).unwrap();
            assert!(
                matches!(b.colouring, Colouring::Conf(f) if f == flavour),
                "{name}"
            );
            // They are edited, not read like prose, and `#` comments a line.
            assert!(!b.prose && !b.reading, "{name}");
            assert_eq!(b.rules.comment, Some("#"), "{name}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_csv_file_opens_as_a_table() {
        let dir = std::env::temp_dir().join(format!("stoke-table-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, table) in [
            ("sales.csv", true),
            ("genes.tsv", true),
            ("notes.md", false),
            ("main.py", false),
        ] {
            let path = dir.join(name);
            std::fs::write(&path, "a,b\n1,2\n").unwrap();
            let b = Buffer::open(1, &path).unwrap();
            assert_eq!(b.table, table, "{name}");
            // A table is opened to be looked at, as prose is to be read.
            assert_eq!(b.reading, table || b.prose, "{name}");
            // It is data, not prose: it gets the table, not the reading view.
            assert!(!(b.table && b.prose), "{name}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn opened(name: &str) -> Buffer {
        let dir = std::env::temp_dir().join(format!("stoke-editor-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, "hello\n").unwrap();
        Buffer::open(1, &path).unwrap()
    }

    #[test]
    fn prose_opens_in_the_reading_view_and_code_in_the_editor() {
        for name in ["README.md", "notes.txt", "LICENSE"] {
            let b = opened(name);
            assert!(b.prose && b.reading, "{name}");
            assert_ne!(b.lang, Lang::Python, "{name}");
        }
        for name in ["main.py", "requirements.txt", "pyproject.toml", "run.sh"] {
            let b = opened(name);
            assert!(!b.prose && !b.reading, "{name}");
        }
    }

    #[test]
    fn a_file_gets_its_languages_colours_and_typing_rules() {
        let java = opened("Main.java");
        assert_eq!(java.lang, Lang::Java);
        assert_eq!(java.rules.comment, Some("//"));
        assert!(!java.rules.colon_blocks);
        assert!(matches!(java.colouring, Colouring::Grammar(_)));

        let python = opened("main.py");
        assert_eq!(python.lang, Lang::Python);
        assert_eq!(python.rules, ops::Rules::PYTHON);
        assert!(matches!(python.colouring, Colouring::Python));

        // A file nothing is known about is shown plain, with no rules.
        let other = opened("data.unknownext");
        assert_eq!(other.lang, Lang::Other);
        assert_eq!(other.rules.comment, None);
        assert!(matches!(other.colouring, Colouring::Plain));

        // A name with no extension is no longer assumed to be Python.
        assert_eq!(opened("Dockerfile").lang, Lang::Other);
    }

    #[test]
    fn saving_under_a_new_name_updates_what_the_file_is() {
        let mut b = opened("draft.py");
        b.set_path(PathBuf::from("/tmp/draft.md"));
        assert!(b.prose);
        // The view is not switched under the user while they are typing.
        assert!(!b.reading);
    }
}
