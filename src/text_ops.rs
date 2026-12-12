//! Editing primitives. Everything here is pure: it takes the buffer and a
//! char-indexed selection, mutates the buffer, and returns the new selection.
//! egui owns the caret, so the caret is always put back explicitly afterwards.

pub const INDENT: usize = 4;

/// How typing behaves in a language.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rules {
    /// What starts a line comment, if the language has line comments.
    pub comment: Option<&'static str>,
    /// Whether a line ending in `:` opens an indented block, and a line such
    /// as `return` ends one. True of Python only.
    pub colon_blocks: bool,
}

impl Rules {
    pub const PYTHON: Rules = Rules {
        comment: Some("#"),
        colon_blocks: true,
    };
}

pub fn char_to_byte(s: &str, ci: usize) -> usize {
    match s.char_indices().nth(ci) {
        Some((b, _)) => b,
        None => s.len(),
    }
}

pub fn byte_to_char(s: &str, bi: usize) -> usize {
    s[..bi.min(s.len())].chars().count()
}

pub fn line_start(s: &str, bi: usize) -> usize {
    s[..bi].rfind('\n').map(|i| i + 1).unwrap_or(0)
}

pub fn line_end(s: &str, bi: usize) -> usize {
    s[bi..].find('\n').map(|i| bi + i).unwrap_or(s.len())
}

pub fn indent_of(line: &str) -> String {
    line.chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect()
}

/// 1-based line and column of a char offset, plus the line's byte range.
pub fn locate(s: &str, ci: usize) -> (usize, usize) {
    let b = char_to_byte(s, ci);
    let line = s[..b].matches('\n').count() + 1;
    let col = s[line_start(s, b)..b].chars().count() + 1;
    (line, col)
}

fn opener_of(c: char) -> Option<char> {
    match c {
        ')' => Some('('),
        ']' => Some('['),
        '}' => Some('{'),
        _ => None,
    }
}

pub fn closer_of(c: char) -> Option<char> {
    match c {
        '(' => Some(')'),
        '[' => Some(']'),
        '{' => Some('}'),
        '"' => Some('"'),
        '\'' => Some('\''),
        _ => None,
    }
}

/// Enter: carry the indent down, add one level after `:`, and open a block
/// when pressed between a bracket pair.
pub fn smart_newline(text: &mut String, cur: usize, rules: &Rules) -> usize {
    let b = char_to_byte(text, cur);
    let ls = line_start(text, b);
    let prefix = &text[ls..b];
    let indent = indent_of(prefix);
    let trimmed = prefix.trim_end();

    let prev = text[..b].chars().next_back();
    let next = text[b..].chars().next();
    let between_pair = match (prev, next) {
        (Some(p), Some(n)) => closer_of(p) == Some(n) && opener_of(n).is_some(),
        _ => false,
    };

    if between_pair {
        let inner = format!("\n{indent}{sp}\n{indent}", sp = " ".repeat(INDENT));
        text.insert_str(b, &inner);
        return cur + 1 + indent.chars().count() + INDENT;
    }

    let mut add = String::from("\n");
    add.push_str(&indent);
    // Look past a trailing comment to the code that ends the line.
    let code = match rules.comment {
        Some(marker) => trimmed.split(marker).next().unwrap_or(""),
        None => trimmed,
    }
    .trim_end();
    if !rules.colon_blocks {
        // Only Python is laid out by colons and block-ending statements.
    } else if code.ends_with(':') {
        add.push_str(&" ".repeat(INDENT));
    } else if ends_block(code.trim_start())
        && indent.len() >= INDENT
        && indent.chars().all(|c| c == ' ')
    {
        // `return`, `pass`, `break`… end the block: step back out one level.
        for _ in 0..INDENT {
            add.pop();
        }
    }
    text.insert_str(b, &add);
    cur + add.chars().count()
}

fn ends_block(stmt: &str) -> bool {
    ["return", "pass", "break", "continue", "raise"]
        .iter()
        .any(|kw| {
            stmt.strip_prefix(kw).is_some_and(|rest| {
                rest.chars()
                    .next()
                    .is_none_or(|c| !(c.is_alphanumeric() || c == '_'))
            })
        })
}

/// Occurrences of `q` in `s` that are not escaped by a backslash.
fn unescaped(s: &str, q: char) -> usize {
    let mut n = 0;
    let mut esc = false;
    for c in s.chars() {
        if esc {
            esc = false;
        } else if c == '\\' {
            esc = true;
        } else if c == q {
            n += 1;
        }
    }
    n
}

/// Tab. With a selection spanning lines, indents the block; otherwise inserts
/// spaces up to the next tab stop so columns always line up.
pub fn indent(text: &mut String, sel: (usize, usize)) -> (usize, usize) {
    let (a, z) = norm(sel);
    if a != z && spans_lines(text, a, z) {
        return shift_lines(text, (a, z), true);
    }
    let b = char_to_byte(text, a);
    let col = text[line_start(text, b)..b].chars().count();
    let n = INDENT - (col % INDENT);
    let pad = " ".repeat(n);
    let bz = char_to_byte(text, z);
    text.replace_range(b..bz, &pad);
    let c = a + n;
    (c, c)
}

pub fn dedent(text: &mut String, sel: (usize, usize)) -> (usize, usize) {
    shift_lines(text, norm(sel), false)
}

fn spans_lines(text: &str, a: usize, z: usize) -> bool {
    let (ba, bz) = (char_to_byte(text, a), char_to_byte(text, z));
    text[ba..bz].contains('\n')
}

fn shift_lines(text: &mut String, sel: (usize, usize), add: bool) -> (usize, usize) {
    let (a, z) = sel;
    let ba = char_to_byte(text, a);
    let bz = char_to_byte(text, z);
    let first = line_start(text, ba);
    let last = line_end(text, bz);
    let block = text[first..last].to_string();
    let pad = " ".repeat(INDENT);
    let mut out = String::with_capacity(block.len() + 16);
    let mut delta_first = 0isize;
    let mut delta_total = 0isize;
    for (i, line) in block.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        if add {
            if line.trim().is_empty() {
                out.push_str(line);
                continue;
            }
            out.push_str(&pad);
            out.push_str(line);
            if i == 0 {
                delta_first = INDENT as isize;
            }
            delta_total += INDENT as isize;
        } else {
            let strip = line.chars().take(INDENT).take_while(|c| *c == ' ').count();
            let strip = if strip == 0 && line.starts_with('\t') {
                1
            } else {
                strip
            };
            out.push_str(&line[strip..]);
            if i == 0 {
                delta_first = -(strip as isize);
            }
            delta_total -= strip as isize;
        }
    }
    text.replace_range(first..last, &out);
    let a2 = (a as isize + delta_first).max(byte_to_char(text, first) as isize) as usize;
    let z2 = (z as isize + delta_total).max(a2 as isize) as usize;
    (a2, z2)
}

/// Ctrl+/ — comment or uncomment the touched lines as a block, aligned to the
/// shallowest line so the comment column stays stable.
/// The longest run of characters that `a` and `b` both begin with.
fn shared_start<'a>(a: &'a str, b: &str) -> &'a str {
    let end = a
        .char_indices()
        .zip(b.chars())
        .find(|((_, x), y)| x != y)
        .map_or(a.len().min(b.len()), |((i, _), _)| i);
    &a[..end]
}

pub fn toggle_comment(text: &mut String, sel: (usize, usize), rules: &Rules) -> (usize, usize) {
    let (a, z) = norm(sel);
    let Some(marker) = rules.comment else {
        return (a, z);
    };
    let first = line_start(text, char_to_byte(text, a));
    let last = line_end(text, char_to_byte(text, z));
    let block = text[first..last].to_string();
    let lines: Vec<&str> = block.split('\n').collect();
    let meaningful: Vec<&&str> = lines.iter().filter(|l| !l.trim().is_empty()).collect();
    if meaningful.is_empty() {
        return (a, z);
    }
    let all_commented = meaningful
        .iter()
        .all(|l| l.trim_start().starts_with(marker));
    // The marker goes where the indent the lines share ends. Taken from the
    // whitespace itself and not from a count of bytes, so that it falls
    // between characters even when lines are indented with different ones.
    let col = meaningful
        .iter()
        .map(|l| &l[..l.len() - l.trim_start().len()])
        .reduce(shared_start)
        .map_or(0, str::len);

    let mut out = String::with_capacity(block.len() + lines.len() * 2);
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        if line.trim().is_empty() {
            out.push_str(line);
            continue;
        }
        if all_commented {
            let at = line.find(marker).unwrap_or(0);
            let rest = &line[at + marker.len()..];
            let rest = rest.strip_prefix(' ').unwrap_or(rest);
            out.push_str(&line[..at]);
            out.push_str(rest);
        } else {
            out.push_str(&line[..col]);
            out.push_str(marker);
            out.push(' ');
            out.push_str(&line[col..]);
        }
    }
    text.replace_range(first..last, &out);
    let end = byte_to_char(text, first + out.len());
    (byte_to_char(text, first), end)
}

pub fn duplicate_line(text: &mut String, cur: usize) -> usize {
    let b = char_to_byte(text, cur);
    let ls = line_start(text, b);
    let le = line_end(text, b);
    let line = text[ls..le].to_string();
    text.insert_str(le, &format!("\n{line}"));
    cur + line.chars().count() + 1
}

pub fn move_line(text: &mut String, cur: usize, up: bool) -> usize {
    let b = char_to_byte(text, cur);
    let ls = line_start(text, b);
    let le = line_end(text, b);
    if up {
        if ls == 0 {
            return cur;
        }
        let ps = line_start(text, ls - 1);
        let line = text[ls..le].to_string();
        let prev = text[ps..ls - 1].to_string();
        text.replace_range(ps..le, &format!("{line}\n{prev}"));
        cur - (prev.chars().count() + 1)
    } else {
        if le >= text.len() {
            return cur;
        }
        let ne = line_end(text, le + 1);
        let line = text[ls..le].to_string();
        let next = text[le + 1..ne].to_string();
        text.replace_range(ls..ne, &format!("{next}\n{line}"));
        cur + next.chars().count() + 1
    }
}

/// Backspace inside leading whitespace removes a whole indent level.
pub fn smart_backspace(text: &mut String, cur: usize) -> Option<usize> {
    let b = char_to_byte(text, cur);
    let ls = line_start(text, b);
    let prefix = &text[ls..b];
    if prefix.is_empty() || !prefix.chars().all(|c| c == ' ') {
        return None;
    }
    let col = prefix.len();
    let back = if col.is_multiple_of(INDENT) {
        INDENT
    } else {
        col % INDENT
    };
    text.replace_range(b - back..b, "");
    Some(cur - back)
}

/// Types `ch`, closing brackets and quotes automatically, wrapping any
/// selection instead of replacing it.
pub fn type_char(text: &mut String, sel: (usize, usize), ch: char) -> (usize, usize) {
    let (a, z) = norm(sel);
    let ba = char_to_byte(text, a);
    let bz = char_to_byte(text, z);

    // Typing a closer where one was auto-inserted just steps over it.
    if a == z && matches!(ch, ')' | ']' | '}' | '"' | '\'') && text[ba..].starts_with(ch) {
        return (a + 1, a + 1);
    }

    if let Some(close) = closer_of(ch) {
        if a != z {
            let inner = text[ba..bz].to_string();
            text.replace_range(ba..bz, &format!("{ch}{inner}{close}"));
            return (a + 1, z + 1);
        }
        let next = text[bz..].chars().next();
        let quote = ch == '"' || ch == '\'';
        let pair_ok = if quote {
            let before = &text[line_start(text, ba)..ba];
            // Third quote in a row opens a docstring: close it with three.
            let two = format!("{ch}{ch}");
            if before.ends_with(&two)
                && !before.ends_with(&format!("{two}{ch}"))
                && next != Some(ch)
            {
                text.insert_str(ba, &format!("{ch}{two}{ch}"));
                return (a + 1, a + 1);
            }
            // An odd count means this quote is closing a string, not opening one.
            let closing = unescaped(before, ch) % 2 == 1;
            let word: Vec<char> = before
                .chars()
                .rev()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            let prefix =
                !word.is_empty() && word.len() <= 2 && word.iter().all(|c| "rRbBuUfF".contains(*c));
            // Don't pair a quote glued to a word (the apostrophe in "don't").
            let glued = !word.is_empty() && !prefix;
            !closing && !glued && next.is_none_or(|n| !n.is_alphanumeric() && n != '_')
        } else {
            next.is_none_or(|n| !n.is_alphanumeric() && n != '_')
        };
        if pair_ok {
            text.replace_range(ba..bz, &format!("{ch}{close}"));
            return (a + 1, a + 1);
        }
    }

    let s = ch.to_string();
    text.replace_range(ba..bz, &s);
    (a + 1, a + 1)
}

/// Deleting the opening half of an empty pair takes the closer with it.
pub fn backspace_pair(text: &mut String, cur: usize) -> Option<usize> {
    let b = char_to_byte(text, cur);
    let prev = text[..b].chars().next_back()?;
    let next = text[b..].chars().next()?;
    if closer_of(prev) == Some(next) {
        let pb = b - prev.len_utf8();
        let nb = b + next.len_utf8();
        text.replace_range(pb..nb, "");
        return Some(cur - 1);
    }
    None
}

pub fn norm(sel: (usize, usize)) -> (usize, usize) {
    if sel.0 <= sel.1 { sel } else { (sel.1, sel.0) }
}

/// The partner of the bracket at (or just before) the caret, as byte offsets.
pub fn bracket_match(brackets: &[(usize, u8)], caret_byte: usize) -> Option<(usize, usize)> {
    let idx = brackets
        .iter()
        .position(|(b, _)| *b == caret_byte)
        .or_else(|| {
            brackets
                .iter()
                .position(|(b, _)| caret_byte > 0 && *b == caret_byte - 1)
        })?;
    let (pos, ch) = brackets[idx];
    let (forward, target) = match ch {
        b'(' => (true, b')'),
        b'[' => (true, b']'),
        b'{' => (true, b'}'),
        b')' => (false, b'('),
        b']' => (false, b'['),
        b'}' => (false, b'{'),
        _ => return None,
    };
    let mut depth = 0i32;
    if forward {
        for &(p, c) in &brackets[idx..] {
            if c == ch {
                depth += 1;
            } else if c == target {
                depth -= 1;
                if depth == 0 {
                    return Some((pos, p));
                }
            }
        }
    } else {
        for &(p, c) in brackets[..=idx].iter().rev() {
            if c == ch {
                depth += 1;
            } else if c == target {
                depth -= 1;
                if depth == 0 {
                    return Some((p, pos));
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commenting_lines_indented_with_different_spaces_splits_no_character() {
        // The first line starts with an ideographic space, three bytes long.
        // The second starts with two ordinary spaces and then one of those.
        let original = "\u{3000}a = 1\n  \u{3000}b = 2";
        let mut text = original.to_string();
        let all = (0, text.chars().count());

        toggle_comment(&mut text, all, &Rules::PYTHON);
        // The lines share no indent, so the marker goes at the very start.
        assert_eq!(text, "# \u{3000}a = 1\n#   \u{3000}b = 2");

        let all = (0, text.chars().count());
        toggle_comment(&mut text, all, &Rules::PYTHON);
        assert_eq!(text, original);
    }

    /// Runs `f` on text where `|` marks the caret, and renders the result the
    /// same way so expectations read like what you'd see on screen.
    fn at(src: &str, f: impl FnOnce(&mut String, usize) -> usize) -> String {
        let cur = src.chars().position(|c| c == '|').unwrap();
        let mut text: String = src.replace('|', "");
        let c = f(&mut text, cur);
        let b = char_to_byte(&text, c);
        text.insert(b, '|');
        text
    }

    fn python_newline(text: &mut String, cur: usize) -> usize {
        smart_newline(text, cur, &Rules::PYTHON)
    }

    /// A language with braces and `//` comments, such as Java or Rust.
    const BRACES: Rules = Rules {
        comment: Some("//"),
        colon_blocks: false,
    };

    #[test]
    fn comments_use_the_languages_own_marker() {
        let mut t = "    int a = 1;\n        int b = 2;".to_string();
        let n = t.chars().count();
        toggle_comment(&mut t, (0, n), &BRACES);
        assert_eq!(t, "    // int a = 1;\n    //     int b = 2;");
        let n = t.chars().count();
        toggle_comment(&mut t, (0, n), &BRACES);
        assert_eq!(t, "    int a = 1;\n        int b = 2;");

        // In a language with no line comments nothing happens.
        let none = Rules {
            comment: None,
            colon_blocks: false,
        };
        let mut t = "{\"a\": 1}".to_string();
        assert_eq!(toggle_comment(&mut t, (0, 3), &none), (0, 3));
        assert_eq!(t, "{\"a\": 1}");
    }

    #[test]
    fn a_colon_opens_a_block_only_where_the_language_says_so() {
        let braces = |t: &mut String, c: usize| smart_newline(t, c, &BRACES);
        assert_eq!(at("    case 1:|", braces), "    case 1:\n    |");
        assert_eq!(at("    return x;|", braces), "    return x;\n    |");
        assert_eq!(at("    return|", braces), "    return\n    |");
        // Brackets still open a block in every language.
        assert_eq!(at("void f() {|}", braces), "void f() {\n    |\n}");
        // A `#` is not a comment here, so it does not hide the end of the line.
        assert_eq!(at("    x = a # b:|", braces), "    x = a # b:\n    |");
        // Python is unchanged, and its comments are still looked past.
        assert_eq!(
            at("    if x:  # why|", python_newline),
            "    if x:  # why\n        |"
        );
    }

    fn typed(src: &str, keys: &str) -> String {
        at(src, |t, mut c| {
            for ch in keys.chars() {
                c = type_char(t, (c, c), ch).1;
            }
            c
        })
    }

    #[test]
    fn newline_keeps_indent_and_opens_blocks() {
        assert_eq!(at("    x = 1|", python_newline), "    x = 1\n    |");
        assert_eq!(at("def f():|", python_newline), "def f():\n    |");
        assert_eq!(
            at("    if x:  # why|", python_newline),
            "    if x:  # why\n        |"
        );
    }

    #[test]
    fn newline_steps_out_after_block_enders() {
        assert_eq!(at("    return x|", python_newline), "    return x\n|");
        assert_eq!(at("        pass|", python_newline), "        pass\n    |");
        assert_eq!(
            at("    returned = 1|", python_newline),
            "    returned = 1\n    |"
        );
    }

    #[test]
    fn newline_between_brackets_opens_a_block() {
        assert_eq!(at("x = [|]", python_newline), "x = [\n    |\n]");
    }

    #[test]
    fn brackets_pair_and_step_over() {
        assert_eq!(typed("print|", "("), "print(|)");
        assert_eq!(typed("print|", "()"), "print()|");
        assert_eq!(typed("x = |", "[1]"), "x = [1]|");
        // No pairing when it would swallow the next word.
        assert_eq!(typed("|name", "("), "(|name");
    }

    #[test]
    fn quotes_behave_inside_and_outside_strings() {
        assert_eq!(typed("x = |", "\""), "x = \"|\"");
        assert_eq!(typed("x = |", "\"hi\""), "x = \"hi\"|");
        assert_eq!(typed("x = f|", "\"a {b}!\""), "x = f\"a {b}!\"|");
        assert_eq!(typed("# don|", "'t"), "# don't|");
        assert_eq!(typed("|", "\"\"\""), "\"\"\"|\"\"\"");
        assert_eq!(typed("|", "\"\"\"doc\"\"\""), "\"\"\"doc\"\"\"|");
    }

    #[test]
    fn wrapping_a_selection() {
        let mut t = "hello".to_string();
        let sel = type_char(&mut t, (0, 5), '(');
        assert_eq!(t, "(hello)");
        assert_eq!(sel, (1, 6));
    }

    #[test]
    fn tab_and_shift_tab() {
        let mut t = "ab".to_string();
        assert_eq!(indent(&mut t, (1, 1)), (4, 4));
        assert_eq!(t, "a   b");

        let mut t = "a\nb\n\nc".to_string();
        let sel = indent(&mut t, (0, 6));
        assert_eq!(t, "    a\n    b\n\n    c");
        let _ = dedent(&mut t, sel);
        assert_eq!(t, "a\nb\n\nc");
    }

    #[test]
    fn backspace_removes_an_indent_level_or_an_empty_pair() {
        assert_eq!(
            at("        |x", |t, c| smart_backspace(t, c).unwrap()),
            "    |x"
        );
        assert_eq!(
            at("      |x", |t, c| smart_backspace(t, c).unwrap()),
            "    |x"
        );
        assert!(smart_backspace(&mut "ab".to_string(), 1).is_none());
        assert_eq!(at("f(|)", |t, c| backspace_pair(t, c).unwrap()), "f|");
    }

    #[test]
    fn comments_toggle_as_a_block() {
        let mut t = "    a = 1\n        b = 2".to_string();
        let n = t.chars().count();
        toggle_comment(&mut t, (0, n), &Rules::PYTHON);
        assert_eq!(t, "    # a = 1\n    #     b = 2");
        let n = t.chars().count();
        toggle_comment(&mut t, (0, n), &Rules::PYTHON);
        assert_eq!(t, "    a = 1\n        b = 2");
    }

    #[test]
    fn lines_move_and_duplicate() {
        assert_eq!(at("a\nb|\nc", |t, c| move_line(t, c, true)), "b|\na\nc");
        assert_eq!(at("a\nb|\nc", |t, c| move_line(t, c, false)), "a\nc\nb|");
        assert_eq!(at("a|\nb", |t, c| move_line(t, c, true)), "a|\nb");
        assert_eq!(at("a\nb|", |t, c| move_line(t, c, false)), "a\nb|");
        assert_eq!(at("x|y\nz", duplicate_line), "xy\nx|y\nz");
    }

    #[test]
    fn positions_are_char_based() {
        assert_eq!(locate("é\nab", 3), (2, 2));
        assert_eq!(char_to_byte("éa", 1), 2);
        assert_eq!(byte_to_char("éa", 2), 1);
    }

    #[test]
    fn bracket_partner() {
        let src = "f(a[1], (b))";
        let br: Vec<(usize, u8)> = src
            .bytes()
            .enumerate()
            .filter(|(_, b)| b"()[]{}".contains(b))
            .collect();
        assert_eq!(bracket_match(&br, 1), Some((1, 11)));
        assert_eq!(bracket_match(&br, 12), Some((1, 11)));
        assert_eq!(bracket_match(&br, 3), Some((3, 5)));
        assert_eq!(bracket_match(&br, 0), None);
    }
}
