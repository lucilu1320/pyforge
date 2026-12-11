//! The control vocabulary: materials, capsule buttons, icon buttons, fields,
//! rows, sheets and popovers. Everything is positioned by explicit rectangles
//! so radii and insets can be kept concentric by construction.

use std::hash::Hash;
use std::sync::Arc;

use egui::{
    Align, Align2, Color32, Context, CornerRadius, FontId, Galley, Id, Layout, Order, Painter,
    Pos2, Rect, Response, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2,
};

use crate::fonts;
use crate::glass::{self, Glass};
use crate::kind::Kind;
use crate::motion;
use crate::theme::Theme;

/// Height of every bar-level control, and the capsule radius that follows.
pub const BAR_H: f32 = 36.0;
/// Outer margin between floating glass and the window edge.
pub const EDGE: f32 = 8.0;
/// Height of the strip at the top of the window that holds the window buttons,
/// the icon and the title. Only macOS has one: its title bar is made
/// see-through and the app draws the contents (see `App::title_bar`). 32 pt is
/// the height of that bar, so the contents sit level with the buttons.
/// Elsewhere the system draws the whole title bar and the strip is empty.
pub const TITLE_H: f32 = if cfg!(target_os = "macos") { 32.0 } else { 0.0 };

#[derive(Clone, Copy)]
pub enum Material {
    /// Sidebars, popovers: text-heavy surfaces.
    Regular,
    /// Toolbar capsules and buttons.
    Control,
    /// Modal sheets: thicker, to hold attention.
    Sheet,
    /// Prominent, tinted action.
    Tinted(Color32),
}

pub struct Env {
    pub theme: Theme,
    pub glass: Glass,
    pub reduce_transparency: bool,
}

impl Env {
    pub fn glass_on(&self) -> bool {
        self.glass.available() && !self.reduce_transparency
    }

    /// Paints a glass (or fallback) surface. `energy` is 0..1 hover/press
    /// excitement: the surface brightens around the pointer.
    pub fn material(
        &self,
        p: &Painter,
        rect: Rect,
        radius: f32,
        m: Material,
        opacity: f32,
        energy: f32,
    ) {
        let t = &self.theme;
        if opacity <= 0.003 || !rect.is_positive() {
            return;
        }
        let radius = radius.min(rect.height() * 0.5).min(rect.width() * 0.5);
        if self.glass_on() {
            let (tint, strength, sat, rim, shadow, blur) = match m {
                Material::Regular => (
                    t.glass_tint,
                    t.glass_regular,
                    1.7,
                    t.glass_rim,
                    t.glass_shadow,
                    14.0,
                ),
                Material::Control => (
                    t.glass_tint,
                    t.glass_control,
                    1.7,
                    t.glass_rim,
                    t.glass_shadow * 0.8,
                    11.0,
                ),
                Material::Sheet => (
                    t.glass_tint,
                    t.glass_sheet,
                    1.5,
                    t.glass_rim,
                    t.glass_shadow * 1.5,
                    18.0,
                ),
                Material::Tinted(c) => (
                    [
                        c.r() as f32 / 255.0,
                        c.g() as f32 / 255.0,
                        c.b() as f32 / 255.0,
                    ],
                    0.86,
                    1.4,
                    t.glass_rim * 1.15,
                    t.glass_shadow * 0.85,
                    11.0,
                ),
            };
            let pointer = p
                .ctx()
                .pointer_latest_pos()
                .unwrap_or(pos2(-9999.0, -9999.0));
            self.glass.draw(
                p,
                glass::Params {
                    rect,
                    radius,
                    tint: [tint[0], tint[1], tint[2], strength],
                    sat,
                    rim,
                    shadow,
                    refract: (radius * 0.75).clamp(4.0, 14.0),
                    blur,
                    opacity,
                    glow: energy,
                    pointer,
                    outline: t.glass_outline,
                    edge: false,
                },
            );
        } else {
            let fill = match m {
                Material::Tinted(c) => c,
                _ => t.glass_solid,
            };
            glass::solid(
                p,
                rect,
                radius,
                fill.gamma_multiply(opacity),
                t.glass_edge.gamma_multiply(opacity),
                t.glass_shadow * 0.7 * opacity,
            );
        }
    }

    /// Scroll edge effect: content dissolves into the background as it slides
    /// under the floating toolbar, instead of meeting a divider line.
    pub fn scroll_edge(&self, p: &Painter, rect: Rect) {
        let t = &self.theme;
        let bg = t.bg;
        if self.glass_on() {
            self.glass.draw(
                p,
                glass::Params {
                    rect,
                    radius: 0.0,
                    tint: [
                        bg.r() as f32 / 255.0,
                        bg.g() as f32 / 255.0,
                        bg.b() as f32 / 255.0,
                        0.58,
                    ],
                    sat: 1.0,
                    rim: 0.0,
                    shadow: 0.0,
                    refract: 0.0,
                    blur: 9.0,
                    opacity: 1.0,
                    glow: 0.0,
                    pointer: Pos2::ZERO,
                    outline: 0.0,
                    edge: true,
                },
            );
        } else {
            // Plain vertical fade.
            let mut mesh = egui::Mesh::default();
            let top = bg;
            let bottom = Color32::TRANSPARENT;
            let mid = rect.top() + rect.height() * 0.55;
            mesh.colored_vertex(rect.left_top(), top);
            mesh.colored_vertex(rect.right_top(), top);
            mesh.colored_vertex(pos2(rect.left(), mid), bg.gamma_multiply(0.85));
            mesh.colored_vertex(pos2(rect.right(), mid), bg.gamma_multiply(0.85));
            mesh.colored_vertex(rect.left_bottom(), bottom);
            mesh.colored_vertex(rect.right_bottom(), bottom);
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(1, 2, 3);
            mesh.add_triangle(2, 3, 4);
            mesh.add_triangle(3, 4, 5);
            p.add(Shape::mesh(mesh));
        }
    }
}

/// A child `Ui` pinned to `rect`. All layout in this app is by explicit
/// rectangle, so this is the one place child regions are created.
pub fn child(ui: &mut Ui, rect: Rect, layout: Layout, salt: impl Hash + std::fmt::Debug) -> Ui {
    ui.new_child(
        egui::UiBuilder::new()
            .id_salt(salt)
            .max_rect(rect)
            .layout(layout),
    )
}

// ---------------------------------------------------------------- text ----

pub fn text(p: &Painter, pos: Pos2, align: Align2, s: &str, font: FontId, color: Color32) -> Rect {
    p.text(pos, align, s, font, color)
}

/// Single-line galley, truncated with an ellipsis at `max_w`.
pub fn elided(p: &Painter, s: &str, font: FontId, color: Color32, max_w: f32) -> Arc<Galley> {
    let mut job = egui::text::LayoutJob::single_section(
        s.to_owned(),
        egui::TextFormat {
            font_id: font,
            color,
            ..Default::default()
        },
    );
    job.wrap = egui::text::TextWrapping {
        max_width: max_w.max(8.0),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    p.layout_job(job)
}

/// Draws an elided line vertically centred on `left_center`.
pub fn label(
    p: &Painter,
    left_center: Pos2,
    s: &str,
    font: FontId,
    color: Color32,
    max_w: f32,
) -> f32 {
    let g = elided(p, s, font, color, max_w);
    let w = g.size().x;
    p.galley(
        pos2(left_center.x, left_center.y - g.size().y * 0.5),
        g,
        color,
    );
    w
}

pub fn text_width(p: &Painter, s: &str, font: FontId) -> f32 {
    p.layout_no_wrap(s.to_owned(), font, Color32::WHITE)
        .size()
        .x
}

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(
        l(a.r(), b.r()),
        l(a.g(), b.g()),
        l(a.b(), b.b()),
        l(a.a(), b.a()),
    )
}

// --------------------------------------------------------------- icons ----

pub mod icon {
    use super::*;

    fn s(c: Color32) -> Stroke {
        Stroke::new(1.5_f32, c)
    }

    /// Chevron rotating from right (t = 0) to down (t = 1).
    pub fn chevron(p: &Painter, c: Pos2, t: f32, color: Color32) {
        let a = t * std::f32::consts::FRAC_PI_2;
        let rot = |v: Vec2| vec2(v.x * a.cos() - v.y * a.sin(), v.x * a.sin() + v.y * a.cos());
        let pts: Vec<Pos2> = [vec2(-1.6, -3.6), vec2(2.0, 0.0), vec2(-1.6, 3.6)]
            .iter()
            .map(|v| c + rot(*v))
            .collect();
        p.add(Shape::line(pts, Stroke::new(1.6_f32, color)));
    }

    pub fn close(p: &Painter, c: Pos2, color: Color32) {
        let r = 3.4;
        p.line_segment([c + vec2(-r, -r), c + vec2(r, r)], s(color));
        p.line_segment([c + vec2(r, -r), c + vec2(-r, r)], s(color));
    }

    pub fn play(p: &Painter, c: Pos2, color: Color32) {
        p.add(Shape::convex_polygon(
            vec![
                c + vec2(-3.4, -4.8),
                c + vec2(4.8, 0.0),
                c + vec2(-3.4, 4.8),
            ],
            color,
            Stroke::new(1.0_f32, color),
        ));
    }

    pub fn stop(p: &Painter, c: Pos2, color: Color32) {
        p.rect_filled(
            Rect::from_center_size(c, vec2(9.0, 9.0)),
            CornerRadius::from(2.0),
            color,
        );
    }

    pub fn sidebar(p: &Painter, c: Pos2, color: Color32) {
        let r = Rect::from_center_size(c, vec2(17.0, 13.0));
        p.rect_stroke(r, 3.5, s(color), egui::StrokeKind::Middle);
        p.line_segment(
            [
                pos2(r.left() + 6.0, r.top() + 1.0),
                pos2(r.left() + 6.0, r.bottom() - 1.0),
            ],
            s(color),
        );
    }

    pub fn search(p: &Painter, c: Pos2, color: Color32) {
        p.circle_stroke(c + vec2(-1.3, -1.3), 4.3, s(color));
        p.line_segment(
            [c + vec2(1.9, 1.9), c + vec2(5.4, 5.4)],
            Stroke::new(1.7_f32, color),
        );
    }

    pub fn plus(p: &Painter, c: Pos2, color: Color32) {
        p.line_segment([c + vec2(-5.0, 0.0), c + vec2(5.0, 0.0)], s(color));
        p.line_segment([c + vec2(0.0, -5.0), c + vec2(0.0, 5.0)], s(color));
    }

    pub fn ellipsis(p: &Painter, c: Pos2, color: Color32) {
        for dx in [-5.0, 0.0, 5.0] {
            p.circle_filled(c + vec2(dx, 0.0), 1.5, color);
        }
    }

    /// A folder: solid when closed, hollow when its contents are showing.
    pub fn folder(p: &Painter, c: Pos2, open: bool, color: Color32) {
        let body = Rect::from_center_size(c + vec2(0.0, 1.0), vec2(13.0, 9.0));
        let tab = Rect::from_min_size(pos2(body.left(), body.top() - 2.0), vec2(6.0, 4.0));
        p.rect_filled(tab, CornerRadius::from(1.5), color);
        if open {
            p.rect_filled(body, CornerRadius::from(2.0), color.gamma_multiply(0.28));
            p.rect_stroke(
                body.shrink(0.6),
                2.0,
                Stroke::new(1.2_f32, color),
                egui::StrokeKind::Middle,
            );
        } else {
            p.rect_filled(body, CornerRadius::from(2.0), color);
        }
    }

    /// A page, marked by what the file is: solid for Python, lines for prose,
    /// a dot for settings, angle brackets for other code, plain otherwise.
    pub fn file(p: &Painter, c: Pos2, kind: Kind, color: Color32) {
        let page = Rect::from_center_size(c, vec2(9.5, 12.0));
        let line = Stroke::new(1.1_f32, color);
        if kind == Kind::Python {
            p.rect_filled(page, CornerRadius::from(2.0), color);
            return;
        }
        p.rect_filled(page, CornerRadius::from(2.0), color.gamma_multiply(0.16));
        p.rect_stroke(page.shrink(0.55), 2.0, line, egui::StrokeKind::Middle);
        match kind {
            Kind::Doc => {
                for dy in [-1.6, 1.6] {
                    p.line_segment([c + vec2(-2.2, dy), c + vec2(2.2, dy)], line);
                }
            }
            Kind::Config => {
                p.circle_filled(c, 1.6, color);
            }
            Kind::Code => {
                p.add(Shape::line(
                    vec![
                        c + vec2(-0.6, -2.2),
                        c + vec2(-2.6, 0.0),
                        c + vec2(-0.6, 2.2),
                    ],
                    line,
                ));
                p.add(Shape::line(
                    vec![c + vec2(0.6, -2.2), c + vec2(2.6, 0.0), c + vec2(0.6, 2.2)],
                    line,
                ));
            }
            Kind::Folder | Kind::Python | Kind::Other => {}
        }
    }

    /// Command key-like glyph for the palette: a prompt chevron and a line.
    pub fn command(p: &Painter, c: Pos2, color: Color32) {
        p.add(Shape::line(
            vec![
                c + vec2(-6.0, -4.0),
                c + vec2(-1.5, 0.0),
                c + vec2(-6.0, 4.0),
            ],
            s(color),
        ));
        p.line_segment([c + vec2(0.5, 4.5), c + vec2(6.5, 4.5)], s(color));
    }

    pub fn arrow(p: &Painter, c: Pos2, up: bool, color: Color32) {
        let d = if up { -1.0 } else { 1.0 };
        p.add(Shape::line(
            vec![
                c + vec2(-3.8, -1.8 * d),
                c + vec2(0.0, 2.2 * d),
                c + vec2(3.8, -1.8 * d),
            ],
            Stroke::new(1.6_f32, color),
        ));
    }

    pub fn check(p: &Painter, c: Pos2, color: Color32) {
        p.add(Shape::line(
            vec![
                c + vec2(-4.0, 0.2),
                c + vec2(-1.2, 3.0),
                c + vec2(4.2, -3.4),
            ],
            Stroke::new(1.7_f32, color),
        ));
    }

    pub fn clear(p: &Painter, c: Pos2, color: Color32) {
        p.circle_stroke(c, 5.6, s(color));
        p.line_segment([c + vec2(-3.9, 3.9), c + vec2(3.9, -3.9)], s(color));
    }
}

// ------------------------------------------------------------- controls ----

/// Icon button that lives inside a glass capsule: no background of its own,
/// just a concentric highlight pill on hover and a slight squeeze on press.
pub fn icon_btn(
    ui: &Ui,
    env: &Env,
    rect: Rect,
    salt: impl Hash + std::fmt::Debug,
    tip: &str,
    on: bool,
    draw: impl FnOnce(&Painter, Pos2, Color32),
) -> Response {
    let t = &env.theme;
    let id = ui.scope_id().with(salt);
    let resp = ui.interact(rect, id, Sense::click());
    let down = resp.is_pointer_button_down_on();
    let h = motion::presence(ui.ctx(), id.with("h"), resp.hovered() || on);
    let press = motion::presence(ui.ctx(), id.with("p"), down);
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if h > 0.01 {
            let pill = rect.shrink(press * 1.5);
            let fill = if down { t.fill } else { t.fill2 };
            p.rect_filled(
                pill,
                CornerRadius::from(pill.height() * 0.5),
                fill.gamma_multiply(h),
            );
        }
        let color = if on {
            t.accent
        } else {
            lerp_color(t.label2, t.label, h)
        };
        draw(p, rect.center(), color);
    }
    if tip.is_empty() {
        resp
    } else {
        resp.on_hover_text(tip)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Btn {
    Glass,
    Prominent,
    Destructive,
}

/// Capsule push button with a text label.
pub fn push_button(
    ui: &Ui,
    env: &Env,
    rect: Rect,
    salt: impl Hash + std::fmt::Debug,
    text_: &str,
    kind: Btn,
    opacity: f32,
) -> Response {
    let t = &env.theme;
    let id = ui.scope_id().with(salt);
    let resp = ui.interact(rect, id, Sense::click());
    let down = resp.is_pointer_button_down_on();
    let h = motion::presence(ui.ctx(), id.with("h"), resp.hovered());
    let press = motion::presence(ui.ctx(), id.with("p"), down);
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let r = rect.shrink(press * 1.0);
        let mat = match kind {
            Btn::Prominent => Material::Tinted(t.accent),
            _ => Material::Control,
        };
        env.material(p, r, r.height() * 0.5, mat, opacity, h);
        if h > 0.01 {
            p.rect_filled(
                r,
                CornerRadius::from(r.height() * 0.5),
                t.fill3.gamma_multiply(h * opacity),
            );
        }
        let (font, color) = match kind {
            Btn::Prominent => (fonts::strong(13.0), t.on_accent),
            Btn::Destructive => (fonts::ui(13.0), t.red),
            Btn::Glass => (fonts::ui(13.0), t.label),
        };
        text(
            p,
            r.center(),
            Align2::CENTER_CENTER,
            text_,
            font,
            color.gamma_multiply(opacity),
        );
    }
    resp
}

/// Rounded text field with a system-style focus ring.
pub fn field(
    ui: &mut Ui,
    env: &Env,
    rect: Rect,
    id: Id,
    value: &mut String,
    hint: &str,
    font: FontId,
) -> Response {
    let t = &env.theme;
    let focused = ui.memory(|m| m.has_focus(id));
    let ring = motion::presence(ui.ctx(), id.with("ring"), focused);
    let radius = (rect.height() * 0.5).min(8.0);
    ui.painter()
        .rect_filled(rect, CornerRadius::from(radius), t.fill2);
    if ring > 0.01 {
        ui.painter().rect_stroke(
            rect.expand(1.0),
            radius + 1.0,
            Stroke::new(2.5_f32, t.accent.gamma_multiply(0.55 * ring)),
            egui::StrokeKind::Outside,
        );
    }
    let inner = rect.shrink2(vec2(9.0, 0.0));
    let mut child = child(
        ui,
        inner,
        Layout::left_to_right(Align::Center),
        ("field", id),
    );
    child.set_clip_rect(inner.intersect(ui.clip_rect()));
    child.add(
        egui::TextEdit::singleline(value)
            .id(id)
            .frame(egui::Frame::NONE)
            .font(font)
            .margin(egui::Margin::ZERO)
            .align(egui::Align2::LEFT_CENTER)
            .hint_text(egui::RichText::new(hint).color(t.label3))
            .desired_width(inner.width()),
    )
}

/// List row background with hover / selected states. Radius is supplied by
/// the caller so it can be concentric with the row's container.
pub fn row(
    ui: &Ui,
    env: &Env,
    rect: Rect,
    salt: impl Hash + std::fmt::Debug,
    radius: f32,
    selected: bool,
    sense: Sense,
) -> Response {
    let t = &env.theme;
    let id = ui.scope_id().with(salt);
    let resp = ui.interact(rect, id, sense);
    if ui.is_rect_visible(rect) {
        let h = motion::presence(ui.ctx(), id.with("h"), resp.hovered());
        if selected {
            ui.painter()
                .rect_filled(rect, CornerRadius::from(radius), t.fill);
        } else if h > 0.01 {
            ui.painter()
                .rect_filled(rect, CornerRadius::from(radius), t.fill3.gamma_multiply(h));
        }
    }
    resp
}

pub fn separator(p: &Painter, env: &Env, left: Pos2, width: f32) {
    p.line_segment(
        [left, left + vec2(width, 0.0)],
        Stroke::new(1.0_f32, env.theme.separator),
    );
}

// ------------------------------------------------------------- overlays ----

/// A modal sheet: dimming layer plus a glass panel that drops in from just
/// above its resting position. Returns the closure result and whether the
/// dimming layer was clicked.
pub fn sheet<R>(
    ctx: &Context,
    env: &Env,
    id: &str,
    size: Vec2,
    top: f32,
    add: impl FnOnce(&mut Ui, Rect, f32) -> R,
) -> (R, bool) {
    let screen = ctx.content_rect();
    let pid = Id::unique((id, "presence"));
    motion::prime(ctx, pid, 0.0);
    let p = motion::spring(ctx, pid, 1.0, motion::FLUID).clamp(0.0, 1.05);
    let fade = p.clamp(0.0, 1.0);

    let mut dismissed = false;
    egui::Area::new(Id::unique((id, "scrim")))
        .order(Order::Middle)
        .fixed_pos(screen.min)
        .fade_in(false)
        .show(ctx, |ui| {
            let resp = ui.allocate_rect(screen, Sense::click());
            ui.painter().rect_filled(
                screen,
                CornerRadius::ZERO,
                env.theme.scrim.gamma_multiply(fade),
            );
            if resp.clicked() {
                dismissed = true;
            }
        });

    let size = vec2(
        size.x.min(screen.width() - 32.0),
        size.y.min(screen.height() - TITLE_H - top - 24.0),
    );
    let pos = pos2(
        screen.center().x - size.x * 0.5,
        screen.top() + TITLE_H + top - (1.0 - p) * 14.0,
    );
    let rect = Rect::from_min_size(pos, size);
    let out = egui::Area::new(Id::unique((id, "sheet")))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .fade_in(false)
        .show(ctx, |ui| {
            ui.set_clip_rect(screen);
            ui.allocate_rect(rect, Sense::click());
            env.material(ui.painter(), rect, 20.0, Material::Sheet, fade, 0.0);
            ui.set_opacity(fade);
            let mut child = child(ui, rect, Layout::top_down(Align::Min), "sheet");
            child.set_clip_rect(rect);
            add(&mut child, rect, fade)
        })
        .inner;
    (out, dismissed)
}

/// A popover anchored to a point (menus, context menus). Springs open from
/// its anchor. Returns the result and whether a click landed outside.
pub fn popover<R>(
    ctx: &Context,
    env: &Env,
    id: &str,
    anchor: Pos2,
    align_right: bool,
    size: Vec2,
    add: impl FnOnce(&mut Ui, Rect) -> R,
) -> (R, bool) {
    let screen = ctx.content_rect();
    let pid = Id::unique((id, "presence"));
    motion::prime(ctx, pid, 0.0);
    let p = motion::spring(ctx, pid, 1.0, motion::FLUID);
    let fade = p.clamp(0.0, 1.0);

    let mut x = if align_right {
        anchor.x - size.x
    } else {
        anchor.x
    };
    x = x.clamp(
        screen.left() + EDGE,
        (screen.right() - size.x - EDGE).max(screen.left() + EDGE),
    );
    let mut y = anchor.y;
    if y + size.y > screen.bottom() - EDGE {
        y = (screen.bottom() - EDGE - size.y).max(screen.top() + EDGE);
    }
    // Unfold from the anchor: height grows with the spring.
    let grown = vec2(size.x, size.y * (0.86 + 0.14 * p));
    let rect = Rect::from_min_size(pos2(x, y), grown);
    let full = Rect::from_min_size(pos2(x, y), size);

    let mut outside = false;
    egui::Area::new(Id::unique((id, "catch")))
        .order(Order::Middle)
        .fixed_pos(screen.min)
        .fade_in(false)
        .show(ctx, |ui| {
            let resp = ui.allocate_rect(screen, Sense::click());
            if resp.clicked() || resp.secondary_clicked() {
                outside = true;
            }
        });
    let out = egui::Area::new(Id::unique((id, "pop")))
        .order(Order::Foreground)
        .fixed_pos(rect.min)
        .fade_in(false)
        .show(ctx, |ui| {
            ui.set_clip_rect(screen);
            ui.allocate_rect(rect, Sense::click());
            env.material(ui.painter(), rect, 14.0, Material::Regular, fade, 0.0);
            ui.set_opacity(fade);
            let mut child = child(ui, full, Layout::top_down(Align::Min), "pop");
            child.set_clip_rect(rect);
            add(&mut child, full)
        })
        .inner;
    (out, outside)
}
