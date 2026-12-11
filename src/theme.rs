//! Colour and material tokens.
//!
//! Two layers, as Apple's guidelines separate them:
//!
//! * the **content layer** (editor, output) uses plain opaque backgrounds and
//!   the semantic label / fill / separator colours;
//! * the **control layer** (toolbar, sidebar, sheets) is Liquid Glass and is
//!   described here only by its tint, rim and shadow strengths.
//!
//! Syntax colours follow Xcode's default light and dark themes.

use egui::{Color32, CornerRadius, Stroke, Vec2};

use crate::kind::Kind;
use crate::lexer::Tok;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Dark,
    Light,
}

impl Mode {
    pub fn flip(self) -> Self {
        match self {
            Mode::Dark => Mode::Light,
            Mode::Light => Mode::Dark,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Dark => "dark",
            Mode::Light => "light",
        }
    }
}

const fn rgb(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, ((v >> 8) & 0xFF) as u8, (v & 0xFF) as u8)
}

/// Premultiplied white/black veil, for fills that must sit on any backdrop.
const fn white(a: u8) -> Color32 {
    Color32::from_rgba_premultiplied(a, a, a, a)
}
const fn black(a: u8) -> Color32 {
    Color32::from_rgba_premultiplied(0, 0, 0, a)
}

#[derive(Clone, Copy)]
pub struct Theme {
    pub mode: Mode,

    // content layer
    pub bg: Color32,
    pub bg2: Color32,
    pub label: Color32,
    pub label2: Color32,
    pub label3: Color32,
    pub label4: Color32,
    pub fill: Color32,
    pub fill2: Color32,
    pub fill3: Color32,
    pub separator: Color32,

    // system colours
    pub accent: Color32,
    pub on_accent: Color32,
    pub red: Color32,
    pub orange: Color32,
    pub green: Color32,
    pub yellow: Color32,
    pub purple: Color32,
    pub teal: Color32,

    // editor
    pub selection: Color32,
    pub current_line: Color32,
    pub guide: Color32,
    pub find_hit: Color32,
    pub find_ring: Color32,
    pub bracket: Color32,

    // glass
    pub glass_tint: [f32; 3],
    pub glass_regular: f32,
    pub glass_control: f32,
    pub glass_sheet: f32,
    pub glass_rim: f32,
    pub glass_shadow: f32,
    pub glass_outline: f32,
    pub glass_solid: Color32,
    pub glass_edge: Color32,
    pub scrim: Color32,

    // syntax (Xcode Default)
    pub kw: Color32,
    pub def: Color32,
    pub cls: Color32,
    pub builtin: Color32,
    pub string: Color32,
    pub number: Color32,
    pub comment: Color32,
    pub attr: Color32,
}

pub const DARK: Theme = Theme {
    mode: Mode::Dark,
    bg: rgb(0x1F1F24),
    bg2: rgb(0x27272D),
    label: rgb(0xE6E6EB),
    label2: rgb(0x9D9DA8),
    label3: rgb(0x6A6A75),
    label4: rgb(0x4B4B54),
    fill: white(38),
    fill2: white(24),
    fill3: white(14),
    separator: white(26),

    accent: rgb(0x0A84FF),
    on_accent: rgb(0xFFFFFF),
    red: rgb(0xFF453A),
    orange: rgb(0xFF9F0A),
    green: rgb(0x30D158),
    yellow: rgb(0xF5C542),
    purple: rgb(0xBF5AF2),
    teal: rgb(0x40C8E0),

    selection: rgb(0x46516A),
    current_line: rgb(0x25262D),
    guide: white(15),
    find_hit: Color32::from_rgba_premultiplied(86, 72, 4, 86),
    find_ring: rgb(0xE2BE1E),
    bracket: white(40),

    glass_tint: [0.165, 0.165, 0.185],
    glass_regular: 0.62,
    glass_control: 0.54,
    glass_sheet: 0.74,
    glass_rim: 0.30,
    glass_shadow: 0.36,
    glass_outline: 0.0,
    glass_solid: rgb(0x2C2C32),
    glass_edge: white(30),
    scrim: black(110),

    kw: rgb(0xFC5FA3),
    def: rgb(0x41A1C0),
    cls: rgb(0x5DD8FF),
    builtin: rgb(0xA167E6),
    string: rgb(0xFC6A5D),
    number: rgb(0xD0BF69),
    comment: rgb(0x6C7986),
    attr: rgb(0xBF8555),
};

pub const LIGHT: Theme = Theme {
    mode: Mode::Light,
    bg: rgb(0xFFFFFF),
    bg2: rgb(0xF5F5F7),
    label: rgb(0x1D1D1F),
    label2: rgb(0x6E6E73),
    label3: rgb(0xA1A1A6),
    label4: rgb(0xC7C7CC),
    fill: black(22),
    fill2: black(14),
    fill3: black(9),
    separator: black(24),

    accent: rgb(0x007AFF),
    on_accent: rgb(0xFFFFFF),
    red: rgb(0xD70015),
    orange: rgb(0xC93400),
    green: rgb(0x248A3D),
    yellow: rgb(0xC98A00),
    purple: rgb(0x8944AB),
    teal: rgb(0x0E7A8D),

    selection: rgb(0xB3D7FF),
    current_line: rgb(0xEEF5FF),
    guide: black(15),
    find_hit: Color32::from_rgba_premultiplied(110, 88, 0, 110),
    find_ring: rgb(0xC59700),
    bracket: black(34),

    glass_tint: [0.945, 0.945, 0.958],
    glass_regular: 0.64,
    glass_control: 0.56,
    glass_sheet: 0.80,
    glass_rim: 0.50,
    glass_shadow: 0.17,
    glass_outline: 0.10,
    glass_solid: rgb(0xF4F4F6),
    glass_edge: black(22),
    scrim: black(56),

    kw: rgb(0x9B2393),
    def: rgb(0x0F68A0),
    cls: rgb(0x0B4F79),
    builtin: rgb(0x6C36A9),
    string: rgb(0xC41A16),
    number: rgb(0x1C00CF),
    comment: rgb(0x5D6C79),
    attr: rgb(0x643820),
};

impl Theme {
    pub fn of(mode: Mode) -> Self {
        match mode {
            Mode::Dark => DARK,
            Mode::Light => LIGHT,
        }
    }

    /// The colour that stands for a kind of file, on its icon in the sidebar
    /// and on its tab. Colour is only ever a second cue: each kind also has
    /// its own icon shape.
    pub fn kind(&self, kind: Kind) -> Color32 {
        match kind {
            Kind::Folder => self.accent,
            Kind::Python => self.yellow,
            Kind::Doc => self.teal,
            Kind::Config => self.purple,
            Kind::Code => self.orange,
            Kind::Other => self.label3,
        }
    }

    pub fn dark(&self) -> bool {
        self.mode == Mode::Dark
    }

    pub fn syntax(&self, t: Tok) -> Color32 {
        match t {
            Tok::Plain | Tok::Operator | Tok::Interp => self.label,
            Tok::Keyword | Tok::SelfArg => self.kw,
            Tok::Soft => self.kw,
            Tok::Builtin => self.builtin,
            Tok::DefName => self.def,
            Tok::ClassName => self.cls,
            Tok::Str => self.string,
            Tok::Escape => self.number,
            Tok::Comment => self.comment,
            Tok::Number => self.number,
            Tok::Decorator => self.attr,
        }
    }

    /// Installs the parts of the theme egui draws itself (text edits,
    /// selection, scroll bars). Everything else is painted by hand.
    pub fn apply(&self, ctx: &egui::Context) {
        ctx.set_theme(if self.dark() {
            egui::Theme::Dark
        } else {
            egui::Theme::Light
        });
        let this = *self;
        ctx.all_styles_mut(move |style| this.style(style));
    }

    fn style(&self, style: &mut egui::Style) {
        let v = &mut style.visuals;

        v.dark_mode = self.dark();
        v.panel_fill = self.bg;
        v.window_fill = self.glass_solid;
        v.extreme_bg_color = Color32::TRANSPARENT;
        v.faint_bg_color = self.fill3;
        v.window_stroke = Stroke::new(1.0_f32, self.glass_edge);
        v.window_corner_radius = CornerRadius::same(14);
        v.menu_corner_radius = CornerRadius::same(10);
        v.selection.bg_fill = self.selection;
        v.selection.stroke = Stroke::new(1.0_f32, self.label);
        v.hyperlink_color = self.accent;
        v.warn_fg_color = self.orange;
        v.error_fg_color = self.red;
        v.override_text_color = Some(self.label);
        v.text_cursor.stroke = Stroke::new(1.5_f32, self.accent);

        for w in [
            &mut v.widgets.noninteractive,
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            w.bg_fill = Color32::TRANSPARENT;
            w.weak_bg_fill = Color32::TRANSPARENT;
            w.bg_stroke = Stroke::NONE;
            w.corner_radius = CornerRadius::same(8);
            w.expansion = 0.0;
        }
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, self.label2);
        v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, self.label2);
        v.widgets.inactive.bg_fill = self.fill2;
        v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, self.label);
        v.widgets.hovered.bg_fill = self.fill;
        v.widgets.active.fg_stroke = Stroke::new(1.0_f32, self.label);
        v.widgets.active.bg_fill = self.fill;

        let s = &mut style.spacing;
        s.item_spacing = Vec2::new(8.0, 6.0);
        s.button_padding = Vec2::new(10.0, 5.0);
        s.interact_size.y = 28.0;
        s.scroll = egui::style::ScrollStyle {
            bar_width: 7.0,
            floating_allocated_width: 0.0,
            bar_inner_margin: 3.0,
            bar_outer_margin: 2.0,
            floating: true,
            dormant_background_opacity: 0.0,
            dormant_handle_opacity: 0.0,
            active_background_opacity: 0.0,
            interact_background_opacity: 0.0,
            // egui's own edge fade paints an opaque colour, which is wrong
            // over glass; the editor has its own scroll edge effect instead.
            fade: egui::style::ScrollFadeStyle {
                strength: 0.0,
                size: 0.0,
            },
            ..Default::default()
        };

        style.animation_time = 0.12;
        style.interaction.selectable_labels = false;
        style.text_styles = [
            (egui::TextStyle::Small, crate::fonts::ui(11.0)),
            (egui::TextStyle::Body, crate::fonts::ui(13.0)),
            (egui::TextStyle::Button, crate::fonts::ui(13.0)),
            (egui::TextStyle::Heading, crate::fonts::strong(17.0)),
            (egui::TextStyle::Monospace, crate::fonts::mono(12.5)),
        ]
        .into();
    }
}
