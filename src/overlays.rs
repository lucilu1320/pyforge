//! Transient surfaces: menus, the command palette, and the sheets that stand
//! in for native file dialogs. One can be open at a time.

use std::path::{Path, PathBuf};

use egui::{Align, Align2, Context, Id, Key, Layout, Pos2, Rect, Sense, Vec2, pos2, vec2};

use crate::app::Action;
use crate::fonts;
use crate::kind::Kind;
use crate::widgets::{self, Btn, Env, icon};

pub enum Outcome {
    Stay,
    Close,
    Do(Vec<Action>),
}

pub enum Overlay {
    None,
    Menu(Menu),
    Palette(Palette),
    Prompt(Prompt),
    Confirm(Confirm),
    Files(FileDialog),
}

impl Overlay {
    pub fn is_open(&self) -> bool {
        !matches!(self, Overlay::None)
    }
    pub fn is_modal(&self) -> bool {
        !matches!(self, Overlay::None | Overlay::Menu(_))
    }
}

fn pressed(ctx: &Context, key: Key) -> bool {
    ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key))
}

// ------------------------------------------------------------------ menu ----

pub enum Entry {
    Item {
        label: String,
        shortcut: String,
        action: Action,
        checked: Option<bool>,
        destructive: bool,
    },
    Separator,
}

impl Entry {
    pub fn item(label: &str, shortcut: impl Into<String>, action: Action) -> Self {
        Entry::Item {
            label: label.into(),
            shortcut: shortcut.into(),
            action,
            checked: None,
            destructive: false,
        }
    }
    pub fn check(label: &str, on: bool, action: Action) -> Self {
        Entry::Item {
            label: label.into(),
            shortcut: String::new(),
            action,
            checked: Some(on),
            destructive: false,
        }
    }
    pub fn destructive(label: &str, action: Action) -> Self {
        Entry::Item {
            label: label.into(),
            shortcut: String::new(),
            action,
            checked: None,
            destructive: true,
        }
    }
}

pub struct Menu {
    pub key: String,
    pub anchor: Pos2,
    pub align_right: bool,
    pub width: f32,
    pub entries: Vec<Entry>,
}

const MENU_PAD: f32 = 6.0;
const MENU_ROW: f32 = 28.0;
const MENU_SEP: f32 = 11.0;

impl Menu {
    pub fn new(
        key: impl Into<String>,
        anchor: Pos2,
        align_right: bool,
        entries: Vec<Entry>,
    ) -> Self {
        Self {
            key: key.into(),
            anchor,
            align_right,
            width: 252.0,
            entries,
        }
    }

    fn height(&self) -> f32 {
        MENU_PAD * 2.0
            + self
                .entries
                .iter()
                .map(|e| match e {
                    Entry::Item { .. } => MENU_ROW,
                    Entry::Separator => MENU_SEP,
                })
                .sum::<f32>()
    }

    pub fn show(&mut self, ctx: &Context, env: &Env) -> Outcome {
        let t = env.theme;
        let size = vec2(self.width, self.height());
        let gutter = if self.entries.iter().any(|e| {
            matches!(
                e,
                Entry::Item {
                    checked: Some(_),
                    ..
                }
            )
        }) {
            20.0
        } else {
            0.0
        };
        let mut chosen: Option<Action> = None;
        let id = format!("menu-{}", self.key);
        let (_, outside) = widgets::popover(
            ctx,
            env,
            &id,
            self.anchor,
            self.align_right,
            size,
            |ui, rect| {
                let mut y = rect.top() + MENU_PAD;
                for (i, e) in self.entries.iter().enumerate() {
                    match e {
                        Entry::Separator => {
                            widgets::separator(
                                ui.painter(),
                                env,
                                pos2(rect.left() + MENU_PAD + 8.0, y + MENU_SEP * 0.5),
                                rect.width() - (MENU_PAD + 8.0) * 2.0,
                            );
                            y += MENU_SEP;
                        }
                        Entry::Item {
                            label,
                            shortcut,
                            action,
                            checked,
                            destructive,
                        } => {
                            let r = Rect::from_min_size(
                                pos2(rect.left() + MENU_PAD, y),
                                vec2(rect.width() - MENU_PAD * 2.0, MENU_ROW),
                            );
                            // Row radius is concentric with the popover's 14 pt corner.
                            let resp = widgets::row(
                                ui,
                                env,
                                r,
                                ("mi", i),
                                14.0 - MENU_PAD,
                                false,
                                Sense::click(),
                            );
                            let p = ui.painter();
                            let cy = r.center().y;
                            if *checked == Some(true) {
                                icon::check(p, pos2(r.left() + 13.0, cy), t.label);
                            }
                            let sw = if shortcut.is_empty() {
                                0.0
                            } else {
                                let w = widgets::text_width(p, shortcut, fonts::ui(12.0));
                                widgets::text(
                                    p,
                                    pos2(r.right() - 10.0, cy),
                                    Align2::RIGHT_CENTER,
                                    shortcut,
                                    fonts::ui(12.0),
                                    t.label3,
                                );
                                w + 14.0
                            };
                            widgets::label(
                                p,
                                pos2(r.left() + 10.0 + gutter, cy),
                                label,
                                fonts::ui(13.0),
                                if *destructive { t.red } else { t.label },
                                r.width() - 20.0 - gutter - sw,
                            );
                            if resp.clicked() {
                                chosen = Some(action.clone());
                            }
                            y += MENU_ROW;
                        }
                    }
                }
            },
        );
        if let Some(a) = chosen {
            return Outcome::Do(vec![a]);
        }
        if outside || pressed(ctx, Key::Escape) {
            return Outcome::Close;
        }
        Outcome::Stay
    }
}

// --------------------------------------------------------------- palette ----

/// Subsequence match with bonuses for runs and word starts.
pub fn fuzzy(hay: &str, needle: &str) -> Option<i32> {
    let n: Vec<char> = needle
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    if n.is_empty() {
        return Some(0);
    }
    let h: Vec<char> = hay.chars().collect();
    let hl: Vec<char> = h
        .iter()
        .map(|c| c.to_lowercase().next().unwrap_or(*c))
        .collect();
    let mut score = 0i32;
    let mut hi = 0usize;
    let mut last: Option<usize> = None;
    let mut first: Option<usize> = None;
    for &c in &n {
        let mut found = None;
        while hi < hl.len() {
            if hl[hi] == c {
                found = Some(hi);
                break;
            }
            hi += 1;
        }
        let i = found?;
        score += 1;
        if last.is_some_and(|l| i == l + 1) {
            score += 6;
        }
        if i == 0 || !h[i - 1].is_alphanumeric() {
            score += 5;
        }
        first.get_or_insert(i);
        last = Some(i);
        hi = i + 1;
    }
    // Prefer matches that start the name, then earlier ones, then shorter names.
    let start = first.unwrap_or(0) as i32;
    Some(score + if start == 0 { 12 } else { -start.min(12) } - (hl.len() as i32) / 10)
}

pub struct PaletteItem {
    pub title: String,
    pub detail: String,
    pub action: Action,
}

pub struct Palette {
    pub hint: String,
    pub query: String,
    pub items: Vec<PaletteItem>,
    pub selected: usize,
    focus: bool,
    serial: u64,
}

const PAL_ROW: f32 = 34.0;
const PAL_HEAD: f32 = 52.0;

impl Palette {
    pub fn new(hint: &str, items: Vec<PaletteItem>, serial: u64) -> Self {
        Self {
            hint: hint.into(),
            query: String::new(),
            items,
            selected: 0,
            focus: true,
            serial,
        }
    }

    fn matches(&self) -> Vec<usize> {
        let mut v: Vec<(i32, usize)> = self
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, it)| fuzzy(&it.title, &self.query).map(|s| (s, i)))
            .collect();
        if !self.query.trim().is_empty() {
            v.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        }
        v.into_iter().map(|(_, i)| i).take(200).collect()
    }

    pub fn show(&mut self, ctx: &Context, env: &Env) -> Outcome {
        let t = env.theme;
        let matches = self.matches();
        if self.selected >= matches.len() {
            self.selected = matches.len().saturating_sub(1);
        }
        // Navigation keys are taken before the text field can see them.
        let mut moved = false;
        if pressed(ctx, Key::ArrowDown) && !matches.is_empty() {
            self.selected = (self.selected + 1) % matches.len();
            moved = true;
        }
        if pressed(ctx, Key::ArrowUp) && !matches.is_empty() {
            self.selected = (self.selected + matches.len() - 1) % matches.len();
            moved = true;
        }
        let enter = pressed(ctx, Key::Enter);
        let escape = pressed(ctx, Key::Escape);

        let visible = matches.len().min(9);
        let list_h = if visible == 0 {
            44.0
        } else {
            visible as f32 * PAL_ROW + 12.0
        };
        let size = vec2(580.0, PAL_HEAD + list_h);
        let sid = format!("palette-{}", self.serial);
        let field_id = Id::unique((&sid, "field"));
        let mut chosen: Option<usize> = None;

        let (_, dismissed) = widgets::sheet(ctx, env, &sid, size, 84.0, |ui, rect, _| {
            let p = ui.painter().clone();
            icon::search(
                &p,
                pos2(rect.left() + 26.0, rect.top() + PAL_HEAD * 0.5),
                t.label2,
            );
            let field = Rect::from_min_max(
                pos2(rect.left() + 46.0, rect.top() + 8.0),
                pos2(rect.right() - 16.0, rect.top() + PAL_HEAD - 8.0),
            );
            let mut child = widgets::child(ui, field, Layout::left_to_right(Align::Center), "q");
            let before = self.query.clone();
            child.add(
                egui::TextEdit::singleline(&mut self.query)
                    .id(field_id)
                    .frame(egui::Frame::NONE)
                    .font(fonts::ui(17.0))
                    .margin(egui::Margin::ZERO)
                    .align(egui::Align2::LEFT_CENTER)
                    .hint_text(egui::RichText::new(&self.hint).color(t.label3))
                    .desired_width(field.width()),
            );
            if self.query != before {
                self.selected = 0;
            }
            if self.focus {
                ui.memory_mut(|m| m.request_focus(field_id));
                self.focus = false;
            }
            widgets::separator(
                &p,
                env,
                pos2(rect.left(), rect.top() + PAL_HEAD),
                rect.width(),
            );

            let list = Rect::from_min_max(pos2(rect.left(), rect.top() + PAL_HEAD + 1.0), rect.max);
            if matches.is_empty() {
                widgets::text(
                    &p,
                    list.center(),
                    Align2::CENTER_CENTER,
                    "No Results",
                    fonts::ui(13.0),
                    t.label3,
                );
                return;
            }
            let mut lui = widgets::child(
                ui,
                list.shrink2(vec2(6.0, 6.0)),
                Layout::top_down(Align::Min),
                "list",
            );
            lui.set_clip_rect(list);
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(&mut lui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    for (row, &idx) in matches.iter().enumerate() {
                        let it = &self.items[idx];
                        let (r, _) = ui.allocate_exact_size(
                            vec2(ui.available_width(), PAL_ROW),
                            Sense::hover(),
                        );
                        let sel = row == self.selected;
                        // 20 pt sheet corner minus the 6 pt inset.
                        let resp = widgets::row(ui, env, r, ("pi", idx), 14.0, sel, Sense::click());
                        if sel && moved {
                            ui.scroll_to_rect(r, None);
                        }
                        if ui.is_rect_visible(r) {
                            let p = ui.painter();
                            let cy = r.center().y;
                            let dw = if it.detail.is_empty() {
                                0.0
                            } else {
                                let g = widgets::elided(
                                    p,
                                    &it.detail,
                                    fonts::ui(12.0),
                                    t.label3,
                                    r.width() * 0.45,
                                );
                                let w = g.size().x;
                                p.galley(
                                    pos2(r.right() - 12.0 - w, cy - g.size().y * 0.5),
                                    g,
                                    t.label3,
                                );
                                w + 20.0
                            };
                            widgets::label(
                                p,
                                pos2(r.left() + 12.0, cy),
                                &it.title,
                                fonts::ui(14.0),
                                t.label,
                                r.width() - 24.0 - dw,
                            );
                        }
                        if resp.clicked() {
                            chosen = Some(idx);
                        }
                    }
                });
        });

        if enter && let Some(&idx) = matches.get(self.selected) {
            chosen = Some(idx);
        }
        if let Some(idx) = chosen {
            return Outcome::Do(vec![self.items[idx].action.clone()]);
        }
        if dismissed || escape {
            return Outcome::Close;
        }
        Outcome::Stay
    }
}

// ---------------------------------------------------------------- prompt ----

#[derive(Clone)]
pub enum Purpose {
    NewFile(PathBuf),
    NewFolder(PathBuf),
    Rename(PathBuf),
    GotoLine,
    RunArgs,
}

pub struct Prompt {
    pub title: String,
    pub message: String,
    pub value: String,
    pub confirm: String,
    pub purpose: Purpose,
    focus: bool,
    serial: u64,
}

impl Prompt {
    pub fn new(
        title: &str,
        message: &str,
        value: &str,
        confirm: &str,
        purpose: Purpose,
        serial: u64,
    ) -> Self {
        Self {
            title: title.into(),
            message: message.into(),
            value: value.into(),
            confirm: confirm.into(),
            purpose,
            focus: true,
            serial,
        }
    }

    fn action(&self) -> Option<Action> {
        let v = self.value.trim();
        match &self.purpose {
            Purpose::GotoLine => v.parse::<usize>().ok().map(Action::GotoLine),
            Purpose::RunArgs => Some(Action::SetRunArgs(v.to_string())),
            _ if v.is_empty() || v.contains(['/', '\\']) => None,
            Purpose::NewFile(dir) => Some(Action::CreateFile(dir.join(v))),
            Purpose::NewFolder(dir) => Some(Action::CreateFolder(dir.join(v))),
            Purpose::Rename(path) => Some(Action::Rename(path.clone(), v.to_string())),
        }
    }

    pub fn show(&mut self, ctx: &Context, env: &Env) -> Outcome {
        let t = env.theme;
        let enter = pressed(ctx, Key::Enter);
        let escape = pressed(ctx, Key::Escape);
        let sid = format!("prompt-{}", self.serial);
        let fid = Id::unique((&sid, "field"));
        let has_msg = !self.message.is_empty();
        let size = vec2(400.0, if has_msg { 176.0 } else { 152.0 });
        let mut go = false;
        let mut cancel = false;
        let valid = self.action().is_some();

        let (_, dismissed) = widgets::sheet(ctx, env, &sid, size, 150.0, |ui, rect, fade| {
            let p = ui.painter().clone();
            let pad = 20.0;
            let mut y = rect.top() + pad;
            widgets::text(
                &p,
                pos2(rect.left() + pad, y),
                Align2::LEFT_TOP,
                &self.title,
                fonts::strong(15.0),
                t.label,
            );
            y += 26.0;
            if has_msg {
                widgets::text(
                    &p,
                    pos2(rect.left() + pad, y),
                    Align2::LEFT_TOP,
                    &self.message,
                    fonts::ui(12.5),
                    t.label2,
                );
                y += 24.0;
            }
            let field = Rect::from_min_size(
                pos2(rect.left() + pad, y + 2.0),
                vec2(rect.width() - pad * 2.0, 30.0),
            );
            widgets::field(ui, env, field, fid, &mut self.value, "", fonts::ui(13.5));
            if self.focus {
                ui.memory_mut(|m| m.request_focus(fid));
                // Select everything so typing replaces the suggestion.
                let mut st = egui::text_edit::TextEditState::load(ctx, fid).unwrap_or_default();
                let end = self.value.chars().count();
                let stem = match &self.purpose {
                    Purpose::Rename(_) => self
                        .value
                        .rfind('.')
                        .map(|b| self.value[..b].chars().count())
                        .filter(|n| *n > 0)
                        .unwrap_or(end),
                    _ => end,
                };
                st.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                    egui::text::CCursor::new(0),
                    egui::text::CCursor::new(stem),
                )));
                st.store(ctx, fid);
                self.focus = false;
            }
            let by = rect.bottom() - pad - 30.0;
            let ok_w =
                (widgets::text_width(&p, &self.confirm, fonts::strong(13.0)) + 36.0).max(84.0);
            let ok = Rect::from_min_size(pos2(rect.right() - pad - ok_w, by), vec2(ok_w, 30.0));
            let no = Rect::from_min_size(pos2(ok.left() - 8.0 - 84.0, by), vec2(84.0, 30.0));
            if widgets::push_button(ui, env, no, "cancel", "Cancel", Btn::Glass, fade).clicked() {
                cancel = true;
            }
            let op = if valid { fade } else { fade * 0.45 };
            if widgets::push_button(ui, env, ok, "ok", &self.confirm, Btn::Prominent, op).clicked()
                && valid
            {
                go = true;
            }
        });

        if (go || enter)
            && valid
            && let Some(a) = self.action()
        {
            return Outcome::Do(vec![a]);
        }
        if cancel || dismissed || escape {
            return Outcome::Close;
        }
        Outcome::Stay
    }
}

// --------------------------------------------------------------- confirm ----

pub struct Confirm {
    pub title: String,
    pub message: String,
    /// Left to right. Return activates the prominent one, if any.
    pub buttons: Vec<(String, Btn, Vec<Action>)>,
    serial: u64,
}

impl Confirm {
    pub fn new(
        title: &str,
        message: &str,
        buttons: Vec<(String, Btn, Vec<Action>)>,
        serial: u64,
    ) -> Self {
        Self {
            title: title.into(),
            message: message.into(),
            buttons,
            serial,
        }
    }

    pub fn show(&mut self, ctx: &Context, env: &Env) -> Outcome {
        let t = env.theme;
        let enter = pressed(ctx, Key::Enter);
        let escape = pressed(ctx, Key::Escape);
        let sid = format!("confirm-{}", self.serial);
        let pad = 22.0;
        let width = 420.0;
        let msg = ctx.fonts_mut(|f| {
            f.layout(
                self.message.clone(),
                fonts::ui(13.0),
                t.label2,
                width - pad * 2.0,
            )
        });
        let size = vec2(width, pad + 24.0 + msg.size().y + 22.0 + 30.0 + pad);
        let mut picked: Option<usize> = None;

        let (_, _dismissed) = widgets::sheet(ctx, env, &sid, size, 150.0, |ui, rect, fade| {
            let p = ui.painter().clone();
            widgets::text(
                &p,
                pos2(rect.left() + pad, rect.top() + pad),
                Align2::LEFT_TOP,
                &self.title,
                fonts::strong(15.0),
                t.label,
            );
            p.galley(
                pos2(rect.left() + pad, rect.top() + pad + 26.0),
                msg.clone(),
                t.label2,
            );
            let by = rect.bottom() - pad - 30.0;
            let mut x = rect.right() - pad;
            for (i, (label, kind, _)) in self.buttons.iter().enumerate().rev() {
                let w = (widgets::text_width(&p, label, fonts::strong(13.0)) + 34.0).max(84.0);
                let r = Rect::from_min_size(pos2(x - w, by), vec2(w, 30.0));
                if widgets::push_button(ui, env, r, ("cb", i), label, *kind, fade).clicked() {
                    picked = Some(i);
                }
                x -= w + 8.0;
            }
        });

        if enter {
            // Return never triggers a destructive action: it takes the
            // prominent button if there is one, otherwise it cancels.
            picked = self
                .buttons
                .iter()
                .position(|(_, kind, _)| *kind == Btn::Prominent)
                .or_else(|| {
                    self.buttons
                        .iter()
                        .position(|(_, kind, _)| *kind == Btn::Glass)
                });
        }
        if let Some(i) = picked {
            return Outcome::Do(self.buttons[i].2.clone());
        }
        if escape {
            return Outcome::Close;
        }
        Outcome::Stay
    }
}

// ----------------------------------------------------------- file dialog ----

#[derive(Clone, Copy, PartialEq)]
pub enum FileMode {
    OpenFile,
    OpenFolder,
    SaveAs,
    Interpreter,
}

struct Item {
    name: String,
    path: PathBuf,
    is_dir: bool,
}

pub struct FileDialog {
    pub mode: FileMode,
    dir: PathBuf,
    items: Vec<Item>,
    selected: Option<usize>,
    pub name: String,
    path_text: String,
    focus_name: bool,
    serial: u64,
}

fn list_dir(dir: &Path) -> Vec<Item> {
    let mut v = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten().take(5000) {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let path = e.path();
            let is_dir = path.is_dir();
            v.push(Item { name, path, is_dir });
        }
    }
    v.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    v
}

fn places(project: Option<&Path>) -> Vec<(String, PathBuf)> {
    let home = crate::settings::home_dir();
    let mut v = Vec::new();
    if let Some(p) = project {
        v.push(("Project".to_string(), p.to_path_buf()));
    }
    v.push(("Home".to_string(), home.clone()));
    for name in ["Desktop", "Documents", "Downloads"] {
        let p = home.join(name);
        if p.is_dir() {
            v.push((name.to_string(), p));
        }
    }
    if cfg!(windows) {
        for letter in b'C'..=b'Z' {
            let p = PathBuf::from(format!("{}:\\", letter as char));
            if p.is_dir() {
                v.push((format!("{}:", letter as char), p));
            }
        }
    } else {
        v.push(("Computer".to_string(), PathBuf::from("/")));
    }
    v
}

impl FileDialog {
    pub fn new(mode: FileMode, start: &Path, name: &str, serial: u64) -> Self {
        let dir = if start.is_dir() {
            start.to_path_buf()
        } else {
            crate::settings::home_dir()
        };
        let mut d = Self {
            mode,
            dir: dir.clone(),
            items: Vec::new(),
            selected: None,
            name: name.to_string(),
            path_text: String::new(),
            focus_name: mode == FileMode::SaveAs,
            serial,
        };
        d.go(dir);
        d
    }

    fn go(&mut self, dir: PathBuf) {
        self.items = list_dir(&dir);
        self.path_text = dir.display().to_string();
        self.dir = dir;
        self.selected = None;
    }

    fn title(&self) -> &'static str {
        match self.mode {
            FileMode::OpenFile => "Open File",
            FileMode::OpenFolder => "Open Folder",
            FileMode::SaveAs => "Save As",
            FileMode::Interpreter => "Choose Python Interpreter",
        }
    }

    fn confirm_label(&self) -> &'static str {
        match self.mode {
            FileMode::SaveAs => "Save",
            FileMode::Interpreter => "Choose",
            _ => "Open",
        }
    }

    /// What pressing the default button would do right now.
    fn result(&self) -> Option<Action> {
        let sel = self.selected.and_then(|i| self.items.get(i));
        match self.mode {
            FileMode::OpenFolder => {
                let dir = sel
                    .filter(|s| s.is_dir)
                    .map(|s| s.path.clone())
                    .unwrap_or_else(|| self.dir.clone());
                Some(Action::OpenFolder(dir))
            }
            FileMode::OpenFile => sel
                .filter(|s| !s.is_dir)
                .map(|s| Action::OpenPath(s.path.clone())),
            FileMode::Interpreter => sel
                .filter(|s| !s.is_dir)
                .map(|s| Action::SetInterpreter(s.path.clone())),
            FileMode::SaveAs => {
                let n = self.name.trim();
                if n.is_empty() || n.contains(['/', '\\']) {
                    None
                } else {
                    let n = if Path::new(n).extension().is_none() {
                        format!("{n}.py")
                    } else {
                        n.to_string()
                    };
                    Some(Action::SaveAsPath(self.dir.join(n)))
                }
            }
        }
    }

    pub fn show(&mut self, ctx: &Context, env: &Env, project: Option<&Path>) -> Outcome {
        let t = env.theme;
        let sid = format!("files-{}", self.serial);
        let path_id = Id::unique((&sid, "path"));
        let name_id = Id::unique((&sid, "name"));
        let path_focused = ctx.memory(|m| m.has_focus(path_id));
        let enter = pressed(ctx, Key::Enter);
        let escape = pressed(ctx, Key::Escape);

        let size = vec2(640.0, 500.0);
        let pad = 18.0;
        let mut nav: Option<PathBuf> = None;
        let mut confirm = false;
        let mut cancel = false;

        let (_, dismissed) = widgets::sheet(ctx, env, &sid, size, 70.0, |ui, rect, fade| {
            let p = ui.painter().clone();
            let mut y = rect.top() + pad;
            widgets::text(
                &p,
                pos2(rect.left() + pad, y),
                Align2::LEFT_TOP,
                self.title(),
                fonts::strong(15.0),
                t.label,
            );
            y += 30.0;

            // Up + path field
            let up = Rect::from_min_size(pos2(rect.left() + pad, y), vec2(30.0, 30.0));
            if widgets::icon_btn(ui, env, up, "up", "Enclosing Folder", false, |p, c, col| {
                icon::arrow(p, c, true, col)
            })
            .clicked()
                && let Some(parent) = self.dir.parent()
            {
                nav = Some(parent.to_path_buf());
            }
            let field = Rect::from_min_max(
                pos2(up.right() + 6.0, y),
                pos2(rect.right() - pad, y + 30.0),
            );
            widgets::field(
                ui,
                env,
                field,
                path_id,
                &mut self.path_text,
                "Path",
                fonts::ui(12.5),
            );
            y += 38.0;

            // Places
            let mut x = rect.left() + pad;
            for (i, (label, path)) in places(project).into_iter().enumerate() {
                let w = widgets::text_width(&p, &label, fonts::ui(12.0)) + 22.0;
                if x + w > rect.right() - pad {
                    break;
                }
                let r = Rect::from_min_size(pos2(x, y), vec2(w, 24.0));
                let resp = widgets::row(
                    ui,
                    env,
                    r,
                    ("place", i),
                    12.0,
                    path == self.dir,
                    Sense::click(),
                );
                widgets::text(
                    &p,
                    r.center(),
                    Align2::CENTER_CENTER,
                    &label,
                    fonts::ui(12.0),
                    t.label2,
                );
                if resp.clicked() {
                    nav = Some(path);
                }
                x += w + 4.0;
            }
            y += 32.0;

            // Listing
            let bottom_h = 30.0 + pad;
            let list = Rect::from_min_max(
                pos2(rect.left() + pad - 6.0, y),
                pos2(rect.right() - pad + 6.0, rect.bottom() - bottom_h - 12.0),
            );
            widgets::separator(&p, env, pos2(rect.left(), list.top() - 4.0), rect.width());
            widgets::separator(
                &p,
                env,
                pos2(rect.left(), list.bottom() + 4.0),
                rect.width(),
            );
            let mut lui = widgets::child(ui, list, Layout::top_down(Align::Min), "list");
            lui.set_clip_rect(list);
            egui::ScrollArea::vertical()
                .id_salt((&sid, &self.dir))
                .auto_shrink([false, false])
                .show(&mut lui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    if self.items.is_empty() {
                        ui.add_space(40.0);
                        let (r, _) = ui
                            .allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
                        widgets::text(
                            ui.painter(),
                            r.center(),
                            Align2::CENTER_CENTER,
                            "Empty Folder",
                            fonts::ui(13.0),
                            t.label3,
                        );
                    }
                    for i in 0..self.items.len() {
                        let it = &self.items[i];
                        let (r, _) = ui
                            .allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
                        let dim = self.mode == FileMode::OpenFolder && !it.is_dir;
                        let resp = widgets::row(
                            ui,
                            env,
                            r,
                            ("fi", i),
                            8.0,
                            self.selected == Some(i),
                            Sense::click(),
                        );
                        if ui.is_rect_visible(r) {
                            let p = ui.painter();
                            let cy = r.center().y;
                            // The same icons and colours as the sidebar.
                            let kind = Kind::of(&it.name, it.is_dir);
                            let ic = t.kind(kind).gamma_multiply(if dim { 0.45 } else { 1.0 });
                            if it.is_dir {
                                icon::folder(p, pos2(r.left() + 16.0, cy), false, ic);
                            } else {
                                icon::file(p, pos2(r.left() + 16.0, cy), kind, ic);
                            }
                            widgets::label(
                                p,
                                pos2(r.left() + 32.0, cy),
                                &it.name,
                                fonts::ui(13.0),
                                if dim { t.label3 } else { t.label },
                                r.width() - 44.0,
                            );
                        }
                        if resp.double_clicked() {
                            if it.is_dir {
                                nav = Some(it.path.clone());
                            } else if !dim {
                                self.selected = Some(i);
                                if self.mode == FileMode::SaveAs {
                                    self.name = it.name.clone();
                                }
                                confirm = true;
                            }
                        } else if resp.clicked() && !dim {
                            self.selected = Some(i);
                            if self.mode == FileMode::SaveAs && !it.is_dir {
                                self.name = it.name.clone();
                            }
                        }
                    }
                });

            // Footer
            let by = rect.bottom() - pad - 30.0;
            let ok_w = 84.0;
            let ok = Rect::from_min_size(pos2(rect.right() - pad - ok_w, by), vec2(ok_w, 30.0));
            let no = Rect::from_min_size(pos2(ok.left() - 8.0 - 84.0, by), vec2(84.0, 30.0));
            if self.mode == FileMode::SaveAs {
                let nf = Rect::from_min_max(
                    pos2(rect.left() + pad, by),
                    pos2(no.left() - 12.0, by + 30.0),
                );
                widgets::field(
                    ui,
                    env,
                    nf,
                    name_id,
                    &mut self.name,
                    "File name",
                    fonts::ui(13.0),
                );
                if self.focus_name {
                    ui.memory_mut(|m| m.request_focus(name_id));
                    // Select the name but not the extension, so typing
                    // replaces "untitled" and keeps ".py".
                    let stem = self
                        .name
                        .rfind('.')
                        .filter(|b| *b > 0)
                        .unwrap_or(self.name.len());
                    let stem = self.name[..stem].chars().count();
                    let mut st =
                        egui::text_edit::TextEditState::load(ctx, name_id).unwrap_or_default();
                    st.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                        egui::text::CCursor::new(0),
                        egui::text::CCursor::new(stem),
                    )));
                    st.store(ctx, name_id);
                    self.focus_name = false;
                }
            } else {
                let hint = match self.mode {
                    FileMode::OpenFolder => {
                        "Opens the selected folder, or this one if nothing is selected."
                    }
                    FileMode::Interpreter => "Pick the python executable to run your code with.",
                    _ => "",
                };
                widgets::label(
                    &p,
                    pos2(rect.left() + pad, by + 15.0),
                    hint,
                    fonts::ui(11.5),
                    t.label3,
                    no.left() - rect.left() - pad * 2.0,
                );
            }
            if widgets::push_button(ui, env, no, "cancel", "Cancel", Btn::Glass, fade).clicked() {
                cancel = true;
            }
            let ready = self.result().is_some();
            let op = if ready { fade } else { fade * 0.45 };
            if widgets::push_button(ui, env, ok, "ok", self.confirm_label(), Btn::Prominent, op)
                .clicked()
            {
                confirm = true;
            }
        });

        if enter {
            if path_focused {
                let typed = PathBuf::from(self.path_text.trim());
                if typed.is_dir() {
                    nav = Some(typed);
                } else if typed.is_file()
                    && self.mode != FileMode::OpenFolder
                    && self.mode != FileMode::SaveAs
                {
                    return Outcome::Do(vec![match self.mode {
                        FileMode::Interpreter => Action::SetInterpreter(typed),
                        _ => Action::OpenPath(typed),
                    }]);
                }
            } else if let Some(i) = self
                .selected
                .filter(|i| self.items[*i].is_dir && self.mode != FileMode::OpenFolder)
            {
                nav = Some(self.items[i].path.clone());
            } else {
                confirm = true;
            }
        }
        if let Some(dir) = nav {
            self.go(dir);
            return Outcome::Stay;
        }
        if confirm && let Some(a) = self.result() {
            return Outcome::Do(vec![a]);
        }
        if cancel || dismissed || escape {
            return Outcome::Close;
        }
        Outcome::Stay
    }
}

#[cfg(test)]
mod tests {
    use super::fuzzy;

    #[test]
    fn fuzzy_ranks_prefixes_first_and_rejects_non_matches() {
        assert!(fuzzy("convert.py", "conv") > fuzzy("test_convert.py", "conv"));
        assert!(fuzzy("main.py", "mp") > fuzzy("temp.py", "mp"));
        assert!(fuzzy("Open Folder…", "opfo").is_some());
        assert!(fuzzy("main.py", "xyz").is_none());
        assert_eq!(fuzzy("anything", ""), Some(0));
    }
}
