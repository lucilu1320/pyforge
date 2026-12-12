//! Colours for the small settings files a project keeps beside its code:
//! `.env`, `.gitignore`, `pyproject.toml`, `setup.cfg`, `requirements.txt`,
//! a `Dockerfile`. The bundled grammars know none of these. They are all read
//! a line at a time, so a tokenizer for them is short, and like the Python
//! one it never fails: its spans cover the text with no gaps or overlaps,
//! whatever the text holds.

use crate::lexer::{Span, Tok};

/// The kinds of settings file, as far as colouring them differs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Flavour {
    /// `KEY=value` lines: `.env` and its relatives.
    Env,
    /// `[section]` and `key = value`: `.ini`, `.cfg`, `.gitconfig`.
    Ini,
    /// TOML: `pyproject.toml`, `Cargo.toml`, lock files written in it.
    Toml,
    /// One path pattern a line: `.gitignore`, `.gitattributes`, `CODEOWNERS`.
    Paths,
    /// What pip installs: `requirements.txt`.
    Requirements,
    /// A `Dockerfile`.
    Docker,
}

impl Flavour {
    /// The flavour of a file, going by its name.
    pub fn of(name: &str) -> Option<Flavour> {
        let name = name.to_lowercase();
        let ending = name.rsplit_once('.').map_or("", |(_, ending)| ending);
        Some(match name.as_str() {
            ".envrc" => Flavour::Env,
            ".editorconfig" | ".gitconfig" | ".gitmodules" | ".npmrc" | ".flake8" | ".pylintrc"
            | ".coveragerc" | ".git" => Flavour::Ini,
            "cargo.lock" | "poetry.lock" | "uv.lock" | "pipfile" => Flavour::Toml,
            ".gitignore"
            | ".dockerignore"
            | ".npmignore"
            | ".prettierignore"
            | ".eslintignore"
            | ".ignore"
            | ".gitattributes"
            | ".git-blame-ignore-revs"
            | "codeowners" => Flavour::Paths,
            "dockerfile" | "containerfile" => Flavour::Docker,
            _ if name == ".env" || name.starts_with(".env.") || ending == "env" => Flavour::Env,
            _ if matches!(ending, "ini" | "cfg" | "conf") => Flavour::Ini,
            _ if ending == "toml" => Flavour::Toml,
            _ if ending == "txt"
                && (name.starts_with("requirements") || name.starts_with("constraints")) =>
            {
                Flavour::Requirements
            }
            _ if name.starts_with("dockerfile.") || ending == "dockerfile" => Flavour::Docker,
            _ => return None,
        })
    }

    /// The flavour a Markdown code block asks for by the word after its fence.
    pub fn of_fence(word: &str) -> Option<Flavour> {
        Some(match word.to_lowercase().as_str() {
            "toml" => Flavour::Toml,
            "ini" | "cfg" | "conf" | "editorconfig" | "gitconfig" => Flavour::Ini,
            "env" | "dotenv" => Flavour::Env,
            "gitignore" | "ignore" | "gitattributes" | "dockerignore" => Flavour::Paths,
            "requirements" | "pip-requirements" => Flavour::Requirements,
            "dockerfile" | "docker" => Flavour::Docker,
            _ => return None,
        })
    }

    /// The flavour's name as shown to the user.
    pub fn label(self) -> &'static str {
        match self {
            Flavour::Env => "Environment",
            Flavour::Ini => "INI",
            Flavour::Toml => "TOML",
            Flavour::Paths => "Path Rules",
            Flavour::Requirements => "Requirements",
            Flavour::Docker => "Dockerfile",
        }
    }
}

/// The spans made so far. Whatever is not named is filled in as plain text,
/// so that nothing is left uncovered and nothing is covered twice.
struct Out {
    spans: Vec<Span>,
    at: usize,
}

impl Out {
    /// Marks `from..to` as `tok`. Text passed over on the way is plain.
    fn put(&mut self, from: usize, to: usize, tok: Tok) {
        let from = from.max(self.at);
        if to <= from {
            return;
        }
        self.fill(from);
        self.push(from, to, tok);
    }

    /// Makes everything up to `to` plain text.
    fn fill(&mut self, to: usize) {
        if to > self.at {
            self.push(self.at, to, Tok::Plain);
        }
    }

    fn push(&mut self, start: usize, end: usize, tok: Tok) {
        match self.spans.last_mut() {
            Some(last) if last.tok == tok && last.end == start => last.end = end,
            _ => self.spans.push(Span { start, end, tok }),
        }
        self.at = end;
    }
}

/// What carries over from one line to the next.
#[derive(Default)]
struct State {
    /// In TOML, the mark that will close the string a line above left open.
    open_string: Option<&'static str>,
    /// In a Dockerfile, whether the line above ended by saying it goes on.
    continued: bool,
}

/// One line and where it starts in the whole text.
#[derive(Clone, Copy)]
struct Line<'a> {
    body: &'a str,
    base: usize,
}

impl Line<'_> {
    /// How many bytes of white space the line starts with.
    fn lead(&self) -> usize {
        self.body.len() - self.body.trim_start().len()
    }

    fn put(&self, out: &mut Out, from: usize, to: usize, tok: Tok) {
        out.put(self.base + from, self.base + to, tok);
    }

    /// Makes the rest of the line, from `from`, one span.
    fn rest(&self, out: &mut Out, from: usize, tok: Tok) {
        self.put(out, from, self.body.len(), tok);
    }
}

/// How notes are written in a kind of file.
#[derive(Clone, Copy)]
struct Notes {
    /// The characters that start a note.
    marks: &'static [char],
    /// Whether one starts a note wherever it stands. Otherwise only after
    /// white space, so that `COLOR=#ff0000` keeps its value.
    anywhere: bool,
}

const HASH: Notes = Notes {
    marks: &['#'],
    anywhere: false,
};

/// The two marks that open and close a TOML string of several lines.
const THREE_DOUBLE: &str = "\"\"\"";
const THREE_SINGLE: &str = "\'\'\'";

/// The token kinds of `text`, as spans that cover it exactly.
pub fn lex(flavour: Flavour, text: &str) -> Vec<Span> {
    let mut out = Out {
        spans: Vec::new(),
        at: 0,
    };
    let mut state = State::default();
    let mut base = 0;
    for whole in text.split_inclusive('\n') {
        let line = Line {
            body: whole.trim_end_matches(['\n', '\r']),
            base,
        };
        match flavour {
            Flavour::Env => env_line(line, &mut out),
            Flavour::Ini => ini_line(line, &mut out),
            Flavour::Toml => toml_line(line, &mut out, &mut state),
            Flavour::Paths => paths_line(line, &mut out),
            Flavour::Requirements => requirements_line(line, &mut out),
            Flavour::Docker => docker_line(line, &mut out, &mut state),
        }
        base += whole.len();
    }
    out.fill(text.len());
    out.spans
}

/// `export KEY=value  # note`
fn env_line(line: Line<'_>, out: &mut Out) {
    let body = line.body;
    let mut at = line.lead();
    if body[at..].starts_with('#') {
        return line.rest(out, at, Tok::Comment);
    }
    if let Some(after) = body[at..].strip_prefix("export")
        && after.starts_with(char::is_whitespace)
    {
        line.put(out, at, at + "export".len(), Tok::Keyword);
        at = body.len() - after.trim_start().len();
    }
    match body[at..].find('=') {
        Some(equals) => {
            let name = body[at..at + equals].trim_end();
            if !name.is_empty() && !name.contains(char::is_whitespace) {
                line.put(out, at, at + name.len(), Tok::DefName);
            }
            value(line, out, at + equals + 1, HASH, true, None);
        }
        None => value(line, out, at, HASH, true, None),
    }
}

/// `[section]`, `key = value`, `key: value`, and notes after `#` or `;`.
fn ini_line(line: Line<'_>, out: &mut Out) {
    const NOTES: Notes = Notes {
        marks: &['#', ';'],
        anywhere: false,
    };
    let body = line.body;
    let at = line.lead();
    if body[at..].starts_with(['#', ';']) {
        return line.rest(out, at, Tok::Comment);
    }
    if body[at..].starts_with('[') {
        let after = heading(line, out, at);
        return value(line, out, after, NOTES, false, None);
    }
    // The name ends at the first `=`, or at a `:` that follows a single
    // word: `gitdir: /repo` has a name, `proxy_pass http://host` does not.
    let colon = body[at..]
        .find(':')
        .filter(|i| !body[at..at + i].trim_end().contains(char::is_whitespace));
    let equals = body[at..].find('=');
    let separator = match (colon, equals) {
        (Some(c), Some(e)) => Some(c.min(e)),
        (c, e) => c.or(e),
    };
    match separator {
        Some(i) if !body[at..at + i].trim().is_empty() => {
            let name = body[at..at + i].trim_end();
            line.put(out, at, at + name.len(), Tok::DefName);
            value(line, out, at + i + 1, NOTES, false, None);
        }
        _ => value(line, out, at, NOTES, false, None),
    }
}

/// Colours a `[heading]` that starts at `at`, with any quoted part of it as
/// a string. Returns where the heading ends.
fn heading(line: Line<'_>, out: &mut Out, at: usize) -> usize {
    let body = line.body;
    let mut at = at;
    loop {
        let rest = &body[at..];
        match rest.find([']', '"']) {
            None => {
                line.rest(out, at, Tok::ClassName);
                return body.len();
            }
            Some(i) if rest[i..].starts_with(']') => {
                // `[[name]]` closes twice.
                let close = if rest[i + 1..].starts_with(']') { 2 } else { 1 };
                line.put(out, at, at + i + close, Tok::ClassName);
                return at + i + close;
            }
            Some(i) => {
                line.put(out, at, at + i, Tok::ClassName);
                let end = closing_quote(body, at + i, '"');
                line.put(out, at + i, end, Tok::Str);
                at = end;
            }
        }
    }
}

/// TOML: tables, `key = value`, and strings that may run over several lines.
fn toml_line(line: Line<'_>, out: &mut Out, state: &mut State) {
    const NOTES: Notes = Notes {
        marks: &['#'],
        anywhere: true,
    };
    let body = line.body;
    // Still inside a string a line above left open.
    if let Some(close) = state.open_string {
        return match body.find(close) {
            Some(i) => {
                line.put(out, 0, i + close.len(), Tok::Str);
                state.open_string = None;
                value(line, out, i + close.len(), NOTES, false, Some(state));
            }
            None => line.rest(out, 0, Tok::Str),
        };
    }
    let at = line.lead();
    if body[at..].starts_with('#') {
        return line.rest(out, at, Tok::Comment);
    }
    // A table's heading stands alone on its line. A line that opens with a
    // bracket and goes on, or holds commas, is part of a list of values.
    if body[at..].starts_with('[') {
        let end = body[at..].rfind(']').map_or(body.len(), |i| at + i + 1);
        let after = body[end..].trim_start();
        if !body[at..end].contains(',') && (after.is_empty() || after.starts_with('#')) {
            let after = heading(line, out, at);
            return value(line, out, after, NOTES, false, Some(state));
        }
    }
    // The key ends at the first `=` outside quotes, if what stands before it
    // can be a key at all.
    let mut quote = None;
    let equals = body[at..].char_indices().find_map(|(i, c)| {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), _) if q == c => quote = None,
            (None, '=') => return Some(at + i),
            _ => {}
        }
        None
    });
    let key = equals.map(|e| body[at..e].trim_end()).filter(|key| {
        !key.is_empty()
            && key
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '"' | '\'' | ' '))
    });
    match (equals, key) {
        (Some(equals), Some(key)) => {
            line.put(out, at, at + key.len(), Tok::DefName);
            value(line, out, equals + 1, NOTES, false, Some(state));
        }
        _ => value(line, out, at, NOTES, false, Some(state)),
    }
}

/// A path, an exception to earlier lines if it starts with `!`, and after
/// the path whatever the file says about it.
fn paths_line(line: Line<'_>, out: &mut Out) {
    let body = line.body;
    let mut at = line.lead();
    if body[at..].starts_with('#') {
        return line.rest(out, at, Tok::Comment);
    }
    if body[at..].starts_with('!') {
        line.put(out, at, at + 1, Tok::Keyword);
        at += 1;
    }
    // The path ends at the first white space that is not escaped.
    let mut escaped = false;
    let end = body[at..].char_indices().find_map(|(i, c)| {
        let ends = c.is_whitespace() && !escaped;
        escaped = c == '\\' && !escaped;
        ends.then_some(at + i)
    });
    if let Some(end) = end {
        let said = body.len() - body[end..].trim_start().len();
        line.put(out, said, body.trim_end().len(), Tok::DefName);
    }
}

/// `name[extra]==1.2  # note`, or an option such as `-r other.txt`.
fn requirements_line(line: Line<'_>, out: &mut Out) {
    let body = line.body;
    let at = line.lead();
    if body[at..].starts_with('#') {
        return line.rest(out, at, Tok::Comment);
    }
    let word = |allowed: fn(char) -> bool| {
        body[at..]
            .find(|c: char| !allowed(c))
            .map_or(body.len(), |i| at + i)
    };
    if body[at..].starts_with('-') {
        let end = word(|c| !c.is_whitespace());
        line.put(out, at, end, Tok::Keyword);
        return value(line, out, end, HASH, false, None);
    }
    let end = word(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'));
    line.put(out, at, end, Tok::DefName);
    value(line, out, end, HASH, false, None);
}

/// The words that start a line of a Dockerfile.
const INSTRUCTIONS: [&str; 18] = [
    "from",
    "run",
    "cmd",
    "label",
    "maintainer",
    "expose",
    "env",
    "add",
    "copy",
    "entrypoint",
    "volume",
    "user",
    "workdir",
    "arg",
    "onbuild",
    "stopsignal",
    "healthcheck",
    "shell",
];

fn docker_line(line: Line<'_>, out: &mut Out, state: &mut State) {
    const NONE: Notes = Notes {
        marks: &[],
        anywhere: false,
    };
    let body = line.body;
    let mut at = line.lead();
    // A blank line or a note does not end a line that is being carried on.
    if body[at..].is_empty() {
        return;
    }
    if body[at..].starts_with('#') {
        return line.rest(out, at, Tok::Comment);
    }
    if !state.continued {
        let end = body[at..]
            .find(|c: char| !c.is_ascii_alphabetic())
            .map_or(body.len(), |i| at + i);
        if INSTRUCTIONS.contains(&body[at..end].to_ascii_lowercase().as_str()) {
            line.put(out, at, end, Tok::Keyword);
            at = end;
        }
    }
    value(line, out, at, NONE, true, None);
    state.continued = body.trim_end().ends_with('\\');
}

/// Colours what a line says after its name: quoted strings, a note, `$NAME`
/// where the file has such things, and a number or a word like `true`
/// standing by itself. `toml` is given for TOML, whose strings may be left
/// open at the end of a line.
fn value(
    line: Line<'_>,
    out: &mut Out,
    from: usize,
    notes: Notes,
    names: bool,
    mut toml: Option<&mut State>,
) {
    let body = line.body;
    let punctuation = |c: char| {
        matches!(
            c,
            '[' | ']' | '{' | '}' | '(' | ')' | ',' | '=' | '<' | '>' | '!' | '~' | ';' | '&' | '|'
        )
    };
    let mut at = from;
    while let Some(c) = body[at..].chars().next() {
        let next = at + c.len_utf8();
        if c.is_whitespace() {
            at = next;
        } else if notes.marks.contains(&c)
            && (notes.anywhere || at == 0 || body[..at].ends_with(char::is_whitespace))
        {
            return line.rest(out, at, Tok::Comment);
        } else if c == '"' || c == '\'' {
            let triple = if c == '"' { THREE_DOUBLE } else { THREE_SINGLE };
            if let Some(state) = toml.as_deref_mut()
                && body[at..].starts_with(triple)
            {
                match body[at + 3..].find(triple) {
                    Some(i) => {
                        line.put(out, at, at + 3 + i + 3, Tok::Str);
                        at += 3 + i + 3;
                    }
                    None => {
                        state.open_string = Some(triple);
                        return line.rest(out, at, Tok::Str);
                    }
                }
            } else {
                let end = closing_quote(body, at, c);
                line.put(out, at, end, Tok::Str);
                at = end;
            }
        } else if names && c == '$' && name_end(body, at) > next {
            let end = name_end(body, at);
            line.put(out, at, end, Tok::Builtin);
            at = end;
        } else if punctuation(c) {
            at = next;
        } else {
            // A word standing by itself.
            let end = body[next..]
                .find(|c: char| {
                    c.is_whitespace()
                        || matches!(c, '"' | '\'')
                        || punctuation(c)
                        || (notes.anywhere && notes.marks.contains(&c))
                })
                .map_or(body.len(), |i| next + i);
            let word = &body[at..end];
            if is_number(word) {
                line.put(out, at, end, Tok::Number);
            } else if is_constant(word) {
                line.put(out, at, end, Tok::Keyword);
            }
            at = end;
        }
    }
}

/// Where the string that opens at `at` with `quote` ends: after its closing
/// quote, or at the end of the line if it is never closed. Inside double
/// quotes a backslash takes the next character with it.
fn closing_quote(body: &str, at: usize, quote: char) -> usize {
    let mut escaped = false;
    for (i, c) in body[at + quote.len_utf8()..].char_indices() {
        if escaped {
            escaped = false;
        } else if c == '\\' && quote == '"' {
            escaped = true;
        } else if c == quote {
            return at + quote.len_utf8() + i + c.len_utf8();
        }
    }
    body.len()
}

/// Where the `$NAME` or `${NAME}` that starts at `at` ends.
fn name_end(body: &str, at: usize) -> usize {
    let rest = &body[at + 1..];
    if rest.starts_with('{') {
        return rest.find('}').map_or(body.len(), |i| at + 1 + i + 1);
    }
    rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .map_or(body.len(), |i| at + 1 + i)
}

/// Whether a word is a number, a version or a date: it starts with a digit
/// and holds nothing a number, version or date does not.
fn is_number(word: &str) -> bool {
    word.trim_start_matches(['+', '-'])
        .starts_with(|c: char| c.is_ascii_digit())
        && word.chars().all(|c| {
            c.is_ascii_hexdigit()
                || matches!(
                    c,
                    'x' | 'X' | 'o' | 'O' | '_' | '.' | ':' | '+' | '-' | 'T' | 'Z' | '*'
                )
        })
}

/// Whether a word is one of the fixed values settings files use.
fn is_constant(word: &str) -> bool {
    matches!(
        word.to_ascii_lowercase().as_str(),
        "true" | "false" | "yes" | "no" | "on" | "off" | "null" | "none"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The kind given to the first occurrence of `part` in `src`.
    fn kind_of(flavour: Flavour, src: &str, part: &str) -> Tok {
        let at = src
            .find(part)
            .unwrap_or_else(|| panic!("{part:?} is not in the text"));
        lex(flavour, src)
            .iter()
            .find(|s| s.start <= at && at < s.end)
            .map(|s| s.tok)
            .unwrap_or_else(|| panic!("nothing covers {part:?}"))
    }

    #[test]
    fn settings_files_are_known_by_their_names() {
        let cases: [(Flavour, &[&str]); 6] = [
            (
                Flavour::Env,
                &[
                    ".env",
                    ".env.sample",
                    ".env.local",
                    "prod.env",
                    ".envrc",
                    ".ENV",
                ],
            ),
            (
                Flavour::Ini,
                &[
                    "setup.cfg",
                    "tox.ini",
                    "app.conf",
                    ".editorconfig",
                    ".gitconfig",
                    ".gitmodules",
                    ".npmrc",
                    ".flake8",
                    ".pylintrc",
                    ".coveragerc",
                    ".git",
                ],
            ),
            (
                Flavour::Toml,
                &[
                    "pyproject.toml",
                    "Cargo.toml",
                    "Cargo.lock",
                    "poetry.lock",
                    "uv.lock",
                    "Pipfile",
                ],
            ),
            (
                Flavour::Paths,
                &[
                    ".gitignore",
                    ".dockerignore",
                    ".npmignore",
                    ".prettierignore",
                    ".gitattributes",
                    ".git-blame-ignore-revs",
                    "CODEOWNERS",
                ],
            ),
            (
                Flavour::Requirements,
                &[
                    "requirements.txt",
                    "requirements-dev.txt",
                    "constraints.txt",
                ],
            ),
            (
                Flavour::Docker,
                &[
                    "Dockerfile",
                    "Dockerfile.dev",
                    "app.dockerfile",
                    "Containerfile",
                ],
            ),
        ];
        for (flavour, names) in cases {
            for name in names {
                assert_eq!(Flavour::of(name), Some(flavour), "{name}");
            }
        }
        // Files with a grammar or a view of their own, and ones in a format
        // this does not know, are left to those.
        for name in [
            "main.py",
            "notes.txt",
            "data.json",
            "config.yaml",
            "yarn.lock",
            "package-lock.json",
            "Makefile",
            "environment.md",
        ] {
            assert_eq!(Flavour::of(name), None, "{name}");
        }
    }

    #[test]
    fn a_code_block_can_ask_for_a_flavour_by_name() {
        for (word, flavour) in [
            ("toml", Flavour::Toml),
            ("TOML", Flavour::Toml),
            ("ini", Flavour::Ini),
            ("cfg", Flavour::Ini),
            ("env", Flavour::Env),
            ("dotenv", Flavour::Env),
            ("gitignore", Flavour::Paths),
            ("dockerfile", Flavour::Docker),
            ("docker", Flavour::Docker),
        ] {
            assert_eq!(Flavour::of_fence(word), Some(flavour), "{word}");
        }
        assert_eq!(Flavour::of_fence("python"), None);
        assert_eq!(Flavour::of_fence(""), None);
    }

    #[test]
    fn every_flavour_has_a_name_to_show() {
        for flavour in [
            Flavour::Env,
            Flavour::Ini,
            Flavour::Toml,
            Flavour::Paths,
            Flavour::Requirements,
            Flavour::Docker,
        ] {
            assert!(!flavour.label().is_empty(), "{flavour:?}");
        }
        assert_eq!(Flavour::Toml.label(), "TOML");
        assert_eq!(Flavour::Docker.label(), "Dockerfile");
    }

    #[test]
    fn spans_cover_the_text_whatever_it_holds() {
        let awkward = [
            "",
            "\n",
            "=",
            "==\n=",
            "KEY",
            "KEY=\"never closed",
            "[",
            "[[",
            "[section",
            "x = \"\"\"",
            "x = '''\nstill a string",
            "!!!",
            "# only a comment",
            "a = 1\r\nb = 2\r\n",
            "ключ = \"значение\" # комментарий\n",
            "\tKEY\t=\tvalue\t#\tnote",
            "FROM\\\n",
            "$",
            "${",
            "-r",
            "pkg==",
            "'",
            "\"",
            "a=b=c=d",
            "   ",
        ];
        for flavour in [
            Flavour::Env,
            Flavour::Ini,
            Flavour::Toml,
            Flavour::Paths,
            Flavour::Requirements,
            Flavour::Docker,
        ] {
            for text in awkward {
                let spans = lex(flavour, text);
                let mut at = 0;
                for span in &spans {
                    assert_eq!(span.start, at, "{flavour:?} on {text:?}");
                    assert!(span.end > span.start, "{flavour:?} on {text:?}");
                    // Slicing would panic if a span split a character.
                    let _ = &text[span.start..span.end];
                    at = span.end;
                }
                assert_eq!(at, text.len(), "{flavour:?} on {text:?}");
            }
        }
    }

    #[test]
    fn an_env_file_shows_its_names_values_and_notes() {
        let src = "# database\nexport DB_URL=\"postgres://u:p@host/db\"  # main\nPORT=8080\nDEBUG=true\nNAME=plain value\nCOLOR=#ff0000\nQUOTED=\"a # b\"\n";
        let kind = |part| kind_of(Flavour::Env, src, part);
        assert_eq!(kind("# database"), Tok::Comment);
        assert_eq!(kind("export"), Tok::Keyword);
        assert_eq!(kind("DB_URL"), Tok::DefName);
        assert_eq!(kind("\"postgres"), Tok::Str);
        assert_eq!(kind("host/db\""), Tok::Str);
        assert_eq!(kind("# main"), Tok::Comment);
        assert_eq!(kind("PORT"), Tok::DefName);
        assert_eq!(kind("8080"), Tok::Number);
        assert_eq!(kind("true"), Tok::Keyword);
        assert_eq!(kind("plain value"), Tok::Plain);
        // A `#` is a note only at the start of a line or after a space.
        assert_eq!(kind("#ff0000"), Tok::Plain);
        assert_eq!(kind("# b\""), Tok::Str);
    }

    #[test]
    fn an_ini_file_shows_its_sections_names_and_values() {
        let src = "; a note\n[tool:pytest]\naddopts = -q --tb=short\ntimeout: 30\n[remote \"origin\"]\n    url = git@github.com:x/y.git\n# another\ngitdir: /repo/.git/worktrees/x\n";
        let kind = |part| kind_of(Flavour::Ini, src, part);
        assert_eq!(kind("; a note"), Tok::Comment);
        assert_eq!(kind("[tool:pytest]"), Tok::ClassName);
        assert_eq!(kind("addopts"), Tok::DefName);
        assert_eq!(kind("-q --tb"), Tok::Plain);
        assert_eq!(kind("timeout"), Tok::DefName);
        assert_eq!(kind("30"), Tok::Number);
        assert_eq!(kind("[remote"), Tok::ClassName);
        assert_eq!(kind("\"origin\""), Tok::Str);
        assert_eq!(kind("url"), Tok::DefName);
        assert_eq!(kind("# another"), Tok::Comment);
        assert_eq!(kind("gitdir"), Tok::DefName);
    }

    #[test]
    fn a_toml_file_shows_its_tables_keys_and_values() {
        let src = "# note\n[package]\nname = \"stoke\"   # the app\nversion = '0.1.0'\nedition = 2024\npublish = false\nbuilt = 2026-12-12T10:00:00Z\nfeatures = [\"a\", \"b\"]\n[[bin]]\ndesc = \"\"\"\ntwo = lines # not a note\n\"\"\"\nafter = 1\n";
        let kind = |part| kind_of(Flavour::Toml, src, part);
        assert_eq!(kind("# note"), Tok::Comment);
        assert_eq!(kind("[package]"), Tok::ClassName);
        assert_eq!(kind("name"), Tok::DefName);
        assert_eq!(kind("\"stoke\""), Tok::Str);
        assert_eq!(kind("# the app"), Tok::Comment);
        assert_eq!(kind("'0.1.0'"), Tok::Str);
        assert_eq!(kind("2024"), Tok::Number);
        assert_eq!(kind("false"), Tok::Keyword);
        assert_eq!(kind("2026-12-12T10"), Tok::Number);
        assert_eq!(kind("\"a\""), Tok::Str);
        assert_eq!(kind("[[bin]]"), Tok::ClassName);
        // Inside a string that runs over several lines, nothing is a key or
        // a note.
        assert_eq!(kind("two"), Tok::Str);
        assert_eq!(kind("# not a note"), Tok::Str);
        assert_eq!(kind("after"), Tok::DefName);
    }

    #[test]
    fn a_list_of_paths_shows_its_notes_and_exceptions() {
        let src = "# build output\n/target\n*.log\n!keep.log\ndocs/a#b.tmp\n*.png binary -diff\n";
        let kind = |part| kind_of(Flavour::Paths, src, part);
        assert_eq!(kind("# build output"), Tok::Comment);
        assert_eq!(kind("/target"), Tok::Plain);
        assert_eq!(kind("*.log"), Tok::Plain);
        // An exception to the lines above it.
        assert_eq!(kind("!"), Tok::Keyword);
        assert_eq!(kind("keep.log"), Tok::Plain);
        // A `#` inside a path is part of the path.
        assert_eq!(kind("#b.tmp"), Tok::Plain);
        // What follows a path says how its files are treated, or whose they are.
        assert_eq!(kind("binary"), Tok::DefName);
        assert_eq!(kind("-diff"), Tok::DefName);
    }

    #[test]
    fn a_requirements_file_shows_its_packages_and_versions() {
        let src = "# pinned\n-r base.txt\nrequests[socks]==2.31.0  # http\nnumpy>=1.26,<3 ; python_version >= \"3.10\"\n";
        let kind = |part| kind_of(Flavour::Requirements, src, part);
        assert_eq!(kind("# pinned"), Tok::Comment);
        assert_eq!(kind("-r"), Tok::Keyword);
        assert_eq!(kind("requests"), Tok::DefName);
        assert_eq!(kind("2.31.0"), Tok::Number);
        assert_eq!(kind("# http"), Tok::Comment);
        assert_eq!(kind("numpy"), Tok::DefName);
        assert_eq!(kind("1.26"), Tok::Number);
        assert_eq!(kind("\"3.10\""), Tok::Str);
    }

    #[test]
    fn a_dockerfile_shows_its_instructions() {
        let src = "# syntax=docker/dockerfile:1\nFROM python:3.12-slim\nENV APP_HOME=\"/app\"\nrun pip install -r requirements.txt && \\\n    add more\nCOPY . $APP_HOME\nCMD [\"python\", \"main.py\"]\n";
        let kind = |part| kind_of(Flavour::Docker, src, part);
        assert_eq!(kind("# syntax"), Tok::Comment);
        assert_eq!(kind("FROM"), Tok::Keyword);
        assert_eq!(kind("python:3.12"), Tok::Plain);
        assert_eq!(kind("ENV"), Tok::Keyword);
        assert_eq!(kind("\"/app\""), Tok::Str);
        // Instructions are usually in capitals, and need not be.
        assert_eq!(kind("run"), Tok::Keyword);
        // A line carried on from the one before starts no instruction.
        assert_eq!(kind("add more"), Tok::Plain);
        assert_eq!(kind("COPY"), Tok::Keyword);
        assert_eq!(kind("$APP_HOME"), Tok::Builtin);
        assert_eq!(kind("\"python\""), Tok::Str);
    }
}
