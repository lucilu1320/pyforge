//! Turns buffer text into a laid-out galley.
//!
//! Lexing is cached here on a hash of the text, so it happens once per edit.
//! The galley itself is deliberately *not* kept: egui owns that cache, keyed
//! on the layout job, per paragraph, and it alone knows when the glyph atlas
//! has been rebuilt and old galleys would point at the wrong pixels. So each
//! frame this module hands egui the same job and gets the same galley back.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use egui::text::{ByteIndex, LayoutJob, LayoutSection, TextFormat};
use egui::{FontId, Galley, Ui};

use crate::grammar::{Colourer, Grammar};
use crate::lexer::{self, Span};
use crate::theme::Theme;

/// How a file's text is coloured.
#[derive(Clone, Copy)]
pub enum Colouring {
    /// By Stoke's own Python tokenizer.
    Python,
    /// By a grammar, for every other language that has one.
    Grammar(Grammar),
    /// Not at all.
    /// By the tokenizer for small settings files (`src/conf.rs`).
    Conf(crate::conf::Flavour),
    Plain,
}

impl Colouring {
    /// Tells the three apart when deciding whether a laid-out job is stale.
    fn tag(self) -> u8 {
        match self {
            Colouring::Python => 0,
            Colouring::Grammar(_) => 1,
            Colouring::Plain => 2,
            Colouring::Conf(_) => 3,
        }
    }
}

#[derive(Default)]
pub struct Highlighter {
    text_hash: u64,
    primed: bool,
    spans: Vec<Span>,
    /// Remembers each line's colours, so a grammar only redoes changed lines.
    colourer: Colourer,
    /// Whether the colourer ran out of time on this text and has more to do.
    unfinished: bool,
    /// How the text was last coloured (`Colouring::tag`).
    how: u8,
    /// Counts the times the colours were worked out, so that a job laid out
    /// from colours that have since moved on is known to be stale.
    pass: u64,
    brackets: Vec<(usize, u8)>,
    line_starts: Vec<usize>,
    /// The job for the current text and appearance, rebuilt only on change.
    job_key: u64,
    job: Option<LayoutJob>,
}

fn hash_of(text: &str) -> u64 {
    let mut h = DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

impl Highlighter {
    /// Whether colouring ran out of time and has more to do on this text.
    /// While it has, `sync` wants calling again, which a repaint does.
    pub fn unfinished(&self) -> bool {
        self.unfinished
    }

    /// Re-analyse if the text changed. Cheap to call every frame.
    pub fn sync(&mut self, text: &str, how: Colouring) {
        self.sync_within(text, how, crate::grammar::BUDGET);
    }

    /// Like `sync`, with the time colouring may take given by the caller.
    pub fn sync_within(&mut self, text: &str, how: Colouring, budget: std::time::Duration) {
        let h = hash_of(text);
        // Nothing to do for text already seen, unless it is now to be
        // coloured another way, or its colouring ran out of time last call.
        if self.primed && h == self.text_hash && self.how == how.tag() && !self.unfinished {
            return;
        }
        self.primed = true;
        self.text_hash = h;
        self.how = how.tag();
        self.pass = self.pass.wrapping_add(1);
        self.unfinished = false;
        match how {
            Colouring::Python => {
                self.spans = lexer::lex(text);
                self.brackets = lexer::code_brackets(&self.spans, text);
            }
            Colouring::Grammar(grammar) => {
                self.spans = self.colourer.spans_within(grammar, text, budget);
                self.unfinished = self.colourer.unfinished();
                self.brackets = lexer::code_brackets(&self.spans, text);
            }
            Colouring::Conf(flavour) => {
                self.spans = crate::conf::lex(flavour, text);
                self.brackets = lexer::code_brackets(&self.spans, text);
            }
            Colouring::Plain => {
                self.spans.clear();
                self.brackets = text
                    .bytes()
                    .enumerate()
                    .filter(|(_, b)| matches!(b, b'(' | b')' | b'[' | b']' | b'{' | b'}'))
                    .collect();
            }
        }
        self.line_starts.clear();
        self.line_starts.push(0);
        for (i, b) in text.bytes().enumerate() {
            if b == b'\n' {
                self.line_starts.push(i + 1);
            }
        }
    }

    pub fn hash(&self) -> u64 {
        self.text_hash
    }
    pub fn brackets(&self) -> &[(usize, u8)] {
        &self.brackets
    }
    pub fn line_starts(&self) -> &[usize] {
        &self.line_starts
    }
    pub fn line_count(&self) -> usize {
        self.line_starts.len().max(1)
    }

    pub fn layout(
        &mut self,
        ui: &Ui,
        text: &str,
        theme: &Theme,
        font: &FontId,
        line_height: f32,
        how: Colouring,
    ) -> Arc<Galley> {
        self.sync(text, how);
        let mut k = DefaultHasher::new();
        self.text_hash.hash(&mut k);
        self.pass.hash(&mut k);
        font.size.to_bits().hash(&mut k);
        line_height.to_bits().hash(&mut k);
        theme.dark().hash(&mut k);
        how.tag().hash(&mut k);
        let key = k.finish();

        if self.job.is_none() || self.job_key != key {
            let mut job = LayoutJob {
                text: text.into(),
                break_on_newline: true,
                ..Default::default()
            };
            job.wrap.max_width = f32::INFINITY;
            let fmt = |color| TextFormat {
                font_id: font.clone(),
                color,
                line_height: Some(line_height),
                ..Default::default()
            };
            if self.spans.is_empty() {
                job.sections.push(LayoutSection::new(
                    ByteIndex(0)..ByteIndex(text.len()),
                    fmt(theme.label),
                ));
            } else {
                let bytes = text.as_bytes();
                for s in &self.spans {
                    // egui hashes every section on every frame to find the
                    // cached galley, so fewer sections is directly cheaper.
                    // Whitespace has no colour, and neighbouring tokens often
                    // share one: both fold into the section before them.
                    let color = theme.syntax(s.tok);
                    let blank = bytes[s.start..s.end]
                        .iter()
                        .all(|b| b.is_ascii_whitespace());
                    match job.sections.last_mut() {
                        Some(last) if blank || last.format.color == color => {
                            last.byte_range.end = ByteIndex(s.end);
                        }
                        _ => job.sections.push(LayoutSection::new(
                            ByteIndex(s.start)..ByteIndex(s.end),
                            fmt(color),
                        )),
                    }
                }
            }
            self.job = Some(job);
            self.job_key = key;
        }
        let job = self.job.clone().unwrap_or_default();
        ui.fonts_mut(|f| f.layout_job(job))
    }
}

#[derive(Clone, Copy)]
pub struct Hit {
    pub start: usize,
    pub end: usize,
    pub line: usize,
}

/// Literal search. Returns char-indexed ranges with their line, ready for the
/// editor to paint and to move the caret to.
pub fn find_all(text: &str, needle: &str, case_sensitive: bool) -> Vec<Hit> {
    if needle.is_empty() {
        return Vec::new();
    }
    let (hay, pat) = if case_sensitive {
        (text.to_string(), needle.to_string())
    } else {
        (text.to_lowercase(), needle.to_lowercase())
    };
    // Lowercasing can change byte length in some scripts; offsets would then
    // be wrong, so fall back to an exact-case search.
    if hay.len() != text.len() {
        return find_all(text, needle, true);
    }
    let mut out = Vec::new();
    let mut from = 0usize;
    // Running byte → char/line conversion, so the whole search is one pass.
    let mut walked_b = 0usize;
    let mut walked_c = 0usize;
    let mut line = 0usize;
    while let Some(rel) = hay[from..].find(&pat) {
        let s = from + rel;
        let e = s + pat.len();
        if !text.is_char_boundary(s) || !text.is_char_boundary(e) {
            from = s + 1;
            while from < hay.len() && !hay.is_char_boundary(from) {
                from += 1;
            }
            continue;
        }
        for ch in text[walked_b..s].chars() {
            walked_c += 1;
            if ch == '\n' {
                line += 1;
            }
        }
        walked_b = s;
        let len_c = text[s..e].chars().count();
        out.push(Hit {
            start: walked_c,
            end: walked_c + len_c,
            line,
        });
        from = e.max(s + 1);
        if from >= hay.len() || out.len() >= 20_000 {
            break;
        }
    }
    out
}

#[cfg(test)]
mod colouring_tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn the_same_text_is_coloured_again_when_its_language_changes() {
        // As when a file is saved under a name with another ending.
        let text = "x = 1  # note\n";
        let mut hl = Highlighter::default();
        hl.sync(text, Colouring::Python);
        assert!(!hl.spans.is_empty());
        hl.sync(text, Colouring::Plain);
        assert!(hl.spans.is_empty());
    }

    #[test]
    fn colouring_left_unfinished_is_taken_up_again_on_the_same_text() {
        let rust = crate::grammar::for_file("a.rs", "").expect("a Rust grammar");
        let text: String = (0..20).map(|i| format!("let v{i} = \"s\";\n")).collect();
        let mut whole = Highlighter::default();
        whole.sync_within(&text, Colouring::Grammar(rust), Duration::MAX);
        assert!(!whole.unfinished());

        // The text has not changed between calls, and each call must still
        // go on with the colouring instead of taking the work as done.
        let mut hl = Highlighter::default();
        let mut calls = 0;
        loop {
            hl.sync_within(&text, Colouring::Grammar(rust), Duration::ZERO);
            calls += 1;
            if !hl.unfinished() {
                break;
            }
            assert!(calls < 100, "colouring never finished");
        }
        assert_eq!(calls, 20);
        assert_eq!(hl.spans.len(), whole.spans.len());
        assert!(
            hl.spans
                .iter()
                .zip(&whole.spans)
                .all(|(a, b)| (a.start, a.end, a.tok) == (b.start, b.end, b.tok))
        );
        // Brackets are found once the colours say what is code.
        assert_eq!(hl.brackets(), whole.brackets());
    }
}

#[cfg(test)]
mod tests {
    use super::find_all;

    #[test]
    fn finds_matches_with_char_offsets_and_lines() {
        let hits = find_all("é foo\nFoo foo", "foo", false);
        let got: Vec<(usize, usize, usize)> =
            hits.iter().map(|h| (h.start, h.end, h.line)).collect();
        assert_eq!(got, vec![(2, 5, 0), (6, 9, 1), (10, 13, 1)]);
        assert_eq!(find_all("é foo\nFoo foo", "foo", true).len(), 2);
        assert!(find_all("abc", "", false).is_empty());
        assert_eq!(find_all("aaaa", "aa", true).len(), 2);
    }
}

#[cfg(test)]
mod perf {
    use super::*;
    use std::time::Instant;

    /// Not a correctness test: prints how long the text pipeline takes on a
    /// large file. Run with
    /// `cargo test --release perf -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn large_file_timings() {
        let mut src = String::new();
        for i in 0..700 {
            src.push_str(&format!(
                "class Model{i}(Base):\n    \"\"\"Record number {i}.\"\"\"\n\n    def compute_{i}(self, value: int, scale: float = 1.5) -> float:\n        total = sum(x * scale for x in range(value))  # running total {i}\n        if total > {}:\n            return float(f\"{{total:.2f}}\")\n        return 0.0\n\n",
                i * 10
            ));
        }
        let lines = src.matches('\n').count();
        let t0 = Instant::now();
        let spans = crate::lexer::lex(&src);
        let lex = t0.elapsed();

        let ctx = egui::Context::default();
        let theme = crate::theme::DARK;
        let font = FontId::monospace(13.5);
        let mut hl = Highlighter::default();
        let (mut cold, mut warm, mut edit) =
            (Default::default(), Default::default(), Default::default());
        let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
            {
                let t = Instant::now();
                hl.layout(ui, &src, &theme, &font, 21.0, Colouring::Python);
                cold = t.elapsed();
                let t = Instant::now();
                hl.layout(ui, &src, &theme, &font, 21.0, Colouring::Python);
                warm = t.elapsed();
                {
                    let n = hl.job.as_ref().map_or(0, |j| j.sections.len());
                    let t = Instant::now();
                    let job = hl.job.clone().unwrap();
                    let clone = t.elapsed();
                    let t = Instant::now();
                    let h = egui::util::hash(&job);
                    let hash = t.elapsed();
                    let t = Instant::now();
                    let _ = hl.text_hash == super::hash_of(&src);
                    let sip = t.elapsed();
                    let t = Instant::now();
                    ui.fonts_mut(|f| f.layout_job(job));
                    let call = t.elapsed();
                    let _ = h;
                    println!("  idle-frame breakdown ({n} sections): clone job {clone:?}, hash job {hash:?}, hash text {sip:?}, cache lookup {call:?}");
                }
                // One keystroke in the middle of the file.
                let mut edited = src.clone();
                edited.insert(src.len() / 2, 'x');
                let t = Instant::now();
                hl.layout(ui, &edited, &theme, &font, 21.0, Colouring::Python);
                edit = t.elapsed();
            }
        });
        println!(
            "{} lines, {} KB, {} spans\n  lex           {:?}\n  first layout  {:?}\n  idle frame    {:?}\n  per keystroke {:?}",
            lines,
            src.len() / 1024,
            spans.len(),
            lex,
            cold,
            warm,
            edit
        );
    }
}
