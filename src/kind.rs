//! What sort of thing a file is, for its icon and colour in the sidebar and
//! on its tab.

/// The groups files are sorted into by eye. Each has an icon and a colour.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Folder,
    Python,
    /// Prose: Markdown, reStructuredText, plain text, licences.
    Doc,
    /// Settings and data that tools read: TOML, YAML, JSON, `.env`, lock files.
    Config,
    /// Source in another language, and scripts.
    Code,
    Other,
}

const DOC_EXT: &[&str] = &["md", "markdown", "rst", "txt"];
const DOC_NAMES: &[&str] = &[
    "license",
    "licence",
    "readme",
    "notice",
    "authors",
    "changelog",
    "copying",
];
const CONFIG_EXT: &[&str] = &[
    "toml", "yaml", "yml", "json", "ini", "cfg", "conf", "env", "lock", "xml", "csv", "tsv",
    "xlsx", "xlsm",
];
const CONFIG_NAMES: &[&str] = &["dockerfile", "makefile", "procfile", "pipfile"];
const CODE_EXT: &[&str] = &[
    "sh", "bash", "zsh", "fish", "js", "jsx", "ts", "tsx", "rs", "go", "c", "h", "cpp", "hpp",
    "java", "kt", "swift", "rb", "php", "lua", "sql", "html", "css",
];

impl Kind {
    pub fn of(name: &str, is_dir: bool) -> Self {
        if is_dir {
            return Kind::Folder;
        }
        let name = name.to_ascii_lowercase();
        let ext = name.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
        if matches!(ext, "py" | "pyw" | "pyi") {
            Kind::Python
        } else if name.starts_with("requirements") && ext == "txt"
            || CONFIG_NAMES.contains(&name.as_str())
            || CONFIG_EXT.contains(&ext)
        {
            Kind::Config
        } else if DOC_EXT.contains(&ext) || DOC_NAMES.contains(&name.as_str()) {
            Kind::Doc
        } else if CODE_EXT.contains(&ext) {
            Kind::Code
        } else if is_dot(&name) {
            // `.gitignore`, `.env.sample` and the like are settings for a tool.
            Kind::Config
        } else {
            Kind::Other
        }
    }
}

/// Whether a file is Markdown, which the reading view draws formatted.
pub fn is_markdown(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, ext)| matches!(ext.to_ascii_lowercase().as_str(), "md" | "markdown"))
}

/// Whether a name is a dot-file or dot-folder, which sort last and are dimmed.
pub fn is_dot(name: &str) -> bool {
    name.len() > 1 && name.starts_with('.')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_grouped_by_what_they_are() {
        let cases = [
            ("src", true, Kind::Folder),
            ("notes.md", true, Kind::Folder),
            ("main.py", false, Kind::Python),
            ("stubs.PYI", false, Kind::Python),
            ("README.md", false, Kind::Doc),
            ("LICENSE", false, Kind::Doc),
            ("notes.txt", false, Kind::Doc),
            ("pyproject.toml", false, Kind::Config),
            (".pre-commit-config.yaml", false, Kind::Config),
            ("data.json", false, Kind::Config),
            (".env", false, Kind::Config),
            (".env.sample", false, Kind::Config),
            (".gitignore", false, Kind::Config),
            ("requirements.txt", false, Kind::Config),
            ("uv.lock", false, Kind::Config),
            ("Dockerfile", false, Kind::Config),
            ("build.sh", false, Kind::Code),
            ("app.js", false, Kind::Code),
            ("lib.rs", false, Kind::Code),
            ("photo.png", false, Kind::Other),
            ("Makefile.bak", false, Kind::Other),
        ];
        for (name, is_dir, want) in cases {
            assert_eq!(Kind::of(name, is_dir), want, "{name}");
        }
    }

    #[test]
    fn markdown_is_told_from_other_prose() {
        assert!(is_markdown("README.md"));
        assert!(is_markdown("Notes.MARKDOWN"));
        assert!(!is_markdown("notes.txt"));
        assert!(!is_markdown("md"));
        assert!(!is_markdown("main.py"));
    }

    #[test]
    fn dot_names_are_recognised() {
        assert!(is_dot(".env"));
        assert!(is_dot(".github"));
        assert!(!is_dot("env"));
        assert!(!is_dot("a.b"));
    }
}
