//! How a line of program output should be coloured, so that a traceback, a
//! warning and ordinary printing can be told apart at a glance.

use crate::runner::Stream;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tone {
    /// Ordinary printed output.
    Plain,
    /// Stoke's own notes, and debug-level log lines.
    Dim,
    /// The "Traceback (most recent call last):" line.
    TraceHead,
    /// A `File "...", line N` line, which can be clicked.
    Link,
    /// The line of source quoted under a `File` line.
    Source,
    /// The `^^^^` marks under quoted source.
    Caret,
    /// The line that names the exception, and error-level log lines.
    Error,
    /// A warning, from the `warnings` module or a log line.
    Warning,
    /// Anything else written to standard error.
    Stderr,
}

/// Decides the tone of one line. Each line is judged on its own, so that only
/// the lines on screen need to be looked at.
pub fn tone(stream: Stream, text: &str) -> Tone {
    match stream {
        Stream::Out => Tone::Plain,
        Stream::Note => Tone::Dim,
        Stream::Err => stderr_tone(text),
    }
}

fn stderr_tone(text: &str) -> Tone {
    let trimmed = text.trim_start();
    if text.starts_with("Traceback (most recent call last)") {
        Tone::TraceHead
    } else if trimmed.starts_with("File \"") && trimmed.contains("\", line ") {
        Tone::Link
    } else if trimmed.starts_with("--> ") {
        // rustc: the line under an error that says where it is.
        Tone::Link
    } else if let Some(quoted) = rustc_gutter(trimmed) {
        // rustc quotes the source beside a `|`, with marks on the line under.
        if quoted.trim_start().starts_with('^') {
            Tone::Caret
        } else {
            Tone::Source
        }
    } else if let Some(tone) = compiler_message(text, trimmed) {
        tone
    } else if !trimmed.is_empty() && trimmed.chars().all(|c| matches!(c, '^' | '~' | ' ')) {
        Tone::Caret
    } else if text.starts_with("    ") {
        Tone::Source
    } else if let Some(len) = exception_name(text) {
        if text[..len].ends_with("Warning") {
            Tone::Warning
        } else {
            Tone::Error
        }
    } else if text.split(": ").any(is_warning_class) {
        // The `warnings` module: "file.py:3: DeprecationWarning: message".
        Tone::Warning
    } else {
        log_level(text).unwrap_or(Tone::Stderr)
    }
}

/// The part of a line that rustc prints after its `|` gutter, as in
/// `18 |     let z = x + 1;`. None if the line is not one of those.
fn rustc_gutter(trimmed: &str) -> Option<&str> {
    trimmed
        .trim_start_matches(|c: char| c.is_ascii_digit())
        .trim_start()
        .strip_prefix('|')
}

/// The tone of what a compiler or build tool says about the code.
fn compiler_message(text: &str, trimmed: &str) -> Option<Tone> {
    let says = |word: &str| {
        trimmed.starts_with(&format!("{word}:"))
            || trimmed.starts_with(&format!("{word}["))
            || text.contains(&format!(": {word}:"))
    };
    if says("error") || says("fatal error") {
        Some(Tone::Error)
    } else if says("warning") {
        Some(Tone::Warning)
    } else if says("note") || says("help") {
        Some(Tone::Dim)
    } else if text.starts_with(' ')
        && [
            "Compiling ",
            "Finished ",
            "Running ",
            "Checking ",
            "Downloading ",
            "Downloaded ",
            "Updating ",
            "Locking ",
            "Blocking ",
        ]
        .iter()
        .any(|verb| trimmed.starts_with(verb))
    {
        // Cargo's progress lines, which are news and not a problem.
        Some(Tone::Dim)
    } else {
        None
    }
}

fn is_identifier(s: &str) -> bool {
    let mut chars = s.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
}

fn is_warning_class(s: &str) -> bool {
    is_identifier(s) && s.ends_with("Warning")
}

/// The tone of a line written by the `logging` module, from the level named
/// near its start. Levels are matched in capitals only, as `logging` writes
/// them, so that the word "error" in a sentence does not count.
fn log_level(text: &str) -> Option<Tone> {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .take(10)
        .find_map(|word| match word {
            "ERROR" | "CRITICAL" | "FATAL" => Some(Tone::Error),
            "WARNING" | "WARN" => Some(Tone::Warning),
            "INFO" => Some(Tone::Plain),
            "DEBUG" | "TRACE" => Some(Tone::Dim),
            _ => None,
        })
}

/// A place in a file that a line of output points at.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Location {
    /// As written in the output: absolute, or relative to where the program ran.
    pub path: String,
    pub line: usize,
}

/// Finds the file and line a line of output points at, in any of the forms
/// that Python, compilers and shells use.
pub fn location(text: &str) -> Option<Location> {
    let text = text.trim_start();
    let digits = |s: &str| -> String { s.chars().take_while(char::is_ascii_digit).collect() };
    let at = |path: &str, line: &str| {
        // Never a file on another machine. Looking one up makes the system
        // contact that machine, and on Windows sign in to it, and a line of
        // output must not be able to bring that about.
        // Windows reads either slash as a separator, so any two of them at
        // the start name another machine, or a device.
        if path.len() >= 2 && path.chars().take(2).all(|c| matches!(c, '/' | '\\')) {
            return None;
        }
        Some(Location {
            path: path.to_string(),
            line: line.parse().ok()?,
        })
    };

    // Python: `File "main.py", line 12, in <module>`.
    if let Some(rest) = text.strip_prefix("File \"") {
        let end = rest.find('"')?;
        return at(
            &rest[..end],
            &digits(rest[end + 1..].strip_prefix(", line ")?),
        );
    }
    // bash: `deploy.sh: line 4: nope: command not found`.
    if let Some(i) = text.find(": line ") {
        let line = digits(&text[i + ": line ".len()..]);
        if !line.is_empty() && looks_like_a_path(&text[..i]) {
            return at(&text[..i], &line);
        }
    }
    // Everything else writes `path:line`, often followed by `:column`:
    // clang, gcc, javac, rustc after an arrow, Ruby, a Java stack trace.
    let text = text.strip_prefix("--> ").unwrap_or(text);
    for (i, _) in text.match_indices(':') {
        let after = &text[i + 1..];
        let line = digits(after);
        let next = after[line.len()..].chars().next();
        if line.is_empty() || !matches!(next, None | Some(':' | ' ' | ',' | ')')) {
            continue;
        }
        // `at Hello.main(Hello.java:14)`: the file is inside the brackets.
        let mut path = &text[..i];
        if let Some(open) = path.rfind('(') {
            path = &path[open + 1..];
        }
        for lead in ["In file included from ", "from ", "at "] {
            path = path.strip_prefix(lead).unwrap_or(path);
        }
        if looks_like_a_path(path) {
            return at(path, &line);
        }
    }
    None
}

/// Whether text before a `:line` could be a file, as opposed to a clock time
/// or a label. It has to have a folder separator, or else be a bare file
/// name with an extension and no spaces.
fn looks_like_a_path(s: &str) -> bool {
    if s.is_empty() || s.contains(": ") {
        return false;
    }
    if s.contains('/') || s.contains('\\') {
        return true;
    }
    s.rsplit_once('.').is_some_and(|(stem, ext)| {
        !stem.is_empty()
            && !s.contains(char::is_whitespace)
            && (1..=5).contains(&ext.len())
            && ext.chars().all(|c| c.is_ascii_alphanumeric())
            && ext.chars().any(|c| c.is_ascii_alphabetic())
    })
}

/// For an [`Tone::Error`] or [`Tone::Warning`] line that names an exception,
/// the length in bytes of that name, so it can be drawn stronger.
pub fn exception_name(text: &str) -> Option<usize> {
    let name = text.split_once(':').map_or(text, |(name, _)| name);
    let last = name.rsplit('.').next().unwrap_or(name);
    let named_like_one = last.ends_with("Error")
        || last.ends_with("Exception")
        || last.ends_with("Warning")
        || matches!(
            last,
            "KeyboardInterrupt" | "SystemExit" | "StopIteration" | "GeneratorExit"
        );
    (is_identifier(name) && named_like_one).then_some(name.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_on_another_machine_is_never_a_place_to_jump_to() {
        // Looking such a path up would make the system contact that machine,
        // and on Windows sign in to it, on the say-so of a line of output.
        for line in [
            r"\\server\share\main.c:3:1: error: nope",
            "//server/share/main.c:3:1: error: nope",
            r#"  File "\\server\share\a.py", line 3, in <module>"#,
            r" --> \\server\share\main.rs:2:9",
            // Windows reads either slash as a separator, in any mix.
            r"/\server\share\main.c:3:1: error: nope",
            r"\/server/share/main.c:3:1: error: nope",
        ] {
            assert!(location(line).is_none(), "{line}");
        }
        // An ordinary path still is.
        assert!(location("/p/main.c:3:1: error: nope").is_some());
    }

    #[test]
    fn a_traceback_is_told_apart_line_by_line() {
        let cases = [
            ("Traceback (most recent call last):", Tone::TraceHead),
            (
                "  File \"/tmp/demo/main.py\", line 12, in <module>",
                Tone::Link,
            ),
            ("    total = add(1, \"2\")", Tone::Source),
            ("            ^^^^^^^^^^^", Tone::Caret),
            ("    ~~~~~~^^^^^", Tone::Caret),
            (
                "TypeError: unsupported operand type(s) for +: 'int' and 'str'",
                Tone::Error,
            ),
            (
                "json.decoder.JSONDecodeError: Expecting value: line 1",
                Tone::Error,
            ),
            ("KeyboardInterrupt", Tone::Error),
            ("ZeroDivisionError", Tone::Error),
            ("/tmp/x.py:3: DeprecationWarning: old thing", Tone::Warning),
            ("UserWarning: careful", Tone::Warning),
        ];
        for (text, want) in cases {
            assert_eq!(tone(Stream::Err, text), want, "{text}");
        }
    }

    #[test]
    fn the_file_and_line_are_found_in_every_tools_format() {
        let at = |path: &str, line| {
            Some(Location {
                path: path.to_string(),
                line,
            })
        };
        let cases = [
            // Python
            (
                "  File \"/p/main.py\", line 12, in <module>",
                at("/p/main.py", 12),
            ),
            ("  File \"<stdin>\", line 1", at("<stdin>", 1)),
            // clang and gcc
            (
                "/p/util.c:5:3: error: use of undeclared identifier 'x'",
                at("/p/util.c", 5),
            ),
            (
                "/p/my project/a.cpp:9:1: warning: unused variable",
                at("/p/my project/a.cpp", 9),
            ),
            ("In file included from /p/a.c:2:", at("/p/a.c", 2)),
            // javac, and a Java stack trace
            (
                "/p/Hello.java:7: error: ';' expected",
                at("/p/Hello.java", 7),
            ),
            ("\tat Hello.main(Hello.java:14)", at("Hello.java", 14)),
            // rustc and cargo
            (" --> /p/point.rs:18:13", at("/p/point.rs", 18)),
            ("  --> src/main.rs:3:5", at("src/main.rs", 3)),
            // Ruby
            (
                "/p/app.rb:3:in `<main>': undefined method (NoMethodError)",
                at("/p/app.rb", 3),
            ),
            ("\tfrom /p/app.rb:9:in `run'", at("/p/app.rb", 9)),
            // bash
            (
                "/p/deploy.sh: line 4: nope: command not found",
                at("/p/deploy.sh", 4),
            ),
            // Windows paths have a colon of their own
            ("C:\\work\\a.c:5:3: error: no", at("C:\\work\\a.c", 5)),
        ];
        for (text, want) in cases {
            assert_eq!(location(text), want, "{text}");
        }
    }

    #[test]
    fn ordinary_output_points_nowhere() {
        for text in [
            "",
            "hello world",
            "ZeroDivisionError: division by zero",
            "2026-12-11 09:00:01 INFO bolna: started",
            "12:30:45 done",
            "see http://example.org:8080/path for more",
            "ratio 3:4 exactly",
            "Total: 42",
            "key: 5: value",
        ] {
            assert_eq!(location(text), None, "{text}");
        }
    }

    #[test]
    fn what_a_compiler_says_is_told_apart() {
        let cases = [
            (
                "/p/util.c:5:3: error: use of undeclared identifier 'x'",
                Tone::Error,
            ),
            (
                "/p/util.c:5:3: fatal error: 'nope.h' file not found",
                Tone::Error,
            ),
            (
                "/p/util.c:9:1: warning: unused variable 'y' [-Wunused-variable]",
                Tone::Warning,
            ),
            ("/p/util.c:5:3: note: did you mean 'xx'?", Tone::Dim),
            ("/p/Hello.java:7: error: ';' expected", Tone::Error),
            (
                "error[E0425]: cannot find value `x` in this scope",
                Tone::Error,
            ),
            ("error: aborting due to 1 previous error", Tone::Error),
            ("warning: unused variable: `y`", Tone::Warning),
            (" --> /p/point.rs:18:13", Tone::Link),
            ("  --> src/main.rs:3:5", Tone::Link),
            ("18 |     let z = x + 1;", Tone::Source),
            ("   |             ^ not found in this scope", Tone::Caret),
            ("   |", Tone::Source),
            ("1 error generated.", Tone::Stderr),
            ("   Compiling point v0.1.0 (/p)", Tone::Dim),
            (
                "    Finished `dev` profile [unoptimized] target(s) in 0.4s",
                Tone::Dim,
            ),
            ("     Running `target/debug/point`", Tone::Dim),
        ];
        for (text, want) in cases {
            assert_eq!(tone(Stream::Err, text), want, "{text}");
        }
    }

    #[test]
    fn log_lines_on_standard_error_follow_their_level() {
        let cases = [
            (
                "2026-12-11 09:00:01 ERROR bolna: connection lost",
                Tone::Error,
            ),
            ("CRITICAL:root:out of memory", Tone::Error),
            ("WARNING:root:slow reply", Tone::Warning),
            ("2026-12-11 09:00:01 | WARN | retrying", Tone::Warning),
            ("INFO:root:started", Tone::Plain),
            ("DEBUG:root:payload {}", Tone::Dim),
            ("something went to stderr", Tone::Stderr),
            ("the word error in a sentence", Tone::Stderr),
            ("", Tone::Stderr),
        ];
        for (text, want) in cases {
            assert_eq!(tone(Stream::Err, text), want, "{text}");
        }
    }

    #[test]
    fn printed_output_is_left_alone() {
        assert_eq!(
            tone(Stream::Out, "ERROR: printed by the program"),
            Tone::Plain
        );
        assert_eq!(
            tone(Stream::Out, "Traceback (most recent call last):"),
            Tone::Plain
        );
        assert_eq!(tone(Stream::Out, "    indented"), Tone::Plain);
        assert_eq!(tone(Stream::Note, "main.py  ·  /tmp/demo"), Tone::Dim);
    }

    #[test]
    fn the_exception_name_is_found_for_emphasis() {
        assert_eq!(exception_name("TypeError: bad"), Some(9));
        assert_eq!(exception_name("json.decoder.JSONDecodeError: x"), Some(28));
        assert_eq!(exception_name("KeyboardInterrupt"), Some(17));
        assert_eq!(exception_name("2026-12-11 ERROR lost"), None);
        assert_eq!(exception_name("/tmp/x.py:3: DeprecationWarning: old"), None);
    }
}
