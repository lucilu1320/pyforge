//! Reading a Word document, to be shown in the reading view. Like a
//! workbook, a document is only ever read in the helper process (see
//! `src/book.rs`), and Stoke shows it without changing it.
//!
//! The helper turns the document into Markdown: headings, bold and italic,
//! lists and tables. Every character of the document's own text that could
//! mean something in Markdown is escaped on the way, so that a document
//! cannot write a link or a picture into what the window draws. The only
//! Markdown in the result is what this file puts there.

use std::path::Path;

use quick_xml::events::{BytesStart, Event};

/// A document's text is read until it comes to this much: several hundred
/// pages. The reading view draws all of a document on every frame, and what
/// that costs grows with the text. Measured, a megabyte of ordinary writing
/// takes about 15 ms a frame, and a megabyte made of nothing but marks that
/// have to be escaped, the worst a file can do, about 230 ms: slow, but the
/// window still answers. At eight megabytes it would not.
pub const MAX_TEXT: usize = 1024 * 1024;

/// What is added when a document is longer than is shown.
const CUT_SHORT: &str = "*Only the first part of this document is shown.*\n";
/// No more of the document's XML than this many pieces is read.
const MAX_EVENTS: u64 = 20_000_000;
/// How deep a list is shown set in.
const MAX_DEPTH: usize = 8;
/// No more columns and rows of a table than this are shown.
const MAX_COLUMNS: usize = 20;
const MAX_ROWS: usize = 2_000;

/// Whether a file with this name is opened as a Word document.
pub fn is_document(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, ending)| ending.eq_ignore_ascii_case("docx"))
}

/// What is said of a file that turns out not to be a readable document.
fn unreadable() -> String {
    "This file is not a Word document that Stoke can read.".to_string()
}

/// Reads a document as Markdown. Only the helper process calls this.
pub fn read_document(path: &Path) -> Result<String, String> {
    read_within(path, MAX_TEXT)
}

/// Reads a document as Markdown of at most `budget` bytes, not counting the
/// line that says it was cut short.
pub fn read_within(path: &Path, budget: usize) -> Result<String, String> {
    let file = crate::files::open_regular(path)
        .map_err(|e| format!("The file could not be opened: {e}."))?;
    // A Word document is a zip file, and its text is in this one part.
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file)).map_err(|_| unreadable())?;
    let part = zip.by_name("word/document.xml").map_err(|_| unreadable())?;
    let mut xml = quick_xml::Reader::from_reader(std::io::BufReader::new(part));

    let mut page = Page {
        budget,
        ..Page::default()
    };
    let mut buf = Vec::new();
    let mut events = 0_u64;
    let mut broken = false;
    loop {
        // The part is read a piece at a time, as it is unpacked, and never
        // held whole: it can be made far larger than the file it is in.
        events += 1;
        let event = match xml.read_event_into(&mut buf) {
            Ok(Event::Eof) => break,
            Ok(event) => event,
            // Broken part of the way through: what was read is shown.
            Err(_) => {
                page.cut = true;
                broken = true;
                break;
            }
        };
        page.take(&event);
        if page.cut || events > MAX_EVENTS {
            page.cut = true;
            break;
        }
        buf.clear();
    }
    if page.out.is_empty() && page.cut {
        // Nothing to show: either the file is not what it says, or its very
        // first paragraph or table is more than is shown of a document.
        return Err(if broken {
            unreadable()
        } else {
            "This document is too large for Stoke to show.".to_string()
        });
    }
    if page.cut || page.dropped {
        if !page.out.is_empty() {
            page.out.push('\n');
        }
        page.out.push_str(CUT_SHORT);
    }
    Ok(page.out)
}

/// A piece of a document's text as Markdown that means only itself: every
/// mark Markdown could read something into is escaped, and anything that
/// would end the line is turned into a space.
///
/// The comma, the full stop and the two quote marks are left as they are.
/// Markdown reads nothing into them, except a full stop after a number at
/// the start of a line, which `not_numbered` sees to. They are most of the
/// punctuation in ordinary writing, and each escape makes one more piece of
/// text for the window to draw.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + text.len() / 8);
    for c in text.chars() {
        if c.is_ascii_punctuation() && !matches!(c, ',' | '.' | '\'' | '"') {
            out.push('\\');
            out.push(c);
        } else if c.is_control() {
            out.push(' ');
        } else {
            out.push(c);
        }
    }
    out
}

/// A line that starts with a number and a full stop would be taken for a
/// numbered item. This escapes that full stop.
fn not_numbered(line: String) -> String {
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 && line[digits..].starts_with('.') {
        format!("{}\\{}", &line[..digits], &line[digits..])
    } else {
        line
    }
}

/// A stretch of text in one style.
struct Run {
    text: String,
    bold: bool,
    italic: bool,
}

/// The document as it is being read: the Markdown so far, and the
/// paragraph, run and table the reader is inside.
#[derive(Default)]
struct Page {
    out: String,
    budget: usize,
    cut: bool,
    /// Whether the last block written was a list item, which the next one
    /// follows without an empty line between.
    after_item: bool,
    /// How far in that item was set.
    last_depth: usize,
    /// Whether rows or columns of a table were left out.
    dropped: bool,
    /// How many elements deep the reader is in what the document used to
    /// say: formatting it had before a change, text that was moved away.
    old: usize,

    in_paragraph: bool,
    /// The level of heading the paragraph's style makes it, if it is one.
    heading: Option<usize>,
    /// How deep in a list the paragraph is, if it is in one.
    item: Option<usize>,
    /// Whether the paragraph's numbering was taken off.
    unlisted: bool,
    runs: Vec<Run>,
    /// How long the paragraph's text is so far.
    said: usize,

    in_run: bool,
    in_run_style: bool,
    in_text: bool,
    bold: bool,
    italic: bool,

    /// How many tables deep the reader is. A table inside a cell is read as
    /// part of that cell's text.
    tables: usize,
    rows: Vec<Vec<String>>,
    row: Vec<String>,
    cell: String,
    /// How long the table's text is so far.
    table_text: usize,
}

/// The value of an element's `w:val`, if it has one.
fn val(element: &BytesStart<'_>) -> Option<String> {
    element
        .attributes()
        .flatten()
        .find(|a| a.key.local_name().as_ref() == "val")
        .map(|a| a.value.to_string())
}

/// Whether a style switch such as `<w:b/>` is on: it is, unless it says not.
fn is_on(element: &BytesStart<'_>) -> bool {
    !matches!(val(element).as_deref(), Some("0" | "false" | "off"))
}

/// The heading level a paragraph style stands for: "Heading2" is 2.
fn heading_of(style: &str) -> Option<usize> {
    let style = style.to_ascii_lowercase().replace(' ', "");
    match style.as_str() {
        "title" => Some(1),
        "subtitle" => Some(2),
        _ => style
            .strip_prefix("heading")
            .and_then(|n| n.parse::<usize>().ok())
            .filter(|n| (1..=6).contains(n)),
    }
}

/// Whether an element holds what the document used to say and no longer
/// does: the formatting a paragraph or run had before it was changed, or
/// text that has been moved to another place.
fn is_old(name: &str) -> bool {
    matches!(name, "pPrChange" | "rPrChange" | "moveFrom")
}

impl Page {
    fn take(&mut self, event: &Event<'_>) {
        match event {
            Event::Start(e) if is_old(e.local_name().as_ref()) => self.old += 1,
            Event::End(e) if is_old(e.local_name().as_ref()) => {
                self.old = self.old.saturating_sub(1);
            }
            _ if self.old > 0 => {}
            Event::Start(e) => self.open(e, false),
            Event::Empty(e) => self.open(e, true),
            Event::End(e) => self.close(e.local_name().as_ref()),
            Event::Text(text) if self.in_text => self.say(text.as_ref()),
            Event::CData(text) if self.in_text => self.say(text.as_ref()),
            // `&amp;` and its like, and characters written by number.
            Event::GeneralRef(named) if self.in_text => {
                if let Ok(Some(c)) = named.resolve_char_ref() {
                    self.say(c.encode_utf8(&mut [0; 4]));
                } else if let Some(text) = quick_xml::escape::resolve_xml_entity(named.as_ref()) {
                    self.say(text);
                }
            }
            _ => {}
        }
    }

    fn open(&mut self, element: &BytesStart<'_>, empty: bool) {
        match element.local_name().as_ref() {
            "p" if !empty => {
                self.in_paragraph = true;
                self.heading = None;
                self.item = None;
                self.unlisted = false;
                self.runs.clear();
                self.said = 0;
            }
            "pStyle" if self.in_paragraph => {
                self.heading = val(element).as_deref().and_then(heading_of);
            }
            "numPr" if self.in_paragraph && !self.unlisted => {
                self.item.get_or_insert(0);
            }
            // Numbering number 0 means the paragraph's numbering is off.
            "numId" if self.in_paragraph && val(element).as_deref() == Some("0") => {
                self.item = None;
                self.unlisted = true;
            }
            "ilvl" if self.in_paragraph && !self.unlisted => {
                let level = val(element).and_then(|v| v.parse::<usize>().ok());
                self.item = Some(level.unwrap_or(0).min(MAX_DEPTH));
            }
            "r" if !empty => {
                self.in_run = true;
                self.bold = false;
                self.italic = false;
            }
            "rPr" if self.in_run && !empty => self.in_run_style = true,
            "b" if self.in_run_style => self.bold = is_on(element),
            "i" if self.in_run_style => self.italic = is_on(element),
            "t" if self.in_run && !empty => self.in_text = true,
            // A tab or a line break inside a paragraph reads as a space.
            "tab" | "br" | "cr" if self.in_run => self.say(" "),
            "tbl" if !empty => {
                self.tables += 1;
                if self.tables == 1 {
                    self.rows.clear();
                    self.table_text = 0;
                }
            }
            "tr" if self.tables == 1 && !empty => self.row.clear(),
            "tc" if self.tables == 1 && !empty => self.cell.clear(),
            _ => {}
        }
    }

    fn close(&mut self, name: &str) {
        match name {
            "t" => self.in_text = false,
            "rPr" => self.in_run_style = false,
            "r" => self.in_run = false,
            "p" => {
                self.in_paragraph = false;
                self.paragraph();
            }
            "tc" if self.tables == 1 => {
                if self.row.len() < MAX_COLUMNS {
                    self.row.push(std::mem::take(&mut self.cell));
                } else {
                    self.dropped = true;
                }
            }
            "tr" if self.tables == 1 => {
                if self.rows.len() < MAX_ROWS {
                    self.rows.push(std::mem::take(&mut self.row));
                } else {
                    self.dropped = true;
                }
            }
            "tbl" => {
                self.tables = self.tables.saturating_sub(1);
                if self.tables == 0 {
                    self.table();
                }
            }
            _ => {}
        }
    }

    /// Adds text to the paragraph, in the style of the run it is in.
    fn say(&mut self, text: &str) {
        match self.runs.last_mut() {
            // Word splits a sentence into runs at will. Runs in one style
            // are one stretch of text.
            Some(last) if last.bold == self.bold && last.italic == self.italic => {
                last.text.push_str(text);
            }
            _ => self.runs.push(Run {
                text: text.to_string(),
                bold: self.bold,
                italic: self.italic,
            }),
        }
        // Text is gathered a paragraph at a time, and a paragraph can be
        // made as long as the file allows.
        self.said += text.len();
        if self.said > self.budget {
            self.cut = true;
        }
    }

    /// The paragraph's text with nothing marked, escaped.
    fn plain(&self) -> String {
        let text: String = self.runs.iter().map(|run| run.text.as_str()).collect();
        escape(text.trim())
    }

    /// The paragraph's text with its bold and italic stretches marked.
    fn marked(&self) -> String {
        // Whether a character, or the end of the line, is something marks
        // can stand against from the outside: anything but a letter or digit.
        let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
        let mut line = String::new();
        for (i, run) in self.runs.iter().enumerate() {
            let mark = match (run.bold, run.italic) {
                (true, true) => "***",
                (true, false) => "**",
                (false, true) => "*",
                (false, false) => "",
            };
            // The marks have to touch the words they hold. White space at
            // either end of the stretch goes outside them.
            let core = run.text.trim();
            let lead = run.text.len() - run.text.trim_start().len();
            let trail = &run.text[lead + core.len()..];
            // Markdown takes marks for marks only where they open on a
            // letter or digit, or follow a space or another mark, and
            // likewise where they close. Where it would show them as stars,
            // the stretch is left plain. Marks hard against the marks of
            // the stretch before are never used: they would run together.
            let before = if lead > 0 {
                Some(' ')
            } else {
                line.chars().last()
            };
            let after = if trail.is_empty() {
                self.runs
                    .get(i + 1)
                    .and_then(|next| next.text.chars().next())
            } else {
                Some(' ')
            };
            let opens = core.starts_with(char::is_alphanumeric) || edge(before);
            let closes = core.ends_with(char::is_alphanumeric) || edge(after);
            let fits = !core.is_empty() && opens && closes && !line.ends_with('*');
            if mark.is_empty() || !fits {
                line.push_str(&escape(&run.text));
                continue;
            }
            line.push_str(&escape(&run.text[..lead]));
            line.push_str(mark);
            line.push_str(&escape(core));
            line.push_str(mark);
            line.push_str(&escape(trail));
        }
        not_numbered(line.trim().to_string())
    }

    /// The paragraph has ended: writes it as a heading, a list item or a
    /// paragraph, or adds it to the table cell it is in.
    fn paragraph(&mut self) {
        if self.tables > 0 {
            let text = self.plain();
            if !text.is_empty() {
                if !self.cell.is_empty() {
                    self.cell.push(' ');
                }
                self.cell.push_str(&text);
            }
            // A table is written when it ends, and until then it is held.
            // One that will not fit is not gathered to its end first.
            self.table_text += text.len() + 3;
            if self.out.len() + self.table_text > self.budget {
                self.cut = true;
            }
            return;
        }
        // An item is set in one step further than the one before it at
        // most, and the first item of a list not at all. Set in by more,
        // Markdown would take it for code, or for more of the item above.
        let depth = self.item.map(|depth| {
            if self.after_item {
                depth.min(self.last_depth + 1)
            } else {
                0
            }
        });
        let (block, item) = match (self.heading, depth) {
            (Some(level), _) => (format!("{} {}", "#".repeat(level), self.plain()), false),
            (None, Some(depth)) => (format!("{}- {}", "  ".repeat(depth), self.marked()), true),
            (None, None) => (self.marked(), false),
        };
        // A paragraph with nothing to read in it is only space on the page.
        let said = if self.heading.is_some() {
            !self.plain().is_empty()
        } else {
            !self.marked().is_empty()
        };
        if said {
            self.block(&block, item);
            if let (true, Some(depth)) = (item && !self.cut, depth) {
                self.last_depth = depth;
            }
        }
    }

    /// The table has ended: writes it with its first row as the heading row.
    fn table(&mut self) {
        let rows = std::mem::take(&mut self.rows);
        let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
        if columns == 0 {
            return;
        }
        let line = |cells: &[String]| {
            let mut line = String::from("|");
            for column in 0..columns {
                line.push(' ');
                line.push_str(cells.get(column).map_or("", String::as_str));
                line.push_str(" |");
            }
            line
        };
        let mut block = line(&rows[0]);
        block.push_str("\n|");
        block.push_str(&" --- |".repeat(columns));
        for row in &rows[1..] {
            block.push('\n');
            block.push_str(&line(row));
        }
        self.block(&block, false);
    }

    /// Writes one block, unless that would take the text past the budget.
    fn block(&mut self, block: &str, item: bool) {
        // An empty line between blocks, except between the items of a list.
        let gap = if self.out.is_empty() || (item && self.after_item) {
            ""
        } else {
            "\n"
        };
        if self.out.len() + gap.len() + block.len() + 1 > self.budget {
            self.cut = true;
            return;
        }
        self.out.push_str(gap);
        self.out.push_str(block);
        self.out.push('\n');
        self.after_item = item;
    }
}

/// The first line of what the helper writes for a document, with the length
/// of the text that follows.
const OPENING: &str = "STOKE-DOC 1 ";
/// What follows the text, which shows that the helper got to the end.
const CLOSING: &str = "E\n";

/// Writes a document's Markdown as the bytes the helper hands to the window.
pub fn encode(markdown: &str) -> Vec<u8> {
    format!("{OPENING}{}\n{markdown}{CLOSING}", markdown.len()).into_bytes()
}

/// Reads what `encode` wrote. Anything else is refused: the helper may have
/// been stopped part of the way through, or have failed in some other way.
pub fn decode(bytes: &[u8]) -> Result<String, String> {
    let garbled = || "The document could not be read.".to_string();
    let rest = bytes.strip_prefix(OPENING.as_bytes()).ok_or_else(garbled)?;
    let end = rest
        .iter()
        .take(24)
        .position(|b| *b == b'\n')
        .ok_or_else(garbled)?;
    let length: usize = std::str::from_utf8(&rest[..end])
        .ok()
        .and_then(|n| n.parse().ok())
        .ok_or_else(garbled)?;
    // The length is the helper's word for it, and the helper never sends
    // more than this. It is believed only if the bytes are there to match.
    let body = &rest[end + 1..];
    if length > MAX_TEXT + CUT_SHORT.len() + 1 || body.len() != length + CLOSING.len() {
        return Err(garbled());
    }
    if &body[length..] != CLOSING.as_bytes() {
        return Err(garbled());
    }
    String::from_utf8(body[..length].to_vec()).map_err(|_| garbled())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join(name)
    }

    /// Writes a Word document holding `body`, the XML of its paragraphs and
    /// tables, and returns where it is.
    fn docx(name: &str, body: &str) -> PathBuf {
        use std::io::Write;
        let dir = std::env::temp_dir().join(format!("stoke-word-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("{name}.docx"));
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        zip.start_file(
            "word/document.xml",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        write!(
            zip,
            "<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body>{body}</w:body></w:document>"
        )
        .unwrap();
        zip.finish().unwrap();
        path
    }

    /// A paragraph of plain text, with `props` as its paragraph properties.
    fn p(props: &str, text: &str) -> String {
        format!(
            "<w:p><w:pPr>{props}</w:pPr><w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r></w:p>"
        )
    }

    /// The properties of a list item at `level`.
    fn item(level: usize) -> String {
        format!("<w:numPr><w:ilvl w:val=\"{level}\"/><w:numId w:val=\"1\"/></w:numPr>")
    }

    /// A run of text in a style: "b", "i", "bi" or "".
    fn run(marks: &str, text: &str) -> String {
        let made: String = marks.chars().map(|m| format!("<w:{m}/>")).collect();
        format!("<w:r><w:rPr>{made}</w:rPr><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
    }

    #[test]
    fn a_list_that_skips_a_level_is_set_in_one_step_at_a_time() {
        // Set in by more than one step, Markdown would take an item for
        // code, or for more of the item above it.
        let body = [
            p("", "intro"),
            p(&item(2), "starts deep"),
            p("", "between"),
            p(&item(0), "top"),
            p(&item(3), "jumped"),
            p(&item(4), "one more"),
            p(&item(1), "back"),
        ]
        .concat();
        let markdown = read_document(&docx("levels", &body)).unwrap();
        assert_eq!(
            markdown,
            "intro\n\n- starts deep\n\nbetween\n\n- top\n  - jumped\n    - one more\n  - back\n"
        );
    }

    #[test]
    fn text_that_starts_like_a_numbered_item_stays_text() {
        let body = [
            p("", "1. First"),
            p(&item(0), "12. inside an item"),
            p("", "3.14 is pi, isn't it?"),
            // The number and its full stop in runs of different styles.
            format!(
                "<w:p>{}{}{}</w:p>",
                run("", "7"),
                run("b", "."),
                run("", " seven")
            ),
        ]
        .concat();
        let markdown = read_document(&docx("numbers", &body)).unwrap();
        assert_eq!(
            markdown,
            "1\\. First\n\n- 12\\. inside an item\n\n3\\.14 is pi, isn't it\\?\n\n7\\. seven\n"
        );
    }

    #[test]
    fn bold_that_markdown_would_not_take_for_bold_is_left_plain() {
        let body = [
            // Marks around text that starts or ends with punctuation and
            // touches a letter would be shown as stars.
            format!("<w:p>{}{}</w:p>", run("b", "(paren)"), run("", "y")),
            // Three styles in a row would run their marks together.
            format!(
                "<w:p>{}{}{}</w:p>",
                run("b", "a"),
                run("bi", "b"),
                run("i", "c")
            ),
            format!("<w:p>{}{}</w:p>", run("b", "Note"), run("", ": fine")),
        ]
        .concat();
        let markdown = read_document(&docx("bold", &body)).unwrap();
        assert_eq!(markdown, "\\(paren\\)y\n\n**a**b*c*\n\n**Note**\\: fine\n");
    }

    #[test]
    fn what_a_document_used_to_say_is_not_shown() {
        let body = [
            // A paragraph that is a heading now and was not before.
            "<w:p><w:pPr><w:pStyle w:val=\"Heading1\"/><w:pPrChange><w:pPr><w:pStyle w:val=\"Normal\"/></w:pPr></w:pPrChange></w:pPr><w:r><w:t>Now a heading</w:t></w:r></w:p>".to_string(),
            // A run that was bold before and is not now.
            "<w:p><w:r><w:rPr><w:rPrChange><w:rPr><w:b/></w:rPr></w:rPrChange></w:rPr><w:t>Plain now</w:t></w:r></w:p>".to_string(),
            // Text that was moved somewhere else.
            "<w:p><w:moveFrom><w:r><w:t>moved away </w:t></w:r></w:moveFrom><w:r><w:t>stays</w:t></w:r></w:p>".to_string(),
            // A paragraph whose numbering was taken off.
            p("<w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"0\"/></w:numPr>", "Not an item"),
        ]
        .concat();
        let markdown = read_document(&docx("changes", &body)).unwrap();
        assert_eq!(
            markdown,
            "# Now a heading\n\nPlain now\n\nstays\n\nNot an item\n"
        );
    }

    #[test]
    fn a_table_too_large_to_show_whole_says_so() {
        let cells = |n: usize, text: &str| {
            (0..n)
                .map(|_| format!("<w:tc>{}</w:tc>", p("", text)))
                .collect::<String>()
        };
        // More columns than are shown.
        let wide = format!(
            "<w:tbl><w:tr>{}</w:tr></w:tbl>",
            cells(MAX_COLUMNS + 5, "c")
        );
        let markdown = read_document(&docx("wide", &wide)).unwrap();
        assert_eq!(
            markdown.lines().next().unwrap().matches('|').count(),
            MAX_COLUMNS + 1
        );
        assert!(markdown.ends_with(CUT_SHORT), "{markdown}");

        // More text in one table than the whole document may come to: the
        // reading stops there, and does not gather the rest first.
        let row = format!("<w:tr>{}</w:tr>", cells(4, &"x".repeat(100)));
        let fat = format!("{}<w:tbl>{}</w:tbl>", p("", "before"), row.repeat(50));
        let markdown = read_within(&docx("fat", &fat), 2_000).unwrap();
        assert_eq!(markdown, format!("before\n\n{CUT_SHORT}"));
    }

    #[test]
    fn a_document_too_large_from_its_first_line_is_called_too_large() {
        let long = p("", &"word ".repeat(200));
        let why = read_within(&docx("long", &long), 100).expect_err("nothing fits");
        assert!(why.contains("too large"), "{why}");
        assert!(why.ends_with('.'), "{why}");
    }

    #[test]
    fn word_documents_are_known_by_their_ending() {
        for name in ["letter.docx", "LETTER.DOCX"] {
            assert!(is_document(name), "{name}");
        }
        for name in ["old.doc", "macro.docm", "open.odt", "docx", "a.docx.txt"] {
            assert!(!is_document(name), "{name}");
        }
    }

    #[test]
    fn a_document_becomes_markdown_with_its_own_text_escaped() {
        let markdown = read_document(&fixture("sample.docx")).unwrap();
        let expected = [
            // A title and a heading, by the style of their paragraphs.
            "# Hiring report",
            "",
            "## Summary",
            "",
            // Bold and italic runs, and an ampersand written as XML writes it.
            r"Openings rose **12\%** in *Pune*, R\&D led.",
            "",
            // A list, with its second level set in.
            "- First point",
            "  - Nested point",
            "",
            // A table. A bar inside a cell stays inside the cell.
            "| City | Roles |",
            "| --- | --- |",
            r"| Pune | 40 \| 50 |",
            "",
            // Text that would be a picture, a link, a tag and a heading if
            // it were let through as it stands.
            r"\!\[x\]\(secret.png\) \[click\]\(https\:\/\/evil.example\) \<b\> \# not a heading \* \_ \` \~",
            "",
            // A run that says it is not bold. A field's instruction and
            // deleted text are not part of what the document says.
            "Not bold.",
            "",
        ]
        .join("\n");
        assert_eq!(markdown, expected);
    }

    #[test]
    fn escaped_text_means_only_itself() {
        // Every mark Markdown could read something into gets a backslash.
        let marks = "!#$%&()*+-/:;<=>?@[\\]^_`{|}~";
        let escaped = escape(marks);
        assert_eq!(escaped.chars().count(), 2 * marks.chars().count());
        assert!(escaped.chars().step_by(2).all(|c| c == '\\'));
        // The marks of ordinary prose mean nothing to Markdown, and are left
        // alone: escaping them would break every sentence into pieces for
        // the window to draw one by one.
        assert_eq!(escape("Yes, it's \"fine\"."), "Yes, it's \"fine\".");
        // Letters, digits and other scripts are left as they are.
        assert_eq!(escape("Zürich 2026 दिल्ली"), "Zürich 2026 दिल्ली");
        // A line break or a tab would start a new block or a code block.
        assert_eq!(escape("a\nb\tc\r\u{1}d"), "a b c  d");
    }

    #[test]
    fn a_long_document_is_cut_at_a_whole_block_and_says_so() {
        let cut = read_within(&fixture("sample.docx"), 60).unwrap();
        assert_eq!(
            cut,
            "# Hiring report\n\n## Summary\n\n*Only the first part of this document is shown.*\n"
        );
        // With room for all of it, nothing is added.
        let whole = read_within(&fixture("sample.docx"), 10_000).unwrap();
        assert!(!whole.contains("first part"));
        assert_eq!(whole, read_document(&fixture("sample.docx")).unwrap());
    }

    #[test]
    fn a_file_that_is_no_document_is_refused_in_plain_words() {
        // A text file, a file that is not there, and a zip file of another
        // kind: a workbook.
        for name in ["not-a-workbook.xlsx", "gone.docx", "sample.xlsx"] {
            let why = read_document(&fixture(name)).expect_err("not a document");
            assert!(!why.is_empty() && !why.contains('\n'), "{name}: {why:?}");
            assert!(why.ends_with('.'), "{name}: {why:?}");
        }
    }

    #[test]
    fn a_document_survives_the_trip_from_the_helper_to_the_window() {
        let markdown = "# Title\n\nText with \\*marks\\* and ünïcode.\n";
        let bytes = encode(markdown);
        assert_eq!(decode(&bytes).unwrap(), markdown);
        assert_eq!(decode(&encode("")).unwrap(), "");
        // Anything else is refused: nothing, other bytes, a workbook's
        // answer, and a message that stops part of the way through.
        assert!(decode(b"").is_err());
        assert!(decode(b"hello").is_err());
        assert!(decode(&crate::office::encode(&[])).is_err());
        for end in [bytes.len() - 1, bytes.len() / 2, 5] {
            assert!(decode(&bytes[..end]).is_err(), "cut at {end}");
        }
    }
}
