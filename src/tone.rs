//! How a line of program output should be coloured, so that a traceback, a
//! warning and ordinary printing can be told apart at a glance.

use crate::runner::Stream;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tone {
    /// Ordinary printed output.
    Plain,
    /// PyForge's own notes, and debug-level log lines.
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
