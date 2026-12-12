//! Per-frame composition.
//!
//! Paint order is the layering: content first (editor, output), then the
//! scroll edge effect, then the glass controls that float above. Each glass
//! shape samples whatever was painted before it, so the order below is also
//! what makes the material see through to the code.

use super::*;

const TOP_INSET: f32 = EDGE + BAR_H + 10.0;
/// The room the window buttons take at the left of the title bar on macOS.
/// The icon and the title keep clear of it, and of as much on the right, so
/// that they can sit in the middle.
const TITLE_LEFT: f32 = 82.0;
/// Side of the icon's tile in the title bar.
const TITLE_ICON: f32 = 16.0;
/// Space between the icon and the title beside it.
const TITLE_GAP: f32 = 7.0;

/// How wide the icon and title together may be in a title bar.
fn title_room(bar: Rect) -> f32 {
    (bar.width() - 2.0 * TITLE_LEFT).max(0.0)
}

/// Where the icon starts, for an icon and title `width` wide together: in
/// the middle of the bar, as the system places a window's title. That reads
/// right with the window buttons showing and with them hidden, in full
/// screen, where a title parked beside the buttons is left beside nothing.
fn title_left(bar: Rect, width: f32) -> f32 {
    (bar.center().x - width * 0.5).max(bar.left() + TITLE_LEFT)
}
/// How many open files from outside the folder the sidebar lists before
/// that list scrolls.
const ELSEWHERE_ROWS: usize = 5;
/// Side of the icon's tile on the start screen.
const WELCOME_ICON: f32 = 40.0;
const FIND_QUERY: &str = "find.query";
const FIND_REPLACE: &str = "find.replace";
const STDIN: &str = "out.stdin";

/// How excited a glass surface is by the pointer: 0 at rest, 1 under it.
fn energy(ui: &Ui, id: &str, r: Rect) -> f32 {
    motion::presence(
        ui.ctx(),
        Id::unique(("energy", id)),
        ui.rect_contains_pointer(r),
    )
}

impl eframe::App for App {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        let c = self.env.theme.bg;
        [
            c.r() as f32 / 255.0,
            c.g() as f32 / 255.0,
            c.b() as f32 / 255.0,
            1.0,
        ]
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.runner.stop_quiet();
        self.persist();
    }

    /// Runs even while the window is hidden, so a long script keeps draining
    /// its output instead of blocking on a full pipe.
    fn logic(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.runner.poll();
        if self.runner.running {
            ctx.request_repaint_after(Duration::from_millis(33));
        }
        let search = self.python_rx.as_ref().and_then(|rx| rx.try_recv().ok());
        if let Some(search) = search {
            self.python_rx = None;
            self.apply_found(search);
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = &ui.ctx().clone();
        let focused = ctx.input(|i| i.focused);
        if focused && !self.was_focused {
            self.explorer.refresh();
        }
        self.was_focused = focused;

        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting {
            if self.tabs.iter().any(|b| b.dirty) {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.queue.push(Action::Quit);
            } else {
                self.runner.stop_quiet();
                self.persist();
            }
        }

        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        // Files the system asked to open (the Finder, the Dock icon) are
        // handled exactly like files dropped on the window.
        let opened = crate::open_files::take();
        for p in dropped.into_iter().chain(opened) {
            self.queue.push(if p.is_dir() {
                Action::OpenFolder(p)
            } else {
                Action::OpenPath(p)
            });
        }

        // ---- keyboard --------------------------------------------------
        if !self.overlay.is_modal() {
            for (s, a) in shortcuts() {
                if ctx.input_mut(|i| i.consume_shortcut(&s)) {
                    self.queue.push(a);
                }
            }
            let digits = [
                Key::Num1,
                Key::Num2,
                Key::Num3,
                Key::Num4,
                Key::Num5,
                Key::Num6,
                Key::Num7,
                Key::Num8,
                Key::Num9,
            ];
            for (i, k) in digits.iter().enumerate() {
                if ctx.input_mut(|inp| inp.consume_shortcut(&sc(cmd(), *k))) {
                    self.queue.push(Action::SelectTab(i));
                }
            }
        }
        if !self.overlay.is_open()
            && self.find.open
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.find.open = false;
            if let Some(b) = self.active_buf() {
                b.want_focus = true;
            }
        }

        let queued = std::mem::take(&mut self.queue);
        for a in queued {
            self.perform(ctx, a);
        }
        self.offer_venv();

        // The keyboard belongs to whatever is on top. While a sheet or menu
        // is open nothing beneath it may keep focus, or Return on an alert
        // would type a newline into the file behind it.
        if self.overlay.is_open()
            && let Some(id) = ctx.memory(|m| m.focused())
        {
            let beneath = self.tabs.iter().any(|b| b.id == id)
                || [FIND_QUERY, FIND_REPLACE, STDIN]
                    .iter()
                    .any(|n| Id::unique(*n) == id);
            if beneath {
                ctx.memory_mut(|m| m.surrender_focus(id));
            }
        }

        let title = match self.tabs.get(self.active) {
            Some(b) => format!(
                "{}{} — {APP_NAME}",
                b.title,
                if b.dirty { " •" } else { "" }
            ),
            None => APP_NAME.to_string(),
        };
        if title != self.title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.title = title;
        }

        // ---- frame -----------------------------------------------------
        let t = self.env.theme;
        ui.painter().rect_filled(ui.max_rect(), 0.0, t.bg);
        self.compose(ui);

        // ---- overlays --------------------------------------------------
        let outcome = match &mut self.overlay {
            Overlay::None => Outcome::Stay,
            Overlay::Menu(m) => m.show(ctx, &self.env),
            Overlay::Palette(p) => p.show(ctx, &self.env),
            Overlay::Prompt(p) => p.show(ctx, &self.env),
            Overlay::Confirm(c) => c.show(ctx, &self.env),
            Overlay::Files(f) => f.show(ctx, &self.env, self.explorer.root.as_deref()),
        };
        match outcome {
            Outcome::Stay => {}
            Outcome::Close => {
                self.overlay = Overlay::None;
                self.after_save.clear();
                if let Some(b) = self.active_buf() {
                    b.want_focus = true;
                }
            }
            Outcome::Do(actions) => {
                self.overlay = Overlay::None;
                if actions.is_empty() {
                    self.after_save.clear();
                }
                if let Some(b) = self.active_buf() {
                    b.want_focus = true;
                }
                self.queue.extend(actions);
                ctx.request_repaint();
            }
        }

        self.paint_toast(ctx);
    }
}

impl App {
    fn compose(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let window = ui.max_rect();
        // Everything is laid out below the title strip, which is empty
        // (zero height) on systems that draw their own title bar.
        let full = Rect::from_min_max(pos2(window.left(), window.top() + TITLE_H), window.max);
        if TITLE_H > 0.0 {
            let strip = Rect::from_min_max(window.min, pos2(window.right(), full.top()));
            self.title_bar(ui, strip);
        }
        let sw = self.settings.sidebar_w;

        let side = motion::spring(
            &ctx,
            Id::unique("layout.side"),
            if self.sidebar_shown() { 1.0 } else { 0.0 },
            motion::FLUID,
        );
        let outp = motion::spring(
            &ctx,
            Id::unique("layout.out"),
            if self.output_open { 1.0 } else { 0.0 },
            motion::FLUID,
        )
        .max(0.0);

        let side_rect = Rect::from_min_size(
            pos2(
                full.left() + EDGE - (1.0 - side) * (sw + EDGE + 44.0),
                full.top() + EDGE,
            ),
            vec2(sw, full.height() - EDGE * 2.0),
        );
        let content_left = full.left() + side.max(0.0) * (sw + EDGE);
        let out_h = (self.output_h.min(full.height() - 160.0).max(100.0) + EDGE) * outp;
        let editor_rect = Rect::from_min_max(
            pos2(content_left, full.top()),
            pos2(full.right(), full.bottom() - out_h),
        );
        let bar = Rect::from_min_max(
            pos2(content_left + EDGE, full.top() + EDGE),
            pos2(full.right() - EDGE, full.top() + EDGE + BAR_H),
        );

        // 1. content layer
        if let Some(b) = self.tabs.get(self.active) {
            self.find.sync(b);
        }
        if self.tabs.is_empty() {
            self.welcome(ui, editor_rect);
        } else {
            let i = self.active.min(self.tabs.len() - 1);
            self.active = i;
            // A pending focus request waits until nothing is covering the editor.
            let covered = self.overlay.is_open();
            let wanted = self.tabs[i].want_focus;
            if covered {
                self.tabs[i].want_focus = false;
            }
            if self.tabs[i].doc.is_some() {
                let b = &mut self.tabs[i];
                if let Some(markdown) = b.doc.as_mut().and_then(|doc| doc.arrived()) {
                    b.show_document(markdown);
                }
                let reading = b.doc.as_ref().is_some_and(|doc| doc.reading());
                let failure = b
                    .doc
                    .as_ref()
                    .and_then(|doc| doc.failure())
                    .map(str::to_string);
                if reading || failure.is_some() {
                    // The text comes from a helper process. Until it does,
                    // look again shortly: nothing else would wake the window.
                    if reading {
                        ui.ctx()
                            .request_repaint_after(std::time::Duration::from_millis(60));
                    }
                    let words = failure.unwrap_or_else(|| "Reading the document…".to_string());
                    let title = self.tabs[i].title.clone();
                    crate::grid::show_notice(
                        ui,
                        &self.env,
                        (&title, "Word document", &words),
                        editor_rect,
                        TOP_INSET,
                    );
                } else {
                    let opened = crate::reader::show(
                        ui,
                        &self.env,
                        &self.tabs[i],
                        editor_rect,
                        TOP_INSET,
                        self.settings.font_size,
                        crate::reader::Page {
                            cache: &mut self.reading_cache,
                            pictures: &self.pictures,
                        },
                    );
                    if let Some(path) = opened {
                        self.queue.push(Action::OpenPath(path));
                    }
                }
            } else if let Some(kind) = self.tabs[i].outside {
                let title = self.tabs[i].title.clone();
                let ask =
                    crate::outside::show(ui, &self.env, (&title, kind), editor_rect, TOP_INSET);
                match ask {
                    Some(crate::outside::Ask::OpenInApp) => self.queue.push(Action::OpenOutside),
                    Some(crate::outside::Ask::QuickLook) => self.queue.push(Action::QuickLook),
                    None => {}
                }
            } else if self.tabs[i].book.is_some() {
                crate::grid::show_book(
                    ui,
                    &self.env,
                    &mut self.tabs[i],
                    editor_rect,
                    TOP_INSET,
                    self.settings.font_size,
                );
            } else if self.tabs[i].reading && self.tabs[i].table {
                let row = crate::grid::show(
                    ui,
                    &self.env,
                    &mut self.tabs[i],
                    editor_rect,
                    TOP_INSET,
                    self.settings.font_size,
                );
                // A row double-clicked in the table is edited in the text:
                // the header is line 1 there, so the row is two further on.
                if let Some(row) = row {
                    let b = &mut self.tabs[i];
                    let line = b
                        .sheet
                        .as_ref()
                        .map_or(row + 2, |(_, table)| table.line_of(&b.text, row));
                    b.reading = false;
                    b.want_focus = true;
                    b.goto_line(line);
                }
            } else if self.tabs[i].reading {
                let opened = crate::reader::show(
                    ui,
                    &self.env,
                    &self.tabs[i],
                    editor_rect,
                    TOP_INSET,
                    self.settings.font_size,
                    crate::reader::Page {
                        cache: &mut self.reading_cache,
                        pictures: &self.pictures,
                    },
                );
                if let Some(path) = opened {
                    self.queue.push(Action::OpenPath(path));
                }
            } else {
                editor::show(
                    ui,
                    &self.env,
                    &mut self.tabs[i],
                    editor_rect,
                    TOP_INSET,
                    self.settings.font_size,
                    &self.find,
                );
            }
            if covered {
                self.tabs[i].want_focus |= wanted;
            }
        }
        if out_h > 2.0 {
            let card = Rect::from_min_max(
                pos2(content_left + EDGE, editor_rect.bottom()),
                pos2(full.right() - EDGE, editor_rect.bottom() + out_h - EDGE),
            );
            self.output(ui, card, outp.min(1.0));
        }

        // 2. scroll edge effect beneath the floating bar
        if !self.tabs.is_empty() {
            let strip = Rect::from_min_max(
                pos2(content_left, full.top()),
                pos2(full.right(), full.top() + TOP_INSET + 12.0),
            );
            self.env
                .scroll_edge(&ui.painter().with_clip_rect(editor_rect), strip);
        }

        // 3. control layer
        self.toolbar(ui, bar);
        // Find and replace work on a tab's text in the editor. A tab that
        // only shows a file has no editor, and its text is not to be changed.
        let shows_only = self.tabs.get(self.active).is_some_and(|b| b.view_only());
        if self.find.open && !self.tabs.is_empty() && !shows_only {
            self.find_bar(ui, editor_rect);
        }
        // The pill reports the caret and the interpreter; neither means
        // anything while a document is being read.
        if self.tabs.get(self.active).is_some_and(|b| !b.reading) {
            self.status(ui, editor_rect);
        }
        if side > 0.01 {
            self.sidebar(ui, side_rect, side.clamp(0.0, 1.0));
        }
    }

    // ------------------------------------------------------------ toolbar ----

    fn toolbar(&mut self, ui: &mut Ui, bar: Rect) {
        let t = self.env.theme;
        let ctx = ui.ctx().clone();
        let p = ui.painter().clone();
        let y = bar.top();
        let cy = bar.center().y;

        // Leading: sidebar toggle, alone in its own circle.
        let toggle = Rect::from_min_size(pos2(bar.left(), y), Vec2::splat(BAR_H));
        self.env.material(
            &p,
            toggle,
            BAR_H * 0.5,
            Material::Control,
            1.0,
            energy(ui, "toggle", toggle),
        );
        let tip = format!(
            "Sidebar  {}",
            self.shortcut_text(&ctx, &Action::ToggleSidebar)
        );
        if widgets::icon_btn(
            ui,
            &self.env,
            toggle.shrink(4.0),
            "tb.side",
            &tip,
            false,
            icon::sidebar,
        )
        .clicked()
        {
            self.queue.push(Action::ToggleSidebar);
        }

        // Trailing, right to left: Run (prominent, on its own), More, tools.
        let running = self.runner.running;
        // A table is looked at or edited, as prose is read or edited.
        let (prose, reading, table) = match self.tabs.get(self.active) {
            // A workbook has nothing to run or edit either. Its button hands
            // it to the app that can change it.
            Some(b) if b.view_only() => (true, true, false),
            Some(b) if !running => (b.prose || b.table, b.reading, b.table),
            _ => (false, false, false),
        };
        let book = self.tabs.get(self.active).is_some_and(|b| b.view_only());
        let k = motion::spring(
            &ctx,
            Id::unique("run.k"),
            if running { 1.0 } else { 0.0 },
            motion::SNAPPY,
        )
        .clamp(0.0, 1.0);
        let run_w = motion::spring(
            &ctx,
            Id::unique("run.w"),
            // Wide enough for what the button says.
            if book {
                116.0
            } else if running {
                86.0
            } else {
                78.0
            },
            motion::FLUID,
        );
        let run = Rect::from_min_max(
            pos2(bar.right() - run_w, y),
            pos2(bar.right(), bar.bottom()),
        );
        {
            let resp = ui.interact(run, Id::unique("tb.run"), Sense::click());
            let h = motion::presence(&ctx, Id::unique("run.h"), resp.hovered());
            let press =
                motion::presence(&ctx, Id::unique("run.p"), resp.is_pointer_button_down_on());
            let r = run.shrink(press);
            let tint = widgets::lerp_color(t.accent, t.red, k);
            // A prose file has nothing to run. Its button switches between
            // reading and editing instead, and is plain glass, not tinted.
            let material = if prose {
                Material::Control
            } else {
                Material::Tinted(tint)
            };
            self.env.material(&p, r, r.height() * 0.5, material, 1.0, h);
            let (label, action) = match (prose, reading, running) {
                (true, true, _) if book => ("Open in App", Action::OpenOutside),
                (true, true, _) => ("Edit", Action::ToggleReading),
                (true, false, _) if table => ("Table", Action::ToggleReading),
                (true, false, _) => ("Read", Action::ToggleReading),
                (false, _, true) => ("Stop", Action::Stop),
                (false, _, false) => ("Run", Action::Run),
            };
            let ink = if prose { t.label } else { t.on_accent };
            let glyph = if prose { 0.0 } else { 18.0 };
            let tw = widgets::text_width(&p, label, fonts::strong(13.0));
            let x = r.center().x - (glyph + tw) * 0.5;
            if prose {
                // Text only.
            } else if running {
                icon::stop(&p, pos2(x + 5.5, cy), ink);
            } else {
                icon::play(&p, pos2(x + 5.0, cy), ink);
            }
            widgets::text(
                &p,
                pos2(x + glyph, cy),
                Align2::LEFT_CENTER,
                label,
                fonts::strong(13.0),
                ink,
            );
            if resp.clicked() {
                self.queue.push(action.clone());
            }
            resp.on_hover_text(format!("{label}  {}", self.shortcut_text(&ctx, &action)));
        }

        let more = Rect::from_min_size(pos2(run.left() - 8.0 - BAR_H, y), Vec2::splat(BAR_H));
        self.env.material(
            &p,
            more,
            BAR_H * 0.5,
            Material::Control,
            1.0,
            energy(ui, "more", more),
        );
        let menu_open = matches!(&self.overlay, Overlay::Menu(m) if m.key.starts_with("more"));
        if widgets::icon_btn(
            ui,
            &self.env,
            more.shrink(4.0),
            "tb.more",
            "More",
            menu_open,
            icon::ellipsis,
        )
        .clicked()
        {
            self.queue
                .push(Action::MoreMenu(pos2(more.right(), more.bottom() + 6.0)));
        }

        let tools = Rect::from_min_size(pos2(more.left() - 8.0 - 66.0, y), vec2(66.0, BAR_H));
        self.env.material(
            &p,
            tools,
            BAR_H * 0.5,
            Material::Control,
            1.0,
            energy(ui, "tools", tools),
        );
        let b1 = Rect::from_min_size(pos2(tools.left() + 4.0, y + 4.0), Vec2::splat(28.0));
        let b2 = b1.translate(vec2(30.0, 0.0));
        let tip = format!("Find  {}", self.shortcut_text(&ctx, &Action::Find));
        if widgets::icon_btn(
            ui,
            &self.env,
            b1,
            "tb.find",
            &tip,
            self.find.open,
            icon::search,
        )
        .clicked()
        {
            if self.find.open {
                self.find.open = false;
            } else {
                self.queue.push(Action::Find);
            }
        }
        let tip = format!("Commands  {}", self.shortcut_text(&ctx, &Action::Commands));
        if widgets::icon_btn(ui, &self.env, b2, "tb.cmd", &tip, false, icon::command).clicked() {
            self.queue.push(Action::Commands);
        }

        // Centre: tabs, then "new" in its own circle.
        let x0 = toggle.right() + 8.0;
        let x1 = tools.left() - 8.0 - BAR_H - 8.0;
        let end = self.tab_strip(ui, x0, x1.max(x0 + 60.0), y);
        let plus_x = if self.tabs.is_empty() { x0 } else { end + 8.0 };
        let plus = Rect::from_min_size(pos2(plus_x, y), Vec2::splat(BAR_H));
        self.env.material(
            &p,
            plus,
            BAR_H * 0.5,
            Material::Control,
            1.0,
            energy(ui, "plus", plus),
        );
        let tip = format!("New File  {}", self.shortcut_text(&ctx, &Action::NewFile));
        if widgets::icon_btn(
            ui,
            &self.env,
            plus.shrink(4.0),
            "tb.new",
            &tip,
            false,
            icon::plus,
        )
        .clicked()
        {
            self.queue.push(Action::NewFile);
        }
    }

    /// Tabs share one capsule; the selection is a pill that slides between
    /// them on a spring. Returns the capsule's right edge.
    fn tab_strip(&mut self, ui: &mut Ui, x0: f32, x1: f32, y: f32) -> f32 {
        let n = self.tabs.len();
        if n == 0 {
            return x0;
        }
        let t = self.env.theme;
        let ctx = ui.ctx().clone();
        let p = ui.painter().clone();
        let (pad, gap) = (4.0, 2.0);
        let font = fonts::ui(13.0);

        let natural: Vec<f32> = self
            .tabs
            .iter()
            .map(|b| (widgets::text_width(&p, &b.title, font.clone()) + 50.0).clamp(96.0, 220.0))
            .collect();
        let sum: f32 = natural.iter().sum();
        let room = (x1 - x0 - pad * 2.0 - gap * (n as f32 - 1.0)).max(34.0 * n as f32);
        let k = (room / sum).min(1.0);
        let widths: Vec<f32> = natural.iter().map(|w| (w * k).max(34.0)).collect();
        let total = widths.iter().sum::<f32>() + gap * (n as f32 - 1.0) + pad * 2.0;
        let capsule = Rect::from_min_size(pos2(x0, y), vec2(total, BAR_H));
        let energy = motion::presence(
            &ctx,
            Id::unique("energy.tabs"),
            ui.rect_contains_pointer(capsule),
        );
        self.env
            .material(&p, capsule, BAR_H * 0.5, Material::Control, 1.0, energy);

        let mut rects = Vec::with_capacity(n);
        let mut x = x0 + pad;
        for w in &widths {
            rects.push(Rect::from_min_size(
                pos2(x, y + pad),
                vec2(*w, BAR_H - pad * 2.0),
            ));
            x += w + gap;
        }

        if let Some(r) = rects.get(self.active) {
            let sx = motion::spring(&ctx, Id::unique("tabsel.x"), r.left(), motion::FLUID);
            let sw =
                motion::spring(&ctx, Id::unique("tabsel.w"), r.width(), motion::FLUID).max(8.0);
            let pill = Rect::from_min_size(pos2(sx, r.top()), vec2(sw, r.height()));
            p.rect_filled(pill, CornerRadius::from(pill.height() * 0.5), t.fill);
        }

        for (i, r) in rects.iter().copied().enumerate() {
            let b = &self.tabs[i];
            let selected = i == self.active;
            let resp = ui.interact(r, Id::unique(("tab", b.id)), Sense::click());
            let over = ui.rect_contains_pointer(r);
            let h = motion::presence(&ctx, Id::unique(("tab.h", b.id)), over);
            if !selected && h > 0.01 {
                p.rect_filled(
                    r,
                    CornerRadius::from(r.height() * 0.5),
                    t.fill3.gamma_multiply(h),
                );
            }
            let roomy = r.width() > 64.0;
            let slot =
                Rect::from_center_size(pos2(r.left() + 15.0, r.center().y), Vec2::splat(18.0));
            if roomy {
                if over {
                    if widgets::icon_btn(
                        ui,
                        &self.env,
                        slot,
                        ("tab.x", b.id),
                        "",
                        false,
                        icon::close,
                    )
                    .clicked()
                    {
                        self.queue.push(Action::CloseTab(b.id));
                    }
                } else if b.dirty {
                    p.circle_filled(slot.center(), 3.2, t.label2);
                } else {
                    let kind = if b.lang == Lang::Python {
                        Kind::Python
                    } else {
                        Kind::of(&b.title, false)
                    };
                    let tint = t
                        .kind(kind)
                        .gamma_multiply(if selected { 1.0 } else { 0.7 });
                    icon::file(&p, slot.center(), kind, tint);
                }
            }
            let left = if roomy {
                r.left() + 28.0
            } else {
                r.left() + 10.0
            };
            widgets::label(
                &p,
                pos2(left, r.center().y),
                &b.title,
                font.clone(),
                if selected { t.label } else { t.label2 },
                r.right() - 10.0 - left,
            );
            if resp.clicked() {
                self.queue.push(Action::SelectTab(i));
            }
            if resp.middle_clicked() {
                self.queue.push(Action::CloseTab(b.id));
            }
            if let Some(path) = &b.path {
                resp.on_hover_text(path.display().to_string());
            }
        }
        capsule.right()
    }

    // ------------------------------------------------------------ sidebar ----

    fn sidebar(&mut self, ui: &mut Ui, rect: Rect, presence: f32) {
        let t = self.env.theme;
        let p = ui.painter().clone();
        self.env
            .material(&p, rect, 16.0, Material::Regular, presence, 0.0);

        let inner = rect.shrink(8.0);
        let mut child = widgets::child(ui, inner, Layout::top_down(Align::Min), "sidebar");
        child.set_clip_rect(rect.intersect(ui.clip_rect()));
        child.set_opacity(presence);
        let cp = child.painter().clone();

        let root = self.explorer.root.clone();
        let active = self.active;
        let mut out: Vec<Action> = Vec::new();
        let mut top = inner.top();

        // Open files that the tree cannot show, because they are not in the
        // folder or there is no folder. Listing them keeps the sidebar true
        // to where the file in front really is.
        let elsewhere: Vec<(usize, String, PathBuf, Kind)> = self
            .tabs
            .iter()
            .enumerate()
            .filter(|(_, b)| match (&b.path, &root) {
                (Some(path), Some(root)) => !path.starts_with(root),
                _ => true,
            })
            .map(|(i, b)| {
                let kind = if b.lang == Lang::Python {
                    Kind::Python
                } else {
                    Kind::of(&b.title, false)
                };
                (i, b.title.clone(), b.path.clone().unwrap_or_default(), kind)
            })
            .collect();
        if !elsewhere.is_empty() {
            let caption = if root.is_some() {
                "Other Open Files"
            } else {
                "Open Files"
            };
            widgets::label(
                &cp,
                pos2(inner.left() + 8.0, top + 14.0),
                caption,
                fonts::ui(11.5),
                t.label3,
                inner.width() - 16.0,
            );
            top += 28.0;
            // A long list scrolls in its own space and leaves room for the tree.
            let rows = elsewhere.len().min(ELSEWHERE_ROWS) as f32;
            let area = Rect::from_min_size(
                pos2(inner.left(), top),
                vec2(inner.width(), rows * (explorer::ROW_H + 1.0)),
            );
            let mut eui =
                widgets::child(&mut child, area, Layout::top_down(Align::Min), "elsewhere");
            eui.set_clip_rect(area.intersect(ui.clip_rect()));
            egui::ScrollArea::vertical()
                .id_salt("elsewhere")
                .auto_shrink([false, false])
                .show(&mut eui, |ui| {
                    ui.spacing_mut().item_spacing = vec2(0.0, 1.0);
                    for (i, title, path, kind) in &elsewhere {
                        let (r, _) = ui.allocate_exact_size(
                            vec2(ui.available_width(), explorer::ROW_H),
                            Sense::hover(),
                        );
                        let resp = widgets::row(
                            ui,
                            &self.env,
                            r,
                            ("elsewhere", *i),
                            8.0,
                            *i == active,
                            Sense::click(),
                        );
                        if ui.is_rect_visible(r) {
                            let p = ui.painter();
                            let cy = r.center().y;
                            icon::file(p, pos2(r.left() + 16.0, cy), *kind, t.kind(*kind));
                            // The folder it lives in, dimmed, at the right.
                            let place = path
                                .parent()
                                .and_then(|d| d.file_name())
                                .map(|d| d.to_string_lossy().to_string())
                                .unwrap_or_default();
                            let g = widgets::elided(
                                p,
                                &place,
                                fonts::ui(11.5),
                                t.label3,
                                r.width() * 0.38,
                            );
                            let place_w = g.size().x;
                            p.galley(
                                pos2(r.right() - 8.0 - place_w, cy - g.size().y * 0.5),
                                g,
                                t.label3,
                            );
                            widgets::label(
                                p,
                                pos2(r.left() + 28.0, cy),
                                title,
                                fonts::ui(13.0),
                                t.label,
                                r.width() - 28.0 - 8.0 - place_w - 10.0,
                            );
                        }
                        if resp.clicked() {
                            out.push(Action::SelectTab(*i));
                        }
                        if !path.as_os_str().is_empty() {
                            resp.on_hover_text(path.display().to_string());
                        }
                    }
                });
            top = area.bottom() + 6.0;
            if root.is_some() {
                cp.line_segment(
                    [
                        pos2(inner.left() + 8.0, top),
                        pos2(inner.right() - 8.0, top),
                    ],
                    Stroke::new(1.0_f32, t.separator),
                );
                top += 5.0;
            }
        }

        let head = Rect::from_min_size(pos2(inner.left(), top), vec2(inner.width(), 32.0));
        let list = Rect::from_min_max(pos2(inner.left(), head.bottom() + 4.0), inner.max);
        if let Some(root) = &root {
            let name = root
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            widgets::label(
                &cp,
                pos2(head.left() + 8.0, head.center().y),
                &name,
                fonts::strong(13.0),
                t.label,
                head.width() - 48.0,
            );
            let plus = Rect::from_min_size(
                pos2(head.right() - 28.0, head.top() + 2.0),
                Vec2::splat(28.0),
            );
            if widgets::icon_btn(
                &child,
                &self.env,
                plus,
                "sb.new",
                "New File",
                false,
                icon::plus,
            )
            .clicked()
            {
                out.push(Action::NewFilePrompt(root.clone()));
            }

            let mut lui = widgets::child(&mut child, list, Layout::top_down(Align::Min), "tree");
            lui.set_clip_rect(list.intersect(ui.clip_rect()));
            let active = self.tabs.get(self.active).and_then(|b| b.path.clone());
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(&mut lui, |ui| {
                    ui.spacing_mut().item_spacing = vec2(0.0, 1.0);
                    self.explorer
                        .show(ui, &self.env, active.as_deref(), &mut out);
                });
        } else {
            // No folder is open. Offer to open one, and to go back to the
            // one that was open before this visit.
            let last = self.settings.project.clone().filter(|p| p.is_dir());
            let (mut y, centred) = if elsewhere.is_empty() {
                widgets::label(
                    &cp,
                    pos2(head.left() + 8.0, head.center().y),
                    "No Folder",
                    fonts::strong(13.0),
                    t.label2,
                    head.width() - 16.0,
                );
                let c = list.center();
                widgets::text(
                    &cp,
                    pos2(c.x, c.y - 26.0),
                    Align2::CENTER_CENTER,
                    "Open a folder to browse its files.",
                    fonts::ui(12.5),
                    t.label2,
                );
                (c.y - 5.0, true)
            } else {
                (top + 8.0, false)
            };
            let width = if centred { 128.0 } else { inner.width() - 16.0 };
            let button = |label: &str, salt: &str, y: f32| {
                let b = Rect::from_center_size(
                    pos2(inner.center().x, y + 15.0),
                    vec2(width.max(128.0), 30.0),
                );
                widgets::push_button(&child, &self.env, b, salt, label, Btn::Glass, presence)
                    .clicked()
            };
            if button("Open Folder…", "sb.open", y) {
                out.push(Action::OpenFolderDialog);
            }
            y += 38.0;
            if let Some(last) = last.as_deref().filter(|_| !centred) {
                let name = last
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                if button(&format!("Reopen {name}"), "sb.reopen", y) {
                    out.push(Action::ReopenSession);
                }
            }
        }
        self.queue.extend(out);

        // Drag the trailing edge to resize.
        let grip = Rect::from_min_max(
            pos2(rect.right() - 3.0, rect.top() + 16.0),
            pos2(rect.right() + 5.0, rect.bottom() - 16.0),
        );
        let resp = ui
            .interact(grip, Id::unique("sb.grip"), Sense::drag())
            .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        if resp.dragged() {
            self.settings.sidebar_w =
                (self.settings.sidebar_w + resp.drag_delta().x).clamp(180.0, 460.0);
        }
    }

    // ------------------------------------------------------------- output ----

    fn output(&mut self, ui: &mut Ui, card: Rect, presence: f32) {
        let t = self.env.theme;
        let ctx = ui.ctx().clone();
        if card.height() < 40.0 {
            return;
        }
        // Content layer: an ordinary opaque surface, not glass.
        ui.painter().rect(
            card,
            14.0,
            t.bg2,
            Stroke::new(1.0_f32, t.separator),
            egui::StrokeKind::Inside,
        );

        let grip = Rect::from_min_max(
            pos2(card.left() + 20.0, card.top() - 5.0),
            pos2(card.right() - 20.0, card.top() + 4.0),
        );
        let resp = ui
            .interact(grip, Id::unique("out.grip"), Sense::drag())
            .on_hover_cursor(egui::CursorIcon::ResizeVertical);
        if resp.dragged() {
            self.output_h = (self.output_h - resp.drag_delta().y).clamp(120.0, 700.0);
        }

        let mut child = widgets::child(ui, card, Layout::top_down(Align::Min), "output");
        child.set_clip_rect(card.intersect(ui.clip_rect()));
        child.set_opacity(presence);
        let p = child.painter().clone();

        let head = Rect::from_min_size(card.min, vec2(card.width(), 38.0));
        let cy = head.center().y;
        let w = widgets::label(
            &p,
            pos2(head.left() + 16.0, cy),
            "Output",
            fonts::strong(13.0),
            t.label,
            120.0,
        );
        let mut sx = head.left() + 16.0 + w + 12.0;
        if self.runner.running {
            let pulse = 0.55 + 0.45 * ((ctx.input(|i| i.time) * 3.2).sin() as f32);
            p.circle_filled(pos2(sx + 3.0, cy), 3.2, t.accent.gamma_multiply(pulse));
            sx += 13.0;
            let secs = self
                .runner
                .started
                .map(|s| s.elapsed().as_secs_f32())
                .unwrap_or(0.0);
            widgets::label(
                &p,
                pos2(sx, cy),
                &format!("Running  {secs:.1}s"),
                fonts::ui(12.0),
                t.label2,
                200.0,
            );
        } else if let Some((code, dur)) = self.runner.last {
            let secs = dur.as_secs_f32();
            let (text, color) = match code {
                Some(0) => (format!("Finished in {secs:.2}s"), t.green),
                Some(c) => (format!("Failed with exit code {c} after {secs:.2}s"), t.red),
                None => ("Stopped".to_string(), t.label2),
            };
            p.circle_filled(pos2(sx + 3.0, cy), 3.2, color);
            sx += 13.0;
            widgets::label(&p, pos2(sx, cy), &text, fonts::ui(12.0), color, 320.0);
        }

        let close = Rect::from_min_size(
            pos2(head.right() - 36.0, head.top() + 5.0),
            Vec2::splat(28.0),
        );
        if widgets::icon_btn(
            &child,
            &self.env,
            close,
            "out.close",
            "Hide Output",
            false,
            icon::close,
        )
        .clicked()
        {
            self.output_open = false;
        }
        let clear = close.translate(vec2(-30.0, 0.0));
        if widgets::icon_btn(
            &child,
            &self.env,
            clear,
            "out.clear",
            "Clear",
            false,
            icon::clear,
        )
        .clicked()
        {
            self.runner.clear();
        }

        let input_h = if self.runner.running { 40.0 } else { 8.0 };
        let body = Rect::from_min_max(
            pos2(card.left() + 16.0, head.bottom()),
            pos2(card.right() - 6.0, card.bottom() - input_h),
        );
        if body.height() > 12.0 {
            let mut bui = widgets::child(&mut child, body, Layout::top_down(Align::Min), "body");
            bui.set_clip_rect(body.intersect(ui.clip_rect()));
            bui.spacing_mut().item_spacing = Vec2::ZERO;
            let font = fonts::mono((self.settings.font_size - 1.0).max(10.0));
            let row_h = (font.size * 1.5).round();
            let n = self.runner.lines.len();
            // Anything on standard error that is not recognised stays warm,
            // but quieter than a real error.
            let stderr = widgets::lerp_color(t.label, t.red, 0.5);
            if n == 0 {
                widgets::text(
                    &p,
                    body.left_top() + vec2(0.0, 4.0),
                    Align2::LEFT_TOP,
                    "Run a file to see its output here.",
                    fonts::ui(12.5),
                    t.label3,
                );
            }
            let mut jump: Option<(PathBuf, usize)> = None;
            egui::ScrollArea::both()
                .auto_shrink([false, false])
                .stick_to_bottom(true)
                .show_rows(&mut bui, row_h, n, |ui, range| {
                    ui.style_mut().interaction.selectable_labels = true;
                    for i in range {
                        let line = &self.runner.lines[i];
                        let tone = tone::tone(line.stream, &line.text);
                        // Anything a tool wrote about the code may point at a
                        // place in a file: a traceback, a compiler's error.
                        let link = jump_of(line, self.runner.dir.as_deref());
                        let color = match tone {
                            Tone::Plain | Tone::Source => t.label,
                            Tone::Dim => t.label3,
                            Tone::TraceHead => t.label2,
                            // Blue only where a click goes somewhere.
                            Tone::Link if link.is_some() => t.accent,
                            Tone::Link => t.label2,
                            Tone::Caret | Tone::Warning => t.yellow,
                            Tone::Error => t.red,
                            Tone::Stderr => stderr,
                        };
                        // The line that says what went wrong gets a wash of
                        // its colour, so it can be found in a long traceback.
                        let wash = matches!(tone, Tone::Error | Tone::Warning);
                        ui.allocate_ui_with_layout(
                            vec2(ui.available_width(), row_h),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                let text = if line.text.is_empty() {
                                    " "
                                } else {
                                    line.text.as_str()
                                };
                                let fmt = |color, underline: bool| egui::TextFormat {
                                    font_id: font.clone(),
                                    color,
                                    underline: if underline {
                                        Stroke::new(1.0_f32, color)
                                    } else {
                                        Stroke::NONE
                                    },
                                    ..Default::default()
                                };
                                // A little room on the left, so a washed
                                // line's text does not touch the wash's edge.
                                ui.add_space(6.0);
                                if wash {
                                    ui.painter().rect_filled(
                                        ui.max_rect(),
                                        CornerRadius::from(4.0),
                                        color.gamma_multiply(0.11),
                                    );
                                }
                                let mut job = egui::text::LayoutJob::default();
                                let named = if wash {
                                    tone::exception_name(text)
                                } else {
                                    None
                                };
                                match line
                                    .echo
                                    .filter(|e| *e <= text.len() && text.is_char_boundary(*e))
                                {
                                    // Typed input is tinted so it reads apart from program output.
                                    Some(e) => {
                                        job.append(&text[..e], 0.0, fmt(color, false));
                                        job.append(&text[e..], 0.0, fmt(t.accent, false));
                                    }
                                    None if link.is_some() => {
                                        let lead = text.len() - text.trim_start().len();
                                        job.append(&text[..lead], 0.0, fmt(color, false));
                                        job.append(&text[lead..], 0.0, fmt(color, true));
                                    }
                                    // "ValueError: bad input": the name in
                                    // colour, what it says in plain text.
                                    None if named.is_some() => {
                                        let n = named.unwrap_or(0);
                                        job.append(&text[..n], 0.0, fmt(color, false));
                                        job.append(&text[n..], 0.0, fmt(t.label, false));
                                    }
                                    None => job.append(text, 0.0, fmt(color, false)),
                                }
                                let mut label =
                                    egui::Label::new(job).wrap_mode(egui::TextWrapMode::Extend);
                                if link.is_some() {
                                    label = label.sense(Sense::click());
                                }
                                let r = ui.add(label);
                                if let Some(l) = &link
                                    && r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
                                {
                                    jump = Some(l.clone());
                                }
                            },
                        );
                    }
                });
            if let Some((path, line)) = jump {
                self.queue.push(Action::Jump(path, line));
            }
        }

        if self.runner.running {
            let field = Rect::from_min_max(
                pos2(card.left() + 12.0, card.bottom() - 36.0),
                pos2(card.right() - 12.0, card.bottom() - 8.0),
            );
            let id = Id::unique(STDIN);
            let r = widgets::field(
                &mut child,
                &self.env,
                field,
                id,
                &mut self.runner.input,
                "Type input, then press Return",
                fonts::mono(12.5),
            );
            if r.lost_focus() && ctx.input(|i| i.key_pressed(Key::Enter)) {
                let line = std::mem::take(&mut self.runner.input);
                self.runner.send_stdin(&line);
                child.memory_mut(|m| m.request_focus(id));
            }
        }
    }

    // ----------------------------------------------------------- find bar ----

    fn find_bar(&mut self, ui: &mut Ui, editor: Rect) {
        let t = self.env.theme;
        let ctx = ui.ctx().clone();
        let p = ui.painter().clone();
        let rows = if self.find.with_replace { 2.0 } else { 1.0 };
        let w = 420.0_f32.min(editor.width() - EDGE * 2.0);
        let pad = 6.0;
        let h = pad * 2.0 + rows * 28.0 + (rows - 1.0) * 6.0;
        let pid = Id::unique("find.presence");
        motion::prime(&ctx, pid, 0.0);
        let a = motion::spring(&ctx, pid, 1.0, motion::FLUID);
        let rect = Rect::from_min_size(
            pos2(
                editor.right() - EDGE - w,
                editor.top() + TOP_INSET + 2.0 - (1.0 - a) * 10.0,
            ),
            vec2(w, h),
        );
        let fade = a.clamp(0.0, 1.0);
        self.env
            .material(&p, rect, 14.0, Material::Regular, fade, 0.0);
        ui.interact(rect, Id::unique("find.bg"), Sense::click());

        let mut child = widgets::child(ui, rect, Layout::top_down(Align::Min), "find");
        child.set_opacity(fade);
        let cp = child.painter().clone();
        let y = rect.top() + pad;
        let qid = Id::unique(FIND_QUERY);
        let rid = Id::unique(FIND_REPLACE);

        // Keys while a find field has focus.
        let in_find = ctx.memory(|m| m.has_focus(qid) || m.has_focus(rid));
        let mut step: Option<bool> = None;
        if in_find {
            if ctx.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::Enter)) {
                step = Some(false);
            } else if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
                step = Some(true);
            }
        }

        // Row 1: query, count, previous / next, match case, close.
        let right = rect.right() - pad;
        let close = Rect::from_min_size(pos2(right - 28.0, y), Vec2::splat(28.0));
        let case = close.translate(vec2(-30.0, 0.0));
        let next = case.translate(vec2(-30.0, 0.0));
        let prev = next.translate(vec2(-30.0, 0.0));
        let field = Rect::from_min_max(
            pos2(rect.left() + pad, y),
            pos2(prev.left() - 6.0, y + 28.0),
        );

        let count = if self.find.query.is_empty() {
            String::new()
        } else if self.find.hits.is_empty() {
            "No results".to_string()
        } else {
            match self.find.current {
                Some(i) => format!("{} of {}", i + 1, self.find.hits.len()),
                None => format!("{}", self.find.hits.len()),
            }
        };
        let cw = if count.is_empty() {
            0.0
        } else {
            widgets::text_width(&cp, &count, fonts::ui(11.5)) + 10.0
        };
        // 14 pt panel corner minus 6 pt padding gives the field's 8 pt radius.
        let typing = Rect::from_min_max(field.min, pos2(field.right() - cw, field.bottom()));
        cp.rect_filled(field, CornerRadius::from(8.0), t.fill2);
        {
            let mut f = widgets::child(
                &mut child,
                typing.shrink2(vec2(9.0, 0.0)),
                Layout::left_to_right(Align::Center),
                "q",
            );
            f.add(
                egui::TextEdit::singleline(&mut self.find.query)
                    .id(qid)
                    .frame(egui::Frame::NONE)
                    .font(fonts::ui(13.0))
                    .margin(egui::Margin::ZERO)
                    .align(egui::Align2::LEFT_CENTER)
                    .hint_text(egui::RichText::new("Find").color(t.label3))
                    .desired_width(typing.width() - 18.0),
            );
        }
        if !count.is_empty() {
            widgets::text(
                &cp,
                pos2(field.right() - 9.0, field.center().y),
                Align2::RIGHT_CENTER,
                &count,
                fonts::ui(11.5),
                t.label3,
            );
        }
        if self.find.focus {
            child.memory_mut(|m| m.request_focus(qid));
            let mut st = egui::text_edit::TextEditState::load(&ctx, qid).unwrap_or_default();
            st.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(self.find.query.chars().count()),
            )));
            st.store(&ctx, qid);
            self.find.focus = false;
        }

        if widgets::icon_btn(
            &child,
            &self.env,
            prev,
            "find.prev",
            "Previous",
            false,
            |p, c, col| icon::arrow(p, c, true, col),
        )
        .clicked()
        {
            step = Some(false);
        }
        if widgets::icon_btn(
            &child,
            &self.env,
            next,
            "find.next",
            "Next",
            false,
            |p, c, col| icon::arrow(p, c, false, col),
        )
        .clicked()
        {
            step = Some(true);
        }
        let on = self.find.case;
        if widgets::icon_btn(
            &child,
            &self.env,
            case,
            "find.case",
            "Match Case",
            on,
            |p, c, col| {
                widgets::text(p, c, Align2::CENTER_CENTER, "Aa", fonts::ui(12.5), col);
            },
        )
        .clicked()
        {
            self.find.case = !self.find.case;
        }
        let mut closing = false;
        if widgets::icon_btn(
            &child,
            &self.env,
            close,
            "find.close",
            "Close",
            false,
            icon::close,
        )
        .clicked()
        {
            closing = true;
        }

        // Row 2: replacement.
        let mut do_replace = false;
        let mut do_all = false;
        if self.find.with_replace {
            let y2 = y + 34.0;
            let all = Rect::from_min_size(pos2(right - 44.0, y2), vec2(44.0, 28.0));
            let one = Rect::from_min_size(pos2(all.left() - 6.0 - 70.0, y2), vec2(70.0, 28.0));
            let rf = Rect::from_min_max(
                pos2(rect.left() + pad, y2),
                pos2(one.left() - 6.0, y2 + 28.0),
            );
            widgets::field(
                &mut child,
                &self.env,
                rf,
                rid,
                &mut self.find.replace,
                "Replace",
                fonts::ui(13.0),
            );
            for (r, label, flag) in [(one, "Replace", &mut do_replace), (all, "All", &mut do_all)] {
                let resp = widgets::row(
                    &child,
                    &self.env,
                    r,
                    ("find.btn", label),
                    8.0,
                    false,
                    Sense::click(),
                );
                cp.rect_filled(r, CornerRadius::from(8.0), t.fill3);
                widgets::text(
                    &cp,
                    r.center(),
                    Align2::CENTER_CENTER,
                    label,
                    fonts::ui(12.5),
                    t.label,
                );
                if resp.clicked() {
                    *flag = true;
                }
            }
        }

        if let Some(b) = self.tabs.get_mut(self.active) {
            self.find.sync(b);
            if let Some(forward) = step {
                self.find.step(b, forward);
                // Keep typing in the find field while stepping through matches.
                b.want_focus = false;
            }
            if do_replace {
                self.find.replace_current(b);
            }
            if do_all {
                let n = self.find.replace_all(b);
                self.toast = Some(Toast {
                    text: format!("Replaced {n} occurrence{}", if n == 1 { "" } else { "s" }),
                    born: Instant::now(),
                    error: false,
                });
            }
            if closing {
                self.find.open = false;
                b.want_focus = true;
            }
        }
        if !self.find.open {
            motion::forget(&ctx, pid);
        }
    }

    // -------------------------------------------------------------- status ----

    fn status(&mut self, ui: &mut Ui, editor: Rect) {
        let t = self.env.theme;
        let ctx = ui.ctx().clone();
        let p = ui.painter().clone();
        let Some(b) = self.tabs.get(self.active) else {
            return;
        };
        let (a, z) = (b.sel.0.min(b.sel.1), b.sel.0.max(b.sel.1));
        let pos = if a == z {
            format!("Line {}, Column {}", b.line, b.col)
        } else {
            format!("Line {}, Column {}  ·  {} selected", b.line, b.col, z - a)
        };
        let searching = self.python_rx.is_some();
        // For Python the pill reports the interpreter. For anything else it
        // names the language the file is in.
        let is_python = b.lang == Lang::Python;
        let py = if !is_python {
            match (b.lang.label(), b.colouring) {
                ("", Colouring::Grammar(grammar)) => grammar.name().to_string(),
                ("", Colouring::Conf(flavour)) => flavour.label().to_string(),
                ("", _) => "Plain Text".to_string(),
                (label, _) => label.to_string(),
            }
        } else if self.python.is_some() && !self.python_version.is_empty() {
            self.python_version.clone()
        } else if self.python.is_some() || searching {
            "Python".to_string()
        } else {
            "No Python".to_string()
        };
        let font = fonts::ui(11.5);
        let w1 = widgets::text_width(&p, &pos, font.clone());
        let mark = if is_python && self.python.is_some() {
            11.0
        } else {
            0.0
        };
        let w2 = widgets::text_width(&p, &py, font.clone()) + mark;
        let h = 26.0;
        let total = 12.0 + w1 + 12.0 + 1.0 + 12.0 + w2 + 12.0;
        let rect = Rect::from_min_size(
            pos2(
                editor.right() - EDGE - 6.0 - total,
                editor.bottom() - EDGE - h,
            ),
            vec2(total, h),
        );
        if rect.left() < editor.left() + 60.0 || rect.top() < editor.top() + TOP_INSET {
            return;
        }
        let energy = motion::presence(
            &ctx,
            Id::unique("energy.status"),
            ui.rect_contains_pointer(rect),
        );
        self.env
            .material(&p, rect, h * 0.5, Material::Control, 1.0, energy);
        let cy = rect.center().y;
        let seg1 = Rect::from_min_max(
            rect.min,
            pos2(rect.left() + 12.0 + w1 + 12.0, rect.bottom()),
        );
        let seg2 = Rect::from_min_max(pos2(seg1.right() + 1.0, rect.top()), rect.max);
        p.line_segment(
            [
                pos2(seg1.right() + 0.5, rect.top() + 7.0),
                pos2(seg1.right() + 0.5, rect.bottom() - 7.0),
            ],
            Stroke::new(1.0_f32, t.separator),
        );
        let r1 = ui.interact(seg1, Id::unique("status.pos"), Sense::click());
        let r2 = ui.interact(seg2, Id::unique("status.py"), Sense::click());
        let c1 = if r1.hovered() { t.label } else { t.label2 };
        let warn = is_python && self.python.is_none() && !searching;
        let c2 = if warn {
            t.orange
        } else if r2.hovered() {
            t.label
        } else {
            t.label2
        };
        widgets::text(
            &p,
            pos2(seg1.left() + 12.0, cy),
            Align2::LEFT_CENTER,
            &pos,
            font.clone(),
            c1,
        );
        if mark > 0.0 {
            p.circle_filled(pos2(seg2.left() + 15.0, cy), 3.0, t.yellow);
        }
        widgets::text(
            &p,
            pos2(seg2.left() + 12.0 + mark, cy),
            Align2::LEFT_CENTER,
            &py,
            font,
            c2,
        );
        if r1.on_hover_text("Go to Line").clicked() {
            self.queue.push(Action::GotoLinePrompt);
        }
        let tip = match &self.python {
            _ if !is_python => format!("Language: {py}"),
            Some(p) => format!("Interpreter: {}", p.display()),
            None => "Choose a Python interpreter".to_string(),
        };
        if r2.on_hover_text(tip).clicked() && is_python {
            self.queue.push(Action::PickInterpreter);
        }
    }

    // ----------------------------------------------------------- title bar ----

    /// The title bar's contents on macOS: the icon and the window title, level
    /// with the system's window buttons. The system's own bar is see-through
    /// and still lies over this strip.
    fn title_bar(&self, ui: &Ui, bar: Rect) {
        let t = self.env.theme;
        let ctx = ui.ctx();
        let focused = ctx.input(|i| i.focused);
        let p = ui.painter().with_clip_rect(bar);
        // Like the system's title, both fade while another window is in front.
        let color = if focused { t.label } else { t.label3 };
        let text = widgets::elided(
            &p,
            &self.title,
            fonts::strong(13.0),
            color,
            title_room(bar) - TITLE_ICON - TITLE_GAP,
        );
        // On a whole point, so the icon is not drawn across two pixels.
        let left = title_left(bar, TITLE_ICON + TITLE_GAP + text.size().x).round();
        let tile = Rect::from_min_size(
            pos2(left, bar.center().y - TITLE_ICON * 0.5),
            vec2(TITLE_ICON, TITLE_ICON),
        );
        self.logo.paint(&p, tile, if focused { 1.0 } else { 0.5 });
        p.galley(
            pos2(
                tile.right() + TITLE_GAP,
                bar.center().y - text.size().y * 0.5,
            ),
            text,
            color,
        );

        // The system's bar takes a drag or a double-click here before the app
        // sees it. Should one arrive anyway, do what the system would have.
        let resp = ui.interact(bar, Id::unique("titlebar"), Sense::click_and_drag());
        if resp.drag_started_by(egui::PointerButton::Primary) {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }
        if resp.double_clicked() {
            let zoomed = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
            ctx.send_viewport_cmd(ViewportCommand::Maximized(!zoomed));
        }
    }

    // ------------------------------------------------------------- welcome ----

    fn welcome(&mut self, ui: &mut Ui, rect: Rect) {
        let t = self.env.theme;
        let ctx = ui.ctx().clone();
        let p = ui.painter().with_clip_rect(rect);
        let recents: Vec<PathBuf> = self
            .settings
            .recent
            .iter()
            .filter(|r| r.is_dir())
            .take(5)
            .cloned()
            .collect();
        let w = 360.0_f32.min(rect.width() - 48.0);
        let row_h = 34.0;
        let h = 58.0
            + 3.0 * row_h
            + if recents.is_empty() {
                0.0
            } else {
                44.0 + recents.len() as f32 * row_h
            };
        let left = rect.center().x - w * 0.5;
        let mut y = (rect.center().y - h * 0.5).max(rect.top() + TOP_INSET + 20.0);

        // The icon's tile starts where the labels below it start. With 18 pt
        // of air under it the header is as tall as the bare name used to be.
        let tile = Rect::from_min_size(pos2(left + 10.0, y), vec2(WELCOME_ICON, WELCOME_ICON));
        self.logo.paint(&p, tile, 1.0);
        widgets::text(
            &p,
            pos2(tile.right() + 12.0, tile.center().y),
            Align2::LEFT_CENTER,
            APP_NAME,
            fonts::strong(28.0),
            t.label,
        );
        y += 58.0;

        let actions = [
            ("New File", Action::NewFile),
            ("Open File…", Action::OpenFileDialog),
            ("Open Folder…", Action::OpenFolderDialog),
        ];
        for (i, (label, action)) in actions.iter().enumerate() {
            let r = Rect::from_min_size(pos2(left, y), vec2(w, row_h));
            let resp = widgets::row(
                ui,
                &self.env,
                r,
                ("welcome", i),
                10.0,
                false,
                Sense::click(),
            );
            widgets::text(
                &p,
                pos2(r.left() + 10.0, r.center().y),
                Align2::LEFT_CENTER,
                label,
                fonts::ui(14.0),
                t.accent,
            );
            let key = self.shortcut_text(&ctx, action);
            widgets::text(
                &p,
                pos2(r.right() - 10.0, r.center().y),
                Align2::RIGHT_CENTER,
                &key,
                fonts::ui(12.5),
                t.label3,
            );
            if resp.clicked() {
                self.queue.push(action.clone());
            }
            y += row_h;
        }

        if !recents.is_empty() {
            y += 20.0;
            widgets::text(
                &p,
                pos2(left + 10.0, y),
                Align2::LEFT_TOP,
                "Recent",
                fonts::strong(12.5),
                t.label2,
            );
            y += 24.0;
            for (i, path) in recents.iter().enumerate() {
                let r = Rect::from_min_size(pos2(left, y), vec2(w, row_h));
                let resp =
                    widgets::row(ui, &self.env, r, ("recent", i), 10.0, false, Sense::click());
                let name = path
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                let nw = widgets::label(
                    &p,
                    pos2(r.left() + 10.0, r.center().y),
                    &name,
                    fonts::ui(14.0),
                    t.label,
                    w * 0.5,
                );
                let parent = path
                    .parent()
                    .map(|d| d.display().to_string())
                    .unwrap_or_default();
                let g = widgets::elided(&p, &parent, fonts::ui(12.0), t.label3, w - nw - 40.0);
                p.galley(
                    pos2(
                        r.right() - 10.0 - g.size().x,
                        r.center().y - g.size().y * 0.5,
                    ),
                    g,
                    t.label3,
                );
                if resp.clicked() {
                    self.queue.push(Action::OpenFolder(path.clone()));
                }
                y += row_h;
            }
        }
    }

    // --------------------------------------------------------------- toast ----

    fn paint_toast(&mut self, ctx: &Context) {
        let Some(toast) = &self.toast else { return };
        let life = if toast.error { 5.0 } else { 2.2 };
        let age = toast.born.elapsed().as_secs_f32();
        let showing = age < life;
        let id = Id::unique("toast.presence");
        motion::prime(ctx, id, 0.0);
        let a = motion::spring(ctx, id, if showing { 1.0 } else { 0.0 }, motion::FLUID);
        if !showing && a <= 0.01 {
            self.toast = None;
            motion::forget(ctx, id);
            return;
        }
        if showing {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
        let t = self.env.theme;
        let screen = ctx.content_rect();
        let font = fonts::ui(12.5);
        let text = toast.text.clone();
        let error = toast.error;
        egui::Area::new(Id::unique("toast"))
            .order(egui::Order::Tooltip)
            .fixed_pos(screen.min)
            .interactable(false)
            .fade_in(false)
            .show(ctx, |ui| {
                ui.set_clip_rect(screen);
                let p = ui.painter();
                let g = widgets::elided(
                    p,
                    &text,
                    font.clone(),
                    t.label,
                    (screen.width() - 120.0).min(560.0),
                );
                let size = vec2(g.size().x + 32.0, 34.0);
                let rect = Rect::from_min_size(
                    pos2(
                        screen.center().x - size.x * 0.5,
                        screen.bottom() - 22.0 - size.y + (1.0 - a) * 16.0,
                    ),
                    size,
                );
                let fade = a.clamp(0.0, 1.0);
                self.env
                    .material(p, rect, size.y * 0.5, Material::Regular, fade, 0.0);
                let color = if error { t.red } else { t.label };
                p.galley(
                    pos2(rect.left() + 16.0, rect.center().y - g.size().y * 0.5),
                    g,
                    color.gamma_multiply(fade),
                );
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_title_sits_in_the_middle_and_keeps_clear_of_the_window_buttons() {
        let bar = Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 32.0));
        // A short title is centred.
        assert_eq!(title_left(bar, 100.0), 450.0);
        // The widest that fits is as far from the right edge as from the left.
        assert_eq!(title_room(bar), 1000.0 - 2.0 * TITLE_LEFT);
        assert_eq!(title_left(bar, title_room(bar)), TITLE_LEFT);
        // Anything wider is held at the buttons, never under them.
        assert_eq!(title_left(bar, 5000.0), TITLE_LEFT);

        // The bar need not start at the window's corner.
        let moved = Rect::from_min_size(pos2(40.0, 0.0), vec2(600.0, 32.0));
        assert_eq!(title_left(moved, 200.0), 240.0);
        assert_eq!(title_left(moved, 5000.0), 40.0 + TITLE_LEFT);

        // A bar too narrow for anything leaves no room, not negative room.
        let narrow = Rect::from_min_size(pos2(0.0, 0.0), vec2(100.0, 32.0));
        assert_eq!(title_room(narrow), 0.0);
    }
}
