//! Colours for languages other than Python, from the grammars that Sublime
//! Text uses, by way of the `syntect` crate.
//!
//! Python keeps its own tokenizer in `lexer.rs`, which is exact and fast.
//! Everything else comes through here and is mapped onto the same handful of
//! token kinds, so every language is drawn in the same colours.
//!
//! A grammar is far slower than a hand-written tokenizer, so a file is never
//! coloured whole on each keystroke. [`Colourer`] keeps, for every line, what
//! it produced and the state the grammar was left in. After an edit it starts
//! again at the first changed line and stops as soon as the state matches
//! what was there before.

use std::collections::VecDeque;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxReference, SyntaxSet};

use crate::lexer::{Span, Tok};

/// A line longer than this is shown plain. Grammars work with regular
/// expressions, and one enormous line, as in minified JSON, can take seconds.
const MAX_LINE: usize = 1_000;
/// A file larger than this is shown plain altogether.
const MAX_TEXT: usize = 4 * 1024 * 1024;

/// How long one call may spend colouring before it hands back what it has.
/// Colouring happens on the thread that draws the window, and a grammar can
/// be made to crawl by a file written to do it, so this is the most that
/// colouring adds to one frame, give or take one line.
pub const BUDGET: Duration = Duration::from_millis(12);

/// Every bundled grammar. Read from the binary the first time one is needed.
fn set() -> &'static SyntaxSet {
    static SET: OnceLock<SyntaxSet> = OnceLock::new();
    SET.get_or_init(SyntaxSet::load_defaults_newlines)
}

/// A language's grammar.
#[derive(Clone, Copy)]
pub struct Grammar {
    syntax: &'static SyntaxReference,
}

impl Grammar {
    /// The bundled set has a "grammar" for plain text, which colours nothing.
    fn from(syntax: &'static SyntaxReference) -> Option<Self> {
        (syntax.name != "Plain Text").then_some(Self { syntax })
    }

    /// The language's name, as the grammar gives it: "YAML", "Makefile".
    pub fn name(self) -> &'static str {
        &self.syntax.name
    }

    /// Tells one grammar from another.
    fn id(self) -> usize {
        std::ptr::from_ref(self.syntax) as usize
    }
}

/// The grammar for a file, from its name or else its first line. None for
/// plain text, and for anything there is no grammar for.
pub fn for_file(name: &str, first_line: &str) -> Option<Grammar> {
    let set = set();
    let ext = name.rsplit_once('.').map_or("", |(_, ext)| ext);
    // Some files are known by their whole name: `Makefile`, `Gemfile`.
    set.find_syntax_by_extension(name)
        .or_else(|| {
            (!ext.is_empty())
                .then(|| set.find_syntax_by_extension(ext))
                .flatten()
        })
        .or_else(|| set.find_syntax_by_first_line(first_line))
        .and_then(Grammar::from)
}

/// The grammar a Markdown code fence names, such as `rust` or `cpp`.
pub fn for_fence(word: &str) -> Option<Grammar> {
    let word = word.trim();
    if word.is_empty() {
        return None;
    }
    set().find_syntax_by_token(word).and_then(Grammar::from)
}

/// What a grammar's scope means for colouring.
#[derive(Clone, Copy)]
enum Verdict {
    /// Draw it as this kind of token.
    Is(Tok),
    /// Says nothing about colour; look at the scope around it.
    Outward,
}

/// Scope prefixes and what each means, the more specific first. Grammars name
/// their tokens with dotted scopes, such as `string.quoted.double.java`, that
/// follow a shared convention, so one table serves every language.
struct Table {
    rules: Vec<(Scope, Verdict)>,
    /// Scopes that mark the name half of a `"name": value` pair. Grammars
    /// of different ages spell this differently.
    keys: Vec<Scope>,
}

fn table() -> &'static Table {
    static TABLE: OnceLock<Table> = OnceLock::new();
    TABLE.get_or_init(|| {
        use Verdict::{Is, Outward};
        let rules = [
            ("comment", Is(Tok::Comment)),
            ("punctuation.definition.comment", Is(Tok::Comment)),
            ("constant.character.escape", Is(Tok::Escape)),
            ("constant.numeric", Is(Tok::Number)),
            ("constant.language", Is(Tok::Keyword)),
            ("constant.other.symbol", Is(Tok::Number)),
            // `{name}` in a format string, drawn like an escape.
            ("constant.other.placeholder", Is(Tok::Escape)),
            ("string", Is(Tok::Str)),
            ("punctuation.definition.string", Is(Tok::Str)),
            ("keyword.operator.word", Is(Tok::Keyword)),
            ("keyword.operator", Is(Tok::Operator)),
            ("keyword", Is(Tok::Keyword)),
            ("storage", Is(Tok::Keyword)),
            ("entity.name.function", Is(Tok::DefName)),
            ("entity.name.tag", Is(Tok::Keyword)),
            ("entity.name", Is(Tok::ClassName)),
            ("entity.other.inherited-class", Is(Tok::ClassName)),
            ("entity.other.attribute-name", Is(Tok::Decorator)),
            ("support", Is(Tok::Builtin)),
            ("variable.language", Is(Tok::SelfArg)),
            ("variable.annotation", Is(Tok::Decorator)),
            ("meta.annotation", Is(Tok::Decorator)),
            ("punctuation.definition.annotation", Is(Tok::Decorator)),
            // A name used inside a string, as in "hi #{name}", is code again.
            ("variable", Is(Tok::Plain)),
            ("punctuation", Outward),
            ("meta", Outward),
        ];
        Table {
            rules: rules
                .into_iter()
                .filter_map(|(prefix, verdict)| Some((Scope::new(prefix).ok()?, verdict)))
                .collect(),
            keys: ["meta.mapping.key", "meta.structure.dictionary.key"]
                .into_iter()
                .filter_map(|prefix| Scope::new(prefix).ok())
                .collect(),
        }
    })
}

/// The kind of token at a place in the source, given the scopes that enclose
/// it, outermost first. The innermost scope that means anything decides.
fn classify(scopes: &[Scope]) -> Tok {
    let table = table();
    for (depth, scope) in scopes.iter().enumerate().rev() {
        let verdict = table
            .rules
            .iter()
            .find(|(prefix, _)| prefix.is_prefix_of(*scope))
            .map(|(_, verdict)| *verdict);
        match verdict {
            Some(Verdict::Is(Tok::Str)) => {
                // In `"name": "value"` both halves are strings. Drawing the
                // name as a definition tells them apart at a glance.
                let is_key = scopes[..depth]
                    .iter()
                    .any(|outer| table.keys.iter().any(|key| key.is_prefix_of(*outer)));
                return if is_key { Tok::DefName } else { Tok::Str };
            }
            Some(Verdict::Is(tok)) => return tok,
            Some(Verdict::Outward) | None => {}
        }
    }
    Tok::Plain
}

/// Where the grammar stands at the end of a line.
#[derive(Clone, PartialEq)]
struct State {
    parse: ParseState,
    scopes: ScopeStack,
}

impl State {
    fn start(grammar: Grammar) -> Self {
        Self {
            parse: ParseState::new(grammar.syntax),
            scopes: ScopeStack::new(),
        }
    }
}

/// One line as last coloured.
struct Line {
    /// Of the line's text, to tell whether it has changed.
    hash: u64,
    /// In bytes, newline included.
    len: usize,
    /// Token kinds by byte range within the line.
    spans: Vec<(usize, usize, Tok)>,
    /// The state the grammar was left in, which the next line starts from.
    end: State,
}

fn hash_of(line: &str) -> u64 {
    let mut h = DefaultHasher::new();
    line.hash(&mut h);
    h.finish()
}

/// Colours one line, moving `state` on to the end of it.
fn colour(text: &str, hash: u64, state: &mut State) -> Line {
    let mut spans: Vec<(usize, usize, Tok)> = Vec::new();
    let mut push = |from: usize, to: usize, tok: Tok| match spans.last_mut() {
        Some(last) if last.2 == tok && last.1 == from => last.1 = to,
        _ => spans.push((from, to, tok)),
    };
    // On a line too long to parse, or one the grammar gives up on, the state
    // is left as it was and the line is shown plain.
    let ops = if text.len() > MAX_LINE {
        None
    } else {
        state.parse.parse_line(text, set()).ok()
    };
    match ops {
        Some(ops) => {
            let mut at = 0;
            for (offset, op) in ops {
                let offset = offset.min(text.len());
                if offset > at && text.is_char_boundary(offset) {
                    push(at, offset, classify(state.scopes.as_slice()));
                    at = offset;
                }
                // An unbalanced pop in a half-typed line is not worth losing
                // the rest of the line's colours over.
                let _ = state.scopes.apply(&op);
            }
            if text.len() > at {
                push(at, text.len(), classify(state.scopes.as_slice()));
            }
        }
        None => push(0, text.len(), Tok::Plain),
    }
    Line {
        hash,
        len: text.len(),
        spans,
        end: state.clone(),
    }
}

/// Colours a file line by line, remembering its work between edits.
#[derive(Default)]
pub struct Colourer {
    lines: Vec<Line>,
    /// The grammar `lines` was made with.
    grammar: Option<usize>,
    /// How many lines the last call had to work through, for tests and timing.
    pub parsed: usize,
    /// Whether the last call ran out of time before the end of the text.
    unfinished: bool,
}

/// Colours a piece of text once, for as long as `budget` allows. Returns the
/// spans, and whether it got to the end.
pub fn spans_within(grammar: Grammar, text: &str, budget: Duration) -> (Vec<Span>, bool) {
    let mut colourer = Colourer::default();
    let spans = colourer.spans_within(grammar, text, budget);
    (spans, !colourer.unfinished())
}

impl Colourer {
    /// Whether the last call ran out of time before the end of the text.
    pub fn unfinished(&self) -> bool {
        self.unfinished
    }

    /// The token kinds of `text`, as spans that cover it exactly. Colouring
    /// stops when `budget` is spent (`BUDGET`, outside tests): the lines not
    /// reached are plain for now, and calling again with the same text
    /// carries on from there.
    pub fn spans_within(&mut self, grammar: Grammar, text: &str, budget: Duration) -> Vec<Span> {
        if text.len() > MAX_TEXT {
            self.lines.clear();
            self.parsed = 0;
            self.unfinished = false;
            return vec![Span {
                start: 0,
                end: text.len(),
                tok: Tok::Plain,
            }];
        }
        if self.grammar != Some(grammar.id()) {
            self.lines.clear();
            self.grammar = Some(grammar.id());
        }
        self.recolour(grammar, text, budget);

        let mut out: Vec<Span> = Vec::new();
        let mut at = 0;
        for line in &self.lines {
            for &(from, to, tok) in &line.spans {
                let (start, end) = (at + from, at + to);
                match out.last_mut() {
                    Some(last) if last.tok == tok && last.end == start => last.end = end,
                    _ => out.push(Span { start, end, tok }),
                }
            }
            at += line.len;
        }
        // Lines not reached in time are plain until a later call gets there.
        if at < text.len() {
            out.push(Span {
                start: at,
                end: text.len(),
                tok: Tok::Plain,
            });
        }
        out
    }

    /// Brings `lines` up to date with `text`, colouring as few lines as it can.
    ///
    /// A line's colours depend only on its own text and on the state the
    /// grammar reached at the end of the line before. So the lines before the
    /// first change are kept as they are. After the last change, colouring
    /// goes on only until the state matches what it was the last time; from
    /// there down nothing can differ.
    fn recolour(&mut self, grammar: Grammar, text: &str, budget: Duration) {
        let new: Vec<&str> = text.split_inclusive('\n').collect();
        let hashes: Vec<u64> = new.iter().map(|line| hash_of(line)).collect();
        let old = std::mem::take(&mut self.lines);

        let same_at_start = old
            .iter()
            .zip(&hashes)
            .take_while(|(line, hash)| line.hash == **hash)
            .count();
        let room = old.len().min(new.len()) - same_at_start;
        let same_at_end = old
            .iter()
            .rev()
            .zip(hashes.iter().rev())
            .take(room)
            .take_while(|(line, hash)| line.hash == **hash)
            .count();
        let changed = old.len() - same_at_start - same_at_end;

        let mut old = old.into_iter();
        let mut lines: Vec<Line> = old.by_ref().take(same_at_start).collect();
        let mut state = lines
            .last()
            .map_or_else(|| State::start(grammar), |line| line.end.clone());
        // The state the first unchanged line at the end started from, the
        // last time: the end of the last changed line, or of the kept ones.
        let mut state_before = old
            .by_ref()
            .take(changed)
            .last()
            .map_or_else(|| state.clone(), |line| line.end);
        let mut unchanged_at_end: VecDeque<Line> = old.collect();

        let started = Instant::now();
        self.parsed = 0;
        self.unfinished = false;
        for i in same_at_start..new.len() {
            if i >= new.len() - same_at_end {
                if state == state_before {
                    lines.extend(unchanged_at_end.drain(..));
                    break;
                }
                // Same text, but it now starts from a different state, as
                // when a comment was opened above it. Colour it again.
                if let Some(was) = unchanged_at_end.pop_front() {
                    state_before = was.end;
                }
            }
            // Out of time. What is coloured so far is kept, and the next call
            // carries on from here. One line is always done, so that the end
            // is reached however little time there is.
            if self.parsed > 0 && started.elapsed() >= budget {
                self.unfinished = true;
                break;
            }
            lines.push(colour(new[i], hashes[i], &mut state));
            self.parsed += 1;
        }
        self.lines = lines;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grammar(name: &str) -> Grammar {
        for_file(name, "").unwrap_or_else(|| panic!("no grammar for {name}"))
    }

    /// The colours of a whole text, worked out from nothing in one go.
    fn whole(grammar: Grammar, text: &str) -> Vec<Span> {
        Colourer::default().spans_within(grammar, text, Duration::MAX)
    }

    /// Whether the spans cover `text` from end to end with no gap or overlap.
    fn covers(spans: &[Span], text: &str) -> bool {
        let mut at = 0;
        for span in spans {
            if span.start != at || span.end <= span.start {
                return false;
            }
            at = span.end;
        }
        at == text.len()
    }

    fn same(a: &[Span], b: &[Span]) -> bool {
        a.len() == b.len()
            && a.iter()
                .zip(b)
                .all(|(x, y)| (x.start, x.end, x.tok) == (y.start, y.end, y.tok))
    }

    #[test]
    fn colouring_that_runs_out_of_time_carries_on_where_it_stopped() {
        let rust = grammar("a.rs");
        let text: String = (0..40)
            .map(|i| format!("fn f{i}() {{ let s = \"text\"; /* note */ }}\n"))
            .collect();
        let whole = Colourer::default().spans_within(rust, &text, Duration::MAX);

        // Given no time at all, a call still colours one line, so the end is
        // always reached, and the window is never held up for long.
        let mut colourer = Colourer::default();
        let mut calls = 0;
        loop {
            let spans = colourer.spans_within(rust, &text, Duration::ZERO);
            calls += 1;
            assert_eq!(colourer.parsed, 1, "call {calls}");
            // What is not coloured yet is still there, shown plain.
            assert!(covers(&spans, &text), "call {calls}");
            if !colourer.unfinished() {
                assert!(same(&spans, &whole));
                break;
            }
            assert!(calls < 100, "colouring never finished");
        }
        assert_eq!(calls, 40);
    }

    #[test]
    fn an_edit_made_before_colouring_finished_is_coloured_like_any_other() {
        let rust = grammar("a.rs");
        let before: String = (0..30).map(|i| format!("let v{i} = {i}; // n\n")).collect();
        let after = before.replacen("let v20 = 20;", "let v20 = \"twenty\";", 1);
        assert_ne!(before, after);

        let mut colourer = Colourer::default();
        for _ in 0..5 {
            colourer.spans_within(rust, &before, Duration::ZERO);
        }
        assert!(colourer.unfinished());

        let mut spans = colourer.spans_within(rust, &after, Duration::ZERO);
        let mut calls = 0;
        while colourer.unfinished() {
            spans = colourer.spans_within(rust, &after, Duration::ZERO);
            calls += 1;
            assert!(calls < 100, "colouring never finished");
        }
        let whole = Colourer::default().spans_within(rust, &after, Duration::MAX);
        assert!(same(&spans, &whole));
    }

    #[test]
    fn colouring_once_says_whether_it_reached_the_end() {
        let rust = grammar("a.rs");
        let text = "fn a() {}\nfn b() {}\nfn c() {}\n";
        let (spans, finished) = spans_within(rust, text, Duration::ZERO);
        assert!(!finished);
        assert!(covers(&spans, text));
        let (spans, finished) = spans_within(rust, text, Duration::MAX);
        assert!(finished);
        assert!(covers(&spans, text));
    }

    #[test]
    fn a_line_is_never_long_enough_to_hold_up_the_window() {
        // A grammar's cost can grow with the square of a line's length. At
        // 1,000 characters the worst line measured costs about one frame; at
        // 2,000 it cost up to five.
        const { assert!(MAX_LINE <= 1_000) };
        let rust = grammar("a.rs");
        let long = format!("let s = \"{}\";\n", "x".repeat(MAX_LINE));
        let spans = Colourer::default().spans_within(rust, &long, Duration::MAX);
        assert!(spans.iter().all(|s| s.tok == Tok::Plain));
    }

    /// The kind given to the first occurrence of `part` in `src`.
    fn kind_of(name: &str, src: &str, part: &str) -> Tok {
        let at = src
            .find(part)
            .unwrap_or_else(|| panic!("{part:?} is not in the source"));
        whole(grammar(name), src)
            .into_iter()
            .find(|s| s.start <= at && at < s.end)
            .map(|s| s.tok)
            .unwrap_or_else(|| panic!("no span covers {part:?}"))
    }

    const JAVA: &str = "// greet\npublic class Hello {\n    static int count = 42;\n    public static void main(String[] args) {\n        System.out.println(\"hi\\n\");\n    }\n}\n";
    const C: &str =
        "#include <stdio.h>\n/* add */\nint add(int a, int b) {\n    return a + b; // sum\n}\n";
    const CPP: &str =
        "#include <vector>\nnamespace app {\nclass Engine {\npublic:\n    int speed = 3;\n};\n}\n";
    const RUST: &str = "use std::fmt;\n/// Doc\nstruct Point { x: f32 }\nfn main() {\n    let name = \"pt\";\n    println!(\"{name}\");\n}\n";
    const RUBY: &str =
        "# greet\nclass Greeter\n  def hello(name)\n    puts \"hi #{name}\"\n  end\nend\n";
    const SHELL: &str =
        "#!/bin/bash\n# deploy\nname=\"app\"\nif [ -f \"$name\" ]; then\n  echo \"found\"\nfi\n";
    const JSON: &str = "{\n  \"name\": \"pyforge\",\n  \"count\": 3,\n  \"ok\": true\n}\n";

    #[test]
    fn spans_cover_the_source_exactly() {
        let awkward = [
            ("a.java", JAVA),
            ("a.c", C),
            ("a.cpp", CPP),
            ("a.rs", RUST),
            ("a.rb", RUBY),
            ("a.sh", SHELL),
            ("a.json", JSON),
            ("a.java", ""),
            ("a.java", "\n\n"),
            ("a.c", "/* never closed\nint x;"),
            ("a.rs", "let s = \"never closed"),
            ("a.json", "{\"a\": [1, 2"),
            ("a.rb", "x = 'é ünï'\r\ny = 1\r\n"),
        ];
        for (name, src) in awkward {
            let spans = whole(grammar(name), src);
            let mut at = 0;
            for s in &spans {
                assert_eq!(s.start, at, "{name}: gap or overlap at {at} in {src:?}");
                assert!(s.end > s.start, "{name}: empty span at {at}");
                assert!(
                    src.is_char_boundary(s.end),
                    "{name}: span splits a character"
                );
                at = s.end;
            }
            assert_eq!(at, src.len(), "{name}: spans stop short in {src:?}");
        }
    }

    #[test]
    fn the_parts_of_each_language_are_told_apart() {
        let cases = [
            ("a.java", JAVA, "// greet", Tok::Comment),
            ("a.java", JAVA, "class", Tok::Keyword),
            ("a.java", JAVA, "Hello", Tok::ClassName),
            ("a.java", JAVA, "42", Tok::Number),
            ("a.java", JAVA, "main", Tok::DefName),
            ("a.java", JAVA, "hi", Tok::Str),
            ("a.c", C, "#include", Tok::Keyword),
            ("a.c", C, "/* add */", Tok::Comment),
            ("a.c", C, "add(", Tok::DefName),
            ("a.c", C, "return", Tok::Keyword),
            ("a.c", C, "// sum", Tok::Comment),
            ("a.cpp", CPP, "namespace", Tok::Keyword),
            ("a.cpp", CPP, "Engine", Tok::ClassName),
            ("a.cpp", CPP, "3", Tok::Number),
            ("a.rs", RUST, "/// Doc", Tok::Comment),
            ("a.rs", RUST, "struct", Tok::Keyword),
            ("a.rs", RUST, "Point", Tok::ClassName),
            ("a.rs", RUST, "fn", Tok::Keyword),
            ("a.rs", RUST, "main", Tok::DefName),
            ("a.rs", RUST, "pt", Tok::Str),
            ("a.rb", RUBY, "# greet", Tok::Comment),
            ("a.rb", RUBY, "class", Tok::Keyword),
            ("a.rb", RUBY, "Greeter", Tok::ClassName),
            ("a.rb", RUBY, "hello", Tok::DefName),
            ("a.rb", RUBY, "hi ", Tok::Str),
            ("a.sh", SHELL, "# deploy", Tok::Comment),
            ("a.sh", SHELL, "app", Tok::Str),
            ("a.sh", SHELL, "if", Tok::Keyword),
            ("a.sh", SHELL, "found", Tok::Str),
            ("a.json", JSON, "name", Tok::DefName),
            ("a.json", JSON, "pyforge", Tok::Str),
            ("a.json", JSON, "3", Tok::Number),
            ("a.json", JSON, "true", Tok::Keyword),
        ];
        for (name, src, part, want) in cases {
            assert_eq!(kind_of(name, src, part), want, "{name}: {part:?}");
        }
    }

    #[test]
    fn a_grammar_is_found_by_name_first_line_or_fence_word() {
        for name in [
            "Main.java",
            "a.c",
            "a.h",
            "a.cpp",
            "a.rs",
            "a.rb",
            "a.sh",
            "a.json",
            "Makefile",
            "a.yaml",
        ] {
            assert!(for_file(name, "").is_some(), "{name}");
        }
        for name in ["notes.txt", "LICENSE", "photo.png", "data.unknownext"] {
            assert!(for_file(name, "").is_none(), "{name}");
        }
        assert!(for_file("run", "#!/bin/bash").is_some());
        assert!(for_file("run", "just some words").is_none());
        for word in [
            "rust", "rs", "java", "c", "cpp", "c++", "ruby", "bash", "sh", "json",
        ] {
            assert!(for_fence(word).is_some(), "{word}");
        }
        assert!(for_fence("").is_none());
        assert!(for_fence("no-such-language").is_none());
    }

    /// Every edit must leave the remembered colours identical to colouring
    /// the new text from nothing.
    #[test]
    fn colouring_after_an_edit_matches_colouring_from_scratch() {
        let g = grammar("a.c");
        let base: String = (0..40)
            .map(|i| format!("int f{i}(int a) {{ return a + {i}; }} // fn {i}\n"))
            .collect();
        let mut text = base.clone();
        let mut kept = Colourer::default();
        let same = |kept: &mut Colourer, text: &str, what: &str| {
            let (a, b) = (kept.spans_within(g, text, Duration::MAX), whole(g, text));
            let flat = |v: &[Span]| {
                v.iter()
                    .map(|s| (s.start, s.end, s.tok))
                    .collect::<Vec<_>>()
            };
            assert_eq!(flat(&a), flat(&b), "after {what}");
        };
        same(&mut kept, &text, "the first colouring");

        // A change inside one line.
        text = text.replacen("f20(", "renamed(", 1);
        same(&mut kept, &text, "renaming a function");
        // Opening a block comment swallows every line after it...
        let open = text.find("int f10").unwrap();
        text.insert_str(open, "/* ");
        same(&mut kept, &text, "opening a block comment");
        // ...until it is closed again further down.
        let close = text.find("int f30").unwrap();
        text.insert_str(close, "*/ ");
        same(&mut kept, &text, "closing the block comment");
        // Lines added and removed at the top, in the middle and at the end.
        text.insert_str(0, "#include <stdio.h>\n\n");
        same(&mut kept, &text, "adding lines at the top");
        let mid = text.find("int f15").unwrap();
        let mid_end = text[mid..].find('\n').unwrap() + mid + 1;
        text.replace_range(mid..mid_end, "");
        same(&mut kept, &text, "deleting a line in the middle");
        text.push_str("int last;");
        same(&mut kept, &text, "adding a line with no newline at the end");
        text.clear();
        same(&mut kept, &text, "emptying the file");
        text = base;
        same(&mut kept, &text, "putting everything back");
    }

    #[test]
    fn an_edit_recolours_only_the_lines_it_affects() {
        let g = grammar("a.java");
        let mut text: String = (0..2000)
            .map(|i| format!("    int field{i} = {i}; // line {i}\n"))
            .collect();
        let mut kept = Colourer::default();
        kept.spans_within(g, &text, Duration::MAX);
        assert_eq!(kept.parsed, 2000);

        let at = text.find("field1000").unwrap();
        text.insert(at, 'x');
        kept.spans_within(g, &text, Duration::MAX);
        assert!(
            kept.parsed <= 3,
            "typing one character recoloured {} lines",
            kept.parsed
        );

        // A new line in the middle shifts every line after it, but none of
        // them needs colouring again.
        let at = text.find("    int field500 ").unwrap();
        text.insert_str(at, "    int extra = 0;\n");
        kept.spans_within(g, &text, Duration::MAX);
        assert!(
            kept.parsed <= 3,
            "adding one line recoloured {} lines",
            kept.parsed
        );

        kept.spans_within(g, &text, Duration::MAX);
        assert_eq!(kept.parsed, 0, "nothing changed, so nothing is recoloured");
    }

    #[test]
    fn a_huge_line_is_left_plain_instead_of_being_parsed() {
        let g = grammar("a.json");
        let big = format!("[{}]\n", "1,".repeat(40_000));
        let text = format!("{{\"a\": 1}}\n{big}{{\"b\": 2}}\n");
        let spans = whole(g, &text);
        // One plain span runs over the whole of the long line.
        let start = text.find('[').unwrap();
        let over = spans
            .iter()
            .find(|s| s.start <= start && start < s.end)
            .expect("a span covers the long line");
        assert_eq!(over.tok, Tok::Plain);
        assert!(over.end >= start + big.len(), "the long line was split up");
        // Lines after it are still coloured.
        assert_eq!(kind_of("a.json", &text, "b"), Tok::DefName);
    }
}

#[cfg(test)]
mod perf {
    use super::*;
    use std::time::Instant;

    /// Not a correctness test: shows that a file written to make a grammar
    /// crawl costs each call no more than the budget and a line. Run with
    /// `cargo test --release grammar::perf -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn a_file_made_to_be_slow_never_holds_one_call_for_long() {
        let sql = for_file("a.sql", "").expect("an SQL grammar");
        // The SQL grammar's cost on this grows with the square of the line.
        for width in [MAX_LINE - 2, 5 * MAX_LINE] {
            let line = format!("{}\n", "a/".repeat(width / 2));
            let text = line.repeat((MAX_TEXT - 1024) / line.len());
            let mut colourer = Colourer::default();
            let (mut calls, mut longest) = (0, Duration::ZERO);
            let started = Instant::now();
            loop {
                let call = Instant::now();
                colourer.spans_within(sql, &text, BUDGET);
                longest = longest.max(call.elapsed());
                calls += 1;
                if !colourer.unfinished() {
                    break;
                }
            }
            println!(
                "{} MB of {width}-character lines: {calls} calls, the longest {longest:.1?}, {:.1?} in all",
                text.len() / (1024 * 1024),
                started.elapsed()
            );
            assert!(longest < Duration::from_millis(250), "{longest:?}");
        }
    }

    /// Not a correctness test: prints how long a grammar takes on a large
    /// file, cold and after one keystroke. Run with
    /// `cargo test --release grammar::perf -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn large_file_timings() {
        let samples = [
            (
                "a.java",
                "    public int compute{i}(int value, String name) { // step {i}\n        if (value > {i}) { return value * 2; }\n        return name.length() + {i};\n    }\n",
            ),
            (
                "a.cpp",
                "template <typename T> T scale{i}(const std::vector<T>& v, T k) { // {i}\n    T total = 0;\n    for (auto x : v) total += x * k;\n    return total;\n}\n",
            ),
            (
                "a.rs",
                "pub fn compute_{i}(value: u32, name: &str) -> Option<String> { // {i}\n    let total: u32 = (0..value).map(|x| x * {i}).sum();\n    Some(format!(\"{name}: {total}\"))\n}\n",
            ),
            (
                "a.rb",
                "def compute_{i}(value, name) # {i}\n  total = (0...value).sum { |x| x * {i} }\n  \"#{name}: #{total}\"\nend\n",
            ),
            (
                "a.json",
                "  \"item{i}\": {\"id\": {i}, \"name\": \"thing {i}\", \"tags\": [\"a\", \"b\"], \"ok\": true},\n",
            ),
        ];
        for (name, unit) in samples {
            let g = for_file(name, "").unwrap();
            let mut src = String::new();
            while src.lines().count() < 6000 {
                let i = src.len();
                src.push_str(&unit.replace("{i}", &i.to_string()));
            }
            let lines = src.lines().count();
            let mut kept = Colourer::default();
            let t = Instant::now();
            let n = kept.spans_within(g, &src, Duration::MAX).len();
            let cold = t.elapsed();
            let mut edited = src.clone();
            let mid = edited[..edited.len() / 2].rfind('\n').unwrap() + 5;
            edited.insert(mid, 'x');
            let t = Instant::now();
            kept.spans_within(g, &edited, Duration::MAX);
            let key = t.elapsed();
            println!(
                "{name:8} {lines} lines, {} KB, {n} spans: first colouring {cold:?}, per keystroke {key:?} ({} lines redone)",
                src.len() / 1024,
                kept.parsed
            );
        }
    }
}
