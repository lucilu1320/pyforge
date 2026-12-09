//! A small, exact Python tokenizer used only for colouring.
//!
//! It emits a *contiguous* cover of the source (every byte belongs to exactly
//! one span) so the layout step is a straight 1:1 map with no gap handling.
//! It is deliberately not a parser: it never fails, never panics and always
//! makes forward progress, which is what an editor needs while you are
//! half-way through typing something invalid.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tok {
    Plain,
    Keyword,
    Soft,
    Builtin,
    SelfArg,
    DefName,
    ClassName,
    Str,
    Escape,
    Interp,
    Comment,
    Number,
    Decorator,
    Operator,
}

#[derive(Clone, Copy, Debug)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub tok: Tok,
}

const KEYWORDS: &[&str] = &[
    "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif",
    "else", "except", "finally", "for", "from", "global", "if", "import", "in", "is", "lambda",
    "nonlocal", "not", "or", "pass", "raise", "return", "try", "while", "with", "yield", "True",
    "False", "None",
];

/// Contextual keywords: real identifiers that only act as keywords in some
/// positions. Coloured a shade weaker so they do not shout.
const SOFT: &[&str] = &["match", "case", "type", "_"];

const BUILTINS: &[&str] = &[
    "abs",
    "aiter",
    "all",
    "anext",
    "any",
    "ascii",
    "bin",
    "bool",
    "breakpoint",
    "bytearray",
    "bytes",
    "callable",
    "chr",
    "classmethod",
    "compile",
    "complex",
    "delattr",
    "dict",
    "dir",
    "divmod",
    "enumerate",
    "eval",
    "exec",
    "filter",
    "float",
    "format",
    "frozenset",
    "getattr",
    "globals",
    "hasattr",
    "hash",
    "help",
    "hex",
    "id",
    "input",
    "int",
    "isinstance",
    "issubclass",
    "iter",
    "len",
    "list",
    "locals",
    "map",
    "max",
    "memoryview",
    "min",
    "next",
    "object",
    "oct",
    "open",
    "ord",
    "pow",
    "print",
    "property",
    "range",
    "repr",
    "reversed",
    "round",
    "set",
    "setattr",
    "slice",
    "sorted",
    "staticmethod",
    "str",
    "sum",
    "super",
    "tuple",
    "type",
    "vars",
    "zip",
    "__import__",
    "Exception",
    "BaseException",
    "ValueError",
    "TypeError",
    "KeyError",
    "IndexError",
    "RuntimeError",
    "StopIteration",
    "AttributeError",
    "NotImplementedError",
    "ZeroDivisionError",
    "FileNotFoundError",
    "OSError",
    "ImportError",
    "AssertionError",
];

fn is_ident_start(c: char) -> bool {
    c == '_' || c.is_alphabetic()
}
fn is_ident(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}

/// What an identifier should be coloured as, given what came before it.
#[derive(Clone, Copy, PartialEq)]
enum Pending {
    None,
    Def,
    Class,
}

pub fn lex(src: &str) -> Vec<Span> {
    let b = src.as_bytes();
    let n = b.len();
    let mut out: Vec<Span> = Vec::with_capacity(n / 8 + 16);
    let mut i = 0usize;
    let mut pending = Pending::None;
    // Start of the current logical line, used to decide whether an `@` is a
    // decorator or the matrix-multiply operator.
    let mut line_is_blank = true;

    let push = |out: &mut Vec<Span>, start: usize, end: usize, tok: Tok| {
        if start >= end {
            return;
        }
        // Merge touching spans of the same kind to keep the section list short.
        if let Some(last) = out.last_mut()
            && last.tok == tok
            && last.end == start
        {
            last.end = end;
            return;
        }
        out.push(Span { start, end, tok });
    };

    while i < n {
        let c = src[i..].chars().next().unwrap();
        let cl = c.len_utf8();

        // ---- whitespace / newlines -------------------------------------
        if c == '\n' {
            push(&mut out, i, i + 1, Tok::Plain);
            i += 1;
            line_is_blank = true;
            pending = Pending::None;
            continue;
        }
        if c.is_whitespace() {
            let start = i;
            while i < n {
                let ch = src[i..].chars().next().unwrap();
                if ch == '\n' || !ch.is_whitespace() {
                    break;
                }
                i += ch.len_utf8();
            }
            push(&mut out, start, i, Tok::Plain);
            continue;
        }

        // ---- comment ----------------------------------------------------
        if c == '#' {
            let start = i;
            while i < n && b[i] != b'\n' {
                i += 1;
            }
            push(&mut out, start, i, Tok::Comment);
            continue;
        }

        // ---- decorator --------------------------------------------------
        if c == '@' && line_is_blank {
            let start = i;
            i += 1;
            while i < n {
                let ch = src[i..].chars().next().unwrap();
                if is_ident(ch) || ch == '.' {
                    i += ch.len_utf8();
                } else {
                    break;
                }
            }
            push(&mut out, start, i, Tok::Decorator);
            line_is_blank = false;
            continue;
        }

        // ---- string (with optional r/b/u/f prefix) -----------------------
        if c == '"' || c == '\'' {
            i = lex_string(src, i, false, &mut out, &push);
            line_is_blank = false;
            pending = Pending::None;
            continue;
        }
        if is_ident_start(c) {
            // Peek: is this an identifier, or a string prefix?
            let start = i;
            let mut j = i;
            while j < n {
                let ch = src[j..].chars().next().unwrap();
                if is_ident(ch) {
                    j += ch.len_utf8();
                } else {
                    break;
                }
            }
            let word = &src[start..j];
            let is_prefix = word.len() <= 2
                && !word.is_empty()
                && word
                    .chars()
                    .all(|c| matches!(c, 'r' | 'R' | 'b' | 'B' | 'u' | 'U' | 'f' | 'F'))
                && j < n
                && (b[j] == b'"' || b[j] == b'\'');

            if is_prefix {
                let raw = word.chars().any(|c| c == 'r' || c == 'R');
                let fstr = word.chars().any(|c| c == 'f' || c == 'F');
                push(&mut out, start, j, Tok::Str);
                i = lex_string_body(src, j, raw, fstr, &mut out, &push);
                line_is_blank = false;
                pending = Pending::None;
                continue;
            }

            let tok = match pending {
                Pending::Def => Tok::DefName,
                Pending::Class => Tok::ClassName,
                Pending::None => {
                    if KEYWORDS.contains(&word) {
                        Tok::Keyword
                    } else if word == "self" || word == "cls" {
                        Tok::SelfArg
                    } else if BUILTINS.contains(&word) {
                        Tok::Builtin
                    } else if SOFT.contains(&word) {
                        Tok::Soft
                    } else {
                        Tok::Plain
                    }
                }
            };
            pending = match word {
                "def" => Pending::Def,
                "class" => Pending::Class,
                _ => Pending::None,
            };
            push(&mut out, start, j, tok);
            i = j;
            line_is_blank = false;
            continue;
        }

        // ---- number -----------------------------------------------------
        if c.is_ascii_digit() || (c == '.' && i + 1 < n && b[i + 1].is_ascii_digit()) {
            let start = i;
            if c == '0' && i + 1 < n && matches!(b[i + 1], b'x' | b'X' | b'o' | b'O' | b'b' | b'B')
            {
                i += 2;
                while i < n && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                    i += 1;
                }
            } else {
                let mut seen_dot = false;
                while i < n {
                    let ch = b[i];
                    if ch.is_ascii_digit() || ch == b'_' {
                        i += 1;
                    } else if ch == b'.' && !seen_dot {
                        seen_dot = true;
                        i += 1;
                    } else if (ch == b'e' || ch == b'E')
                        && i + 1 < n
                        && (b[i + 1].is_ascii_digit() || b[i + 1] == b'+' || b[i + 1] == b'-')
                    {
                        i += 2;
                    } else if ch == b'j' || ch == b'J' {
                        i += 1;
                        break;
                    } else {
                        break;
                    }
                }
            }
            push(&mut out, start, i, Tok::Number);
            line_is_blank = false;
            continue;
        }

        // ---- operators and punctuation -----------------------------------
        let tok = if "+-*/%=<>!&|^~@:".contains(c) {
            Tok::Operator
        } else {
            Tok::Plain
        };
        push(&mut out, i, i + cl, tok);
        i += cl;
        line_is_blank = false;
    }
    out
}

fn lex_string<F>(src: &str, i: usize, raw: bool, out: &mut Vec<Span>, push: &F) -> usize
where
    F: Fn(&mut Vec<Span>, usize, usize, Tok),
{
    lex_string_body(src, i, raw, false, out, push)
}

/// Consumes a quoted string starting at the opening quote. Handles single and
/// triple quotes, escapes, raw strings and f-string interpolations.
fn lex_string_body<F>(
    src: &str,
    start: usize,
    raw: bool,
    fstr: bool,
    out: &mut Vec<Span>,
    push: &F,
) -> usize
where
    F: Fn(&mut Vec<Span>, usize, usize, Tok),
{
    let b = src.as_bytes();
    let n = b.len();
    let q = b[start];
    let triple = start + 2 < n && b[start + 1] == q && b[start + 2] == q;
    let close_len = if triple { 3 } else { 1 };
    let mut i = start + close_len;
    let mut run = start; // start of the current plain-string run

    let flush = |out: &mut Vec<Span>, run: usize, i: usize| {
        push(out, run, i, Tok::Str);
    };

    while i < n {
        let ch = b[i];
        // End of a single-quoted string at a newline: Python would error, but
        // an editor should recover at the line break rather than paint the
        // rest of the file as a string.
        if !triple && ch == b'\n' {
            break;
        }
        if ch == b'\\' && !raw && i + 1 < n {
            flush(out, run, i);
            let len = escape_len(src, i);
            push(out, i, i + len, Tok::Escape);
            i += len;
            run = i;
            continue;
        }
        if ch == b'\\' && raw && i + 1 < n {
            // In a raw string a backslash still escapes the quote for the
            // purpose of finding the end of the literal.
            i += 2;
            continue;
        }
        if fstr && ch == b'{' {
            if i + 1 < n && b[i + 1] == b'{' {
                i += 2;
                continue;
            }
            flush(out, run, i);
            push(out, i, i + 1, Tok::Interp);
            i += 1;
            let expr = i;
            let mut depth = 1usize;
            while i < n && depth > 0 {
                match b[i] {
                    b'{' => depth += 1,
                    b'}' => depth -= 1,
                    b'\n' if !triple => break,
                    _ => {}
                }
                if depth == 0 {
                    break;
                }
                i += 1;
            }
            push(out, expr, i, Tok::Plain);
            if i < n && b[i] == b'}' {
                push(out, i, i + 1, Tok::Interp);
                i += 1;
            }
            run = i;
            continue;
        }
        if ch == q {
            if triple {
                if i + 2 < n && b[i + 1] == q && b[i + 2] == q {
                    i += 3;
                    flush(out, run, i);
                    return i;
                }
            } else {
                i += 1;
                flush(out, run, i);
                return i;
            }
        }
        i += 1;
    }
    flush(out, run, i.min(n));
    i.min(n)
}

fn escape_len(src: &str, at: usize) -> usize {
    let b = src.as_bytes();
    let n = b.len();
    if at + 1 >= n {
        return 1;
    }
    match b[at + 1] {
        b'x' => 4.min(n - at),
        b'u' => 6.min(n - at),
        b'U' => 10.min(n - at),
        b'N' => {
            // \N{GREEK SMALL LETTER ALPHA}
            let mut i = at + 2;
            if i < n && b[i] == b'{' {
                while i < n && b[i] != b'}' {
                    i += 1;
                }
                (i + 1).min(n) - at
            } else {
                2
            }
        }
        c if c.is_ascii_digit() => {
            let mut i = at + 1;
            while i < n && i < at + 4 && b[i].is_ascii_digit() {
                i += 1;
            }
            i - at
        }
        _ => 2,
    }
}

/// Byte offsets of the brackets that are *code*, not text. Used for match
/// highlighting so a `(` inside a string or comment is ignored.
pub fn code_brackets(spans: &[Span], src: &str) -> Vec<(usize, u8)> {
    let b = src.as_bytes();
    let mut v = Vec::new();
    for s in spans {
        if matches!(s.tok, Tok::Str | Tok::Comment | Tok::Escape) {
            continue;
        }
        for (off, ch) in b[s.start..s.end].iter().enumerate() {
            if matches!(ch, b'(' | b')' | b'[' | b']' | b'{' | b'}') {
                v.push((s.start + off, *ch));
            }
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toks(src: &str) -> Vec<(&str, Tok)> {
        lex(src)
            .into_iter()
            .filter(|s| !src[s.start..s.end].trim().is_empty())
            // Adjacent plain spans are merged, whitespace included.
            .map(|s| (src[s.start..s.end].trim(), s.tok))
            .collect()
    }

    /// Whatever is typed, the spans must tile the source exactly: the layout
    /// step relies on it and would otherwise drop or duplicate text.
    #[test]
    fn spans_cover_the_source_exactly() {
        for src in [
            "",
            "x",
            "def f(a, b=2):\n    return a + b  # sum\n",
            "s = 'unterminated\nnext = 1",
            "f\"{a!r:>{w}} {{literal}}\"",
            "'''doc\nstring''' + r'\\d+' + b\"\\x00\"",
            "é = 'ñ'  # ünïcode",
            "@decorator.with_args(1)\nclass A(B): pass",
            "0x1F 1_000 3.14e-2 2j .5",
            "\"\"\"never closed",
            "a @ b",
        ] {
            let spans = lex(src);
            let mut pos = 0;
            for s in &spans {
                assert_eq!(s.start, pos, "gap or overlap in {src:?}");
                assert!(s.end > s.start);
                assert!(src.is_char_boundary(s.start) && src.is_char_boundary(s.end));
                pos = s.end;
            }
            assert_eq!(pos, src.len(), "tail not covered in {src:?}");
        }
    }

    #[test]
    fn classifies_definitions_keywords_and_builtins() {
        let t = toks("def area(self, r):\n    return len(r)");
        assert_eq!(t[0], ("def", Tok::Keyword));
        assert_eq!(t[1], ("area", Tok::DefName));
        assert!(t.contains(&("self", Tok::SelfArg)));
        assert!(t.contains(&("return", Tok::Keyword)));
        assert!(t.contains(&("len", Tok::Builtin)));
        assert!(toks("class Shape:").contains(&("Shape", Tok::ClassName)));
    }

    #[test]
    fn strings_comments_numbers() {
        assert_eq!(toks("# hi"), vec![("# hi", Tok::Comment)]);
        assert_eq!(toks("'a#b'"), vec![("'a#b'", Tok::Str)]);
        assert_eq!(toks("rb'\\d'"), vec![("rb'\\d'", Tok::Str)]);
        assert!(toks("'a\\nb'").contains(&("\\n", Tok::Escape)));
        assert_eq!(toks("0xFF"), vec![("0xFF", Tok::Number)]);
        assert_eq!(toks("1.5e-3"), vec![("1.5e-3", Tok::Number)]);
    }

    #[test]
    fn fstring_expressions_are_code() {
        let t = toks("f'{name} ok'");
        assert!(t.contains(&("{", Tok::Interp)));
        assert!(t.contains(&("name", Tok::Plain)));
        assert!(t.contains(&("}", Tok::Interp)));
    }

    #[test]
    fn decorator_versus_matmul() {
        assert_eq!(toks("@property")[0], ("@property", Tok::Decorator));
        assert!(toks("a @ b").contains(&("@", Tok::Operator)));
    }

    #[test]
    fn an_unterminated_string_stops_at_the_line_end() {
        let t = toks("s = 'oops\nx = 1");
        assert!(t.contains(&("x", Tok::Plain)));
        assert!(t.contains(&("1", Tok::Number)));
    }

    #[test]
    fn brackets_inside_strings_are_not_code() {
        let src = "f('(') # )";
        let b = code_brackets(&lex(src), src);
        assert_eq!(b.iter().map(|(i, _)| *i).collect::<Vec<_>>(), vec![1, 5]);
    }
}
