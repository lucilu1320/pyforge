//! Which language a file is written in. That decides how typing behaves in
//! it and how it is run. Colours are separate: `grammar.rs` colours any file
//! it has a grammar for, whether or not it is one of these.

/// The languages PyForge knows how to work in, not only display.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    Python,
    Java,
    C,
    Cpp,
    Rust,
    Ruby,
    Shell,
    Json,
    /// Anything else: shown, and coloured if a grammar exists, but with no
    /// language-specific behaviour.
    Other,
}

impl Lang {
    /// Works out the language from a file's name and, failing that, from a
    /// `#!` line at its top.
    pub fn of(name: &str, first_line: &str) -> Lang {
        let name = name.to_ascii_lowercase();
        let ext = name.rsplit_once('.').map_or("", |(_, ext)| ext);
        match ext {
            "py" | "pyw" | "pyi" => Lang::Python,
            "java" => Lang::Java,
            "c" | "h" => Lang::C,
            "cpp" | "cc" | "cxx" | "c++" | "hpp" | "hh" | "hxx" => Lang::Cpp,
            "rs" => Lang::Rust,
            "rb" | "rake" | "gemspec" => Lang::Ruby,
            "sh" | "bash" | "zsh" => Lang::Shell,
            "json" => Lang::Json,
            _ => match name.as_str() {
                "gemfile" | "rakefile" => Lang::Ruby,
                ".bashrc" | ".bash_profile" | ".profile" | ".zshrc" | ".zshenv" | ".zprofile" => {
                    Lang::Shell
                }
                _ => Lang::of_shebang(first_line),
            },
        }
    }

    /// The language named by a `#!` line: `#!/usr/bin/env python3`, `#!/bin/sh`.
    fn of_shebang(first_line: &str) -> Lang {
        let Some(command) = first_line.strip_prefix("#!") else {
            return Lang::Other;
        };
        // Whole words only: `fish` ends in "sh" but is not a shell PyForge runs.
        command
            .split(|c: char| c == '/' || c.is_whitespace())
            .find_map(|word| match word {
                "sh" | "bash" | "zsh" | "dash" | "ksh" => Some(Lang::Shell),
                "ruby" => Some(Lang::Ruby),
                w if w.starts_with("python") => Some(Lang::Python),
                _ => None,
            })
            .unwrap_or(Lang::Other)
    }

    /// The language's name as shown to the user.
    pub fn label(self) -> &'static str {
        match self {
            Lang::Python => "Python",
            Lang::Java => "Java",
            Lang::C => "C",
            Lang::Cpp => "C++",
            Lang::Rust => "Rust",
            Lang::Ruby => "Ruby",
            Lang::Shell => "Shell",
            Lang::Json => "JSON",
            Lang::Other => "",
        }
    }
}

/// What starts a line comment in a file, if its language has line comments.
/// This covers more files than [`Lang`] does, since many plain settings files
/// have comments too.
pub fn comment_marker(name: &str, lang: Lang) -> Option<&'static str> {
    match lang {
        Lang::Python | Lang::Ruby | Lang::Shell => Some("#"),
        Lang::Java | Lang::C | Lang::Cpp | Lang::Rust => Some("//"),
        Lang::Json => None,
        Lang::Other => {
            let name = name.to_ascii_lowercase();
            let ext = name.rsplit_once('.').map_or("", |(_, ext)| ext);
            match ext {
                "yaml" | "yml" | "toml" | "ini" | "cfg" | "conf" | "env" | "r" | "pl" => Some("#"),
                "js" | "jsx" | "mjs" | "ts" | "tsx" | "go" | "swift" | "kt" | "kts" | "scala"
                | "cs" | "php" | "dart" => Some("//"),
                "json" | "md" | "markdown" | "txt" | "csv" | "tsv" => None,
                // `.gitignore`, `.env.sample`: settings for a tool, with `#`.
                _ if name.starts_with('.') && name.len() > 1 => Some("#"),
                _ if matches!(name.as_str(), "dockerfile" | "makefile") => Some("#"),
                _ => None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_files_language_comes_from_its_name() {
        let cases = [
            ("main.py", Lang::Python),
            ("stubs.PYI", Lang::Python),
            ("Main.java", Lang::Java),
            ("util.c", Lang::C),
            ("util.h", Lang::C),
            ("engine.cpp", Lang::Cpp),
            ("engine.cc", Lang::Cpp),
            ("engine.hpp", Lang::Cpp),
            ("lib.rs", Lang::Rust),
            ("app.rb", Lang::Ruby),
            ("Gemfile", Lang::Ruby),
            ("Rakefile", Lang::Ruby),
            ("deploy.sh", Lang::Shell),
            ("setup.bash", Lang::Shell),
            (".zshrc", Lang::Shell),
            ("data.json", Lang::Json),
            ("notes.md", Lang::Other),
            ("Makefile", Lang::Other),
            ("LICENSE", Lang::Other),
            ("photo.png", Lang::Other),
        ];
        for (name, want) in cases {
            assert_eq!(Lang::of(name, ""), want, "{name}");
        }
    }

    #[test]
    fn a_script_with_no_extension_is_known_by_its_first_line() {
        let cases = [
            ("#!/usr/bin/env python3", Lang::Python),
            ("#!/usr/bin/python", Lang::Python),
            ("#!/bin/bash", Lang::Shell),
            ("#!/bin/sh -e", Lang::Shell),
            ("#!/usr/bin/env zsh", Lang::Shell),
            ("#!/usr/bin/env ruby", Lang::Ruby),
            ("#!/usr/bin/env node", Lang::Other),
            ("print('no shebang')", Lang::Other),
            ("", Lang::Other),
        ];
        for (first, want) in cases {
            assert_eq!(Lang::of("run", first), want, "{first}");
        }
        // The name wins over the first line.
        assert_eq!(Lang::of("tool.rb", "#!/bin/bash"), Lang::Ruby);
    }

    #[test]
    fn each_language_has_a_name_to_show() {
        let all = [
            (Lang::Python, "Python"),
            (Lang::Java, "Java"),
            (Lang::C, "C"),
            (Lang::Cpp, "C++"),
            (Lang::Rust, "Rust"),
            (Lang::Ruby, "Ruby"),
            (Lang::Shell, "Shell"),
            (Lang::Json, "JSON"),
            (Lang::Other, ""),
        ];
        for (lang, want) in all {
            assert_eq!(lang.label(), want);
        }
    }

    #[test]
    fn comment_markers_follow_the_language() {
        let mark = |name: &str| comment_marker(name, Lang::of(name, ""));
        for name in [
            "a.py",
            "a.rb",
            "a.sh",
            "a.yaml",
            "a.toml",
            ".gitignore",
            "Dockerfile",
            "Makefile",
        ] {
            assert_eq!(mark(name), Some("#"), "{name}");
        }
        for name in [
            "A.java", "a.c", "a.h", "a.cpp", "a.rs", "a.js", "a.ts", "a.go",
        ] {
            assert_eq!(mark(name), Some("//"), "{name}");
        }
        for name in ["a.json", "a.md", "a.txt", "a.csv", "LICENSE"] {
            assert_eq!(mark(name), None, "{name}");
        }
        // A shebang script takes its language's marker.
        assert_eq!(comment_marker("run", Lang::Shell), Some("#"));
    }
}
