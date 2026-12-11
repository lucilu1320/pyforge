//! The reading view: Markdown drawn as a formatted page, and other prose as
//! wrapped text, instead of source in the editor.

use std::path::{Path, PathBuf};

use egui::text::{LayoutJob, TextFormat};
use egui::{
    Align, Align2, FontId, Layout, OpenUrl, OutputCommand, Rect, RichText, Sense, Stroke,
    TextStyle, Ui, pos2, vec2,
};
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};

use crate::editor::Buffer;
use crate::fonts;
use crate::kind::{Kind, is_markdown};
use crate::lexer;
use crate::pictures::DocPictures;
use crate::theme::Theme;
use crate::widgets::{self, Env, icon};

/// The widest a line of prose is allowed to run, for comfortable reading.
const COLUMN: f32 = 760.0;
/// The least room left on either side of the text.
const MARGIN: f32 = 28.0;
/// A comfortable reading speed, for the "min read" estimate.
const WORDS_PER_MINUTE: usize = 220;
/// Corner radius of code blocks and other boxed parts of a page.
const BLOCK_RADIUS: f32 = 8.0;

/// What clicking a link in a document does.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Link {
    /// A web or mail address, handed to the system's browser or mail app.
    Web(String),
    /// A file beside the document, opened in PyForge.
    File(PathBuf),
    /// Nothing. A document is not allowed to start other programs, so any
    /// other kind of address is ignored, as is a link to a missing file.
    Ignored,
}

/// Decides what a link in a document at `folder` leads to.
pub fn link_target(url: &str, folder: Option<&Path>) -> Link {
    let lower = url.to_ascii_lowercase();
    if ["https://", "http://", "mailto:"]
        .iter()
        .any(|scheme| lower.starts_with(scheme))
    {
        return Link::Web(url.to_string());
    }
    if url.is_empty() || url.starts_with('#') || has_scheme(url) {
        return Link::Ignored;
    }
    let Some(folder) = folder else {
        return Link::Ignored;
    };
    let path = url.split(['#', '?']).next().unwrap_or_default();
    let path = folder.join(percent_decoded(path));
    if path.is_file() {
        Link::File(path)
    } else {
        Link::Ignored
    }
}

/// Whether an address starts with a scheme such as `file:` or `vscode:`.
fn has_scheme(url: &str) -> bool {
    let Some((scheme, _)) = url.split_once(':') else {
        return false;
    };
    let mut chars = scheme.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
}

/// Turns `%20` and the like back into the characters they stand for.
pub fn percent_decoded(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes
            .get(i + 1..i + 3)
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match (bytes[i], hex) {
            (b'%', Some(byte)) => {
                out.push(byte);
                i += 3;
            }
            (byte, _) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The line under a document's name: what it is and how long.
pub fn summary(text: &str, markdown: bool) -> String {
    let what = if markdown { "Markdown" } else { "Plain text" };
    let words = text.split_whitespace().count();
    if words == 0 {
        return format!("{what}  ·  Empty");
    }
    let counted = |n: usize, one: &str| {
        let s = if n == 1 { "" } else { "s" };
        format!("{} {one}{s}", grouped(n))
    };
    if markdown {
        let minutes = words.div_ceil(WORDS_PER_MINUTE);
        format!(
            "{what}  ·  {}  ·  {minutes} min read",
            counted(words, "word")
        )
    } else {
        let lines = text.lines().count();
        format!(
            "{what}  ·  {}  ·  {}",
            counted(lines, "line"),
            counted(words, "word")
        )
    }
}

/// Writes a count with commas between the thousands: 4400 as "4,400".
fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// A block of Python inside a document, in the editor's own colours, so that
/// code reads the same wherever it appears.
fn python_block(ui: &mut Ui, t: &Theme, font: &FontId, code: &str) {
    let code = code.trim_end_matches('\n');
    let mut job = LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    for span in lexer::lex(code) {
        job.append(
            &code[span.start..span.end],
            0.0,
            TextFormat {
                font_id: font.clone(),
                color: t.syntax(span.tok),
                line_height: Some((font.size * 1.5).round()),
                ..Default::default()
            },
        );
    }
    egui::Frame::NONE
        .fill(t.bg2)
        .stroke(Stroke::new(1.0_f32, t.separator))
        .corner_radius(BLOCK_RADIUS)
        .inner_margin(egui::Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            // A long line scrolls sideways inside the block; it does not
            // wrap, because wrapped Python changes its meaning to the eye.
            egui::ScrollArea::horizontal()
                .id_salt(ui.next_auto_id())
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.add(egui::Label::new(job).wrap_mode(egui::TextWrapMode::Extend));
                });
        });
}

/// What drawing a document needs from the app besides the document itself.
pub struct Page<'a> {
    /// What the Markdown renderer keeps between frames.
    pub cache: &'a mut CommonMarkCache,
    /// Loads the document's pictures, from its own folder only.
    pub pictures: &'a DocPictures,
}

/// Draws a prose file to be read. Returns a file the reader asked to open by
/// clicking a link to it.
pub fn show(
    ui: &mut Ui,
    env: &Env,
    buf: &Buffer,
    rect: Rect,
    top_inset: f32,
    font_size: f32,
    page: Page<'_>,
) -> Option<PathBuf> {
    let Page { cache, pictures } = page;
    let t = env.theme;
    let folder = buf.path.as_deref().and_then(Path::parent);
    let markdown = is_markdown(&buf.title);
    let column = (rect.width() - MARGIN * 2.0).clamp(120.0, COLUMN);
    let side = ((rect.width() - column) * 0.5).max(MARGIN);

    let mut child = widgets::child(ui, rect, Layout::top_down(Align::Min), ("reader", buf.id));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    egui::ScrollArea::vertical()
        .id_salt(buf.id.with("reading"))
        .auto_shrink([false, false])
        .show(&mut child, |ui| {
            // Like code, prose scrolls up beneath the toolbar.
            ui.add_space(top_inset + 14.0);
            ui.horizontal_top(|ui| {
                ui.add_space(side);
                ui.vertical(|ui| {
                    ui.set_width(column);

                    // What is being read, and how long it is.
                    let (head, _) = ui.allocate_exact_size(vec2(column, 50.0), Sense::hover());
                    let p = ui.painter();
                    let kind = Kind::of(&buf.title, false);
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
                        &buf.title,
                        fonts::strong(14.0),
                        t.label,
                    );
                    widgets::text(
                        p,
                        pos2(head.left() + 19.0, head.top() + 33.0),
                        Align2::LEFT_CENTER,
                        &summary(&buf.text, markdown),
                        fonts::ui(12.0),
                        t.label3,
                    );
                    p.line_segment(
                        [head.left_bottom(), head.right_bottom()],
                        Stroke::new(1.0_f32, t.separator),
                    );
                    ui.add_space(20.0);

                    let mono = fonts::mono(font_size);
                    let style = ui.style_mut();
                    style
                        .text_styles
                        .insert(TextStyle::Body, fonts::ui(font_size + 1.5));
                    style.text_styles.insert(TextStyle::Monospace, mono.clone());
                    style
                        .text_styles
                        .insert(TextStyle::Heading, fonts::strong(font_size + 10.0));
                    // The app's theme forces one text colour. A page needs
                    // links and bold text to differ, so lift that here. The
                    // library marks bold by colour, not weight, so body text
                    // sits a step below full strength and bold text and
                    // headings take the full colour.
                    style.visuals.override_text_color = None;
                    style.visuals.widgets.noninteractive.fg_stroke.color =
                        widgets::lerp_color(t.label2, t.label, 0.6);
                    style.visuals.widgets.active.fg_stroke.color = t.label;
                    style.visuals.hyperlink_color = t.accent;
                    // Code, in a line or in a block, sits on the same raised
                    // surface as the output pane.
                    style.visuals.code.bg_color = t.fill2;
                    style.visuals.code.text_color = Some(t.kw);
                    style.visuals.extreme_bg_color = t.bg2;
                    style.visuals.widgets.noninteractive.bg_stroke =
                        Stroke::new(1.0_f32, t.separator);
                    style.visuals.widgets.noninteractive.corner_radius = BLOCK_RADIUS.into();

                    if markdown {
                        // The renderer keeps this for as long as it likes,
                        // so it owns its own copies of the theme and font.
                        let (theme, font) = (t, mono.clone());
                        let python = move |ui: &mut Ui, code: String| {
                            python_block(ui, &theme, &font, &code);
                        };
                        let mut viewer = CommonMarkViewer::new()
                            .render_codeblock_fn("python", Some(&python))
                            .render_codeblock_fn("py", Some(&python));
                        // Pictures go through PyForge's own loader, which
                        // only reads files inside the document's folder.
                        if let Some(scheme) = folder.and_then(|f| pictures.scheme_for(f)) {
                            viewer = viewer.default_implicit_uri_scheme(scheme);
                        }
                        viewer.show(ui, cache, &buf.text);
                    } else {
                        // Plain text lines things up with spaces, so it keeps
                        // a fixed-width face; long lines wrap to the column.
                        let text = RichText::new(buf.text.as_str())
                            .font(mono.clone())
                            .line_height(Some((mono.size * 1.6).round()));
                        ui.add(egui::Label::new(text).wrap());
                    }
                });
            });
            ui.add_space(96.0);
        });

    // A clicked link asks egui to open its address. Take that request back
    // and decide here what a document may do.
    let mut asked: Vec<String> = Vec::new();
    ui.ctx().output_mut(|o| {
        o.commands.retain(|c| match c {
            OutputCommand::OpenUrl(open) => {
                asked.push(open.url.clone());
                false
            }
            _ => true,
        });
    });
    let mut open_file = None;
    for url in asked {
        match link_target(&url, folder) {
            Link::Web(url) => ui.ctx().open_url(OpenUrl::new_tab(url)),
            Link::File(path) => open_file = Some(path),
            Link::Ignored => {}
        }
    }
    open_file
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder_with(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pyforge-reader-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("docs")).unwrap();
        std::fs::write(dir.join(name), "x").unwrap();
        dir
    }

    #[test]
    fn the_summary_says_what_a_document_is_and_how_long() {
        let words = |n: usize| vec!["word"; n].join(" ");
        assert_eq!(
            summary("# Title\n\nThree more words.", true),
            "Markdown  ·  5 words  ·  1 min read"
        );
        assert_eq!(
            summary(&words(221), true),
            "Markdown  ·  221 words  ·  2 min read"
        );
        assert_eq!(
            summary(&words(4400), true),
            "Markdown  ·  4,400 words  ·  20 min read"
        );
        assert_eq!(
            summary("one\ntwo words\n", false),
            "Plain text  ·  2 lines  ·  3 words"
        );
        assert_eq!(summary("one", false), "Plain text  ·  1 line  ·  1 word");
        assert_eq!(summary("", false), "Plain text  ·  Empty");
        assert_eq!(summary("", true), "Markdown  ·  Empty");
    }

    #[test]
    fn web_and_mail_links_go_to_the_system() {
        for url in [
            "https://example.org/a?b=c#d",
            "http://example.org",
            "mailto:someone@example.org",
        ] {
            assert_eq!(link_target(url, None), Link::Web(url.to_string()), "{url}");
        }
    }

    #[test]
    fn a_document_cannot_start_other_programs() {
        let dir = folder_with("notes.md");
        for url in [
            "file:///Applications/Calculator.app",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "x-apple.systempreferences:com.apple.preference",
            "vscode://file/tmp/x",
            "HTTPS-evil:thing",
            "#heading",
            "",
        ] {
            assert_eq!(link_target(url, Some(&dir)), Link::Ignored, "{url}");
        }
    }

    #[test]
    fn a_link_to_a_file_beside_the_document_opens_it() {
        let dir = folder_with("notes.md");
        std::fs::write(dir.join("docs").join("my guide.md"), "x").unwrap();

        assert_eq!(
            link_target("notes.md", Some(&dir)),
            Link::File(dir.join("notes.md"))
        );
        assert_eq!(
            link_target("./notes.md#part-two", Some(&dir)),
            Link::File(dir.join("./notes.md"))
        );
        assert_eq!(
            link_target("docs/my%20guide.md", Some(&dir)),
            Link::File(dir.join("docs/my guide.md"))
        );
        // Missing files, folders, and a document that has no folder yet.
        assert_eq!(link_target("missing.md", Some(&dir)), Link::Ignored);
        assert_eq!(link_target("docs", Some(&dir)), Link::Ignored);
        assert_eq!(link_target("notes.md", None), Link::Ignored);
    }
}
