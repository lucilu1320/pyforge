//! What to tell someone whose machine lacks what a language needs. PyForge
//! runs a file with the tools already installed and installs none itself, so
//! when one is missing it says which, and the usual way to get it.

/// The systems PyForge runs on, as far as getting a tool differs between them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Os {
    Mac,
    Linux,
    Windows,
}

impl Os {
    pub const fn current() -> Os {
        if cfg!(target_os = "macos") {
            Os::Mac
        } else if cfg!(windows) {
            Os::Windows
        } else {
            Os::Linux
        }
    }
}

/// Something a language needs before a file in it can be run.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Python,
    Java,
    C,
    Cpp,
    Rust,
    Ruby,
    Bash,
    Zsh,
}

/// Two lines: what is missing, then the usual way to get it on that system.
/// The second ends with the command or address itself, so that it can be
/// selected and copied without picking up a full stop.
pub fn missing(tool: Tool, os: Os) -> String {
    format!("{}\n{}", what(tool), how(tool, os))
}

fn what(tool: Tool) -> &'static str {
    match tool {
        Tool::Python => "No Python interpreter was found, so this file cannot be run.",
        Tool::Java => "Java was not found, so this file cannot be run.",
        Tool::C => "No C compiler was found, so this file cannot be built.",
        Tool::Cpp => "No C++ compiler was found, so this file cannot be built.",
        Tool::Rust => "Rust was not found, so this file cannot be built.",
        Tool::Ruby => "Ruby was not found, so this file cannot be run.",
        Tool::Bash => "bash was not found, so this script cannot be run.",
        Tool::Zsh => "zsh was not found, so this script cannot be run.",
    }
}

fn how(tool: Tool, os: Os) -> &'static str {
    match (tool, os) {
        (Tool::Python, _) => {
            "Choose one from the menu (Python Interpreter…), or install Python from https://www.python.org/downloads/"
        }
        // Running one source file with `java File.java` came in with JDK 11.
        (Tool::Java, Os::Linux) => {
            "Install a JDK, version 11 or newer. On Ubuntu or Debian: sudo apt install default-jdk"
        }
        (Tool::Java, _) => "Install a JDK, version 11 or newer, from https://adoptium.net",
        (Tool::C | Tool::Cpp, Os::Mac) => {
            "To install Apple's compilers, open Terminal and run: xcode-select --install"
        }
        (Tool::C | Tool::Cpp, Os::Linux) => {
            "Install GCC with your package manager. On Ubuntu or Debian: sudo apt install build-essential"
        }
        (Tool::C | Tool::Cpp, Os::Windows) => {
            "Install GCC through MSYS2, and add its bin folder to PATH: https://www.msys2.org"
        }
        (Tool::Rust, _) => "Install it from https://rustup.rs",
        (Tool::Ruby, Os::Mac) => {
            "Install it as described at https://www.ruby-lang.org/en/documentation/installation/"
        }
        (Tool::Ruby, Os::Linux) => {
            "Install it with your package manager. On Ubuntu or Debian: sudo apt install ruby"
        }
        (Tool::Ruby, Os::Windows) => "Install it from https://rubyinstaller.org",
        (Tool::Bash, Os::Windows) => "Git for Windows includes it: https://gitforwindows.org",
        (Tool::Zsh, Os::Windows) => {
            "Windows does not come with it. It can be installed through MSYS2: https://www.msys2.org"
        }
        (Tool::Bash | Tool::Zsh, _) => "Install it with your system's package manager.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOOLS: [Tool; 8] = [
        Tool::Python,
        Tool::Java,
        Tool::C,
        Tool::Cpp,
        Tool::Rust,
        Tool::Ruby,
        Tool::Bash,
        Tool::Zsh,
    ];
    const SYSTEMS: [Os; 3] = [Os::Mac, Os::Linux, Os::Windows];

    #[test]
    fn a_missing_tool_is_named_and_followed_by_how_to_get_it() {
        for tool in TOOLS {
            for os in SYSTEMS {
                let message = missing(tool, os);
                let lines: Vec<&str> = message.lines().collect();
                assert_eq!(lines.len(), 2, "{tool:?} on {os:?}: {message:?}");
                assert!(lines[0].ends_with('.'), "{tool:?} on {os:?}: {message:?}");
                assert!(
                    lines[0].contains("found"),
                    "{tool:?} on {os:?}: {message:?}"
                );
                assert!(lines[1].len() > 20, "{tool:?} on {os:?}: {message:?}");
            }
        }
    }

    #[test]
    fn the_way_to_get_a_tool_is_the_one_for_that_system() {
        let how = |tool, os| missing(tool, os).lines().nth(1).unwrap_or("").to_string();

        // Apple's own installer for its compilers.
        assert!(how(Tool::C, Os::Mac).ends_with("xcode-select --install"));
        assert!(how(Tool::Cpp, Os::Mac).ends_with("xcode-select --install"));
        assert!(how(Tool::C, Os::Linux).ends_with("sudo apt install build-essential"));
        assert!(how(Tool::Cpp, Os::Windows).ends_with("https://www.msys2.org"));
        // Rust has one installer everywhere.
        for os in SYSTEMS {
            assert!(how(Tool::Rust, os).ends_with("https://rustup.rs"));
        }
        assert!(how(Tool::Java, Os::Mac).ends_with("https://adoptium.net"));
        assert!(how(Tool::Java, Os::Linux).ends_with("sudo apt install default-jdk"));
        assert!(how(Tool::Ruby, Os::Windows).ends_with("https://rubyinstaller.org"));
        assert!(how(Tool::Bash, Os::Windows).ends_with("https://gitforwindows.org"));
        // Python can also be pointed at from inside PyForge.
        assert!(how(Tool::Python, Os::Mac).contains("Python Interpreter"));
        assert!(how(Tool::Python, Os::Mac).ends_with("https://www.python.org/downloads/"));
    }
}
