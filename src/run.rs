//! How a file is run: which programs to start, in what order.
//!
//! Python, Ruby and shell scripts are handed to their interpreter. C, C++
//! and Rust are compiled first and the result is run. Java runs a single
//! source file directly. This module only works the steps out; `runner.rs`
//! starts them.

use std::collections::hash_map::DefaultHasher;
use std::ffi::OsString;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use crate::install::{self, Os, Tool};
use crate::lang::Lang;

/// One program to start.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Step {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    /// The folder it runs in.
    pub dir: PathBuf,
    /// A line shown in the output before it starts, such as "Compiling a.c".
    pub note: Option<String>,
    /// Whether this is the user's program, which gets what they type. A
    /// compiler does not.
    pub interactive: bool,
    /// Whether `program` was built for this run and is deleted after it.
    pub temporary: bool,
}

/// What is to be run.
pub struct Request<'a> {
    pub lang: Lang,
    pub script: &'a Path,
    /// The user's Run Arguments.
    pub args: &'a [String],
    /// The Python interpreter in use, if one was found.
    pub python: Option<&'a Path>,
    /// The file's first line, where a script may name its interpreter.
    pub first_line: &'a str,
    /// Makes the folder of Stoke's own where compiled programs are put.
    /// Asked only when something is to be compiled.
    pub scratch: &'a dyn Fn() -> Result<PathBuf, String>,
}

/// Works out the steps that run a file, or says in plain words why it cannot
/// be run. `find` looks a program up by any of the names given.
pub fn plan(
    request: &Request<'_>,
    find: &dyn Fn(&[&str]) -> Option<PathBuf>,
) -> Result<Vec<Step>, String> {
    let script = request.script;
    let dir = script.parent().unwrap_or(Path::new(".")).to_path_buf();
    let user: Vec<OsString> = request.args.iter().map(OsString::from).collect();
    let need = |names: &[&str], tool: Tool| {
        find(names).ok_or_else(|| install::missing(tool, Os::current()))
    };

    // A script handed to its interpreter: `<program> <flags> <script> <args>`.
    let interpret = |program: PathBuf, flags: &[&str]| {
        let mut args: Vec<OsString> = flags.iter().map(OsString::from).collect();
        args.push(script.into());
        args.extend(user.iter().cloned());
        vec![Step {
            program,
            args,
            dir: dir.clone(),
            note: None,
            interactive: true,
            temporary: false,
        }]
    };
    // A source file compiled into Stoke's scratch folder, then run from
    // the folder the source is in.
    let compile = |compiler: PathBuf, flags: &[&str]| -> Result<Vec<Step>, String> {
        let program = (request.scratch)()?.join(program_name(script));
        let mut args: Vec<OsString> = flags.iter().map(OsString::from).collect();
        args.extend([script.into(), "-o".into(), program.clone().into()]);
        let name = script.file_name().unwrap_or_default().to_string_lossy();
        Ok(vec![
            Step {
                program: compiler,
                args,
                dir: dir.clone(),
                note: Some(format!("Compiling {name}")),
                interactive: false,
                temporary: false,
            },
            Step {
                program,
                args: user.clone(),
                dir: dir.clone(),
                note: None,
                interactive: true,
                temporary: true,
            },
        ])
    };

    match request.lang {
        Lang::Python => {
            let python = request
                .python
                .ok_or_else(|| install::missing(Tool::Python, Os::current()))?;
            Ok(interpret(python.to_path_buf(), &["-u"]))
        }
        // Java runs a single source file without a separate compile step.
        Lang::Java => Ok(interpret(need(&["java"], Tool::Java)?, &[])),
        Lang::Ruby => Ok(interpret(need(&["ruby"], Tool::Ruby)?, &[])),
        Lang::Shell => {
            let (shell, tool) = if wants_zsh(script, request.first_line) {
                ("zsh", Tool::Zsh)
            } else {
                ("bash", Tool::Bash)
            };
            Ok(interpret(need(&[shell], tool)?, &[]))
        }
        Lang::C | Lang::Cpp if is_header(script) => Err(
            "A header file cannot be run by itself. Run a source file that includes it."
                .to_string(),
        ),
        // `-x` names the language outright. A compiler otherwise goes by the
        // file's ending, and reads `main.C` as C++.
        Lang::C => compile(need(&["cc", "clang", "gcc"], Tool::C)?, &["-x", "c"]),
        Lang::Cpp => compile(
            need(&["c++", "clang++", "g++"], Tool::Cpp)?,
            &["-x", "c++", "-std=c++17"],
        ),
        Lang::Rust => {
            match cargo_root(script) {
                // Inside a Cargo project the project decides how it is built.
                Some(root) => {
                    let mut args: Vec<OsString> = vec!["run".into(), "--".into()];
                    args.extend(user.iter().cloned());
                    Ok(vec![Step {
                        program: need(&["cargo"], Tool::Rust)?,
                        args,
                        // Run starts the whole project here, not the one
                        // file, so the output says so.
                        note: Some(format!("Running the Cargo project in {}", root.display())),
                        dir: root,
                        interactive: true,
                        temporary: false,
                    }])
                }
                None => compile(need(&["rustc"], Tool::Rust)?, &["--edition", "2021"]),
            }
        }
        Lang::Json => Err("Stoke can't run JSON files.".to_string()),
        Lang::Other => Err("Stoke doesn't know how to run this kind of file.".to_string()),
    }
}

/// The file name a source file's compiled program gets. It carries a hash of
/// the whole path, so that `one/main.c` and `two/main.c` do not overwrite
/// each other's program.
fn program_name(script: &Path) -> String {
    let mut hash = DefaultHasher::new();
    script.hash(&mut hash);
    let stem = script.file_stem().unwrap_or_default().to_string_lossy();
    let exe = if cfg!(windows) { ".exe" } else { "" };
    format!("{stem}-{:016x}{exe}", hash.finish())
}

/// Whether a file belongs to the person running Stoke.
#[cfg(unix)]
fn is_own(path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    // SAFETY: geteuid takes nothing, changes nothing and cannot fail.
    let me = unsafe { libc::geteuid() };
    std::fs::metadata(path).is_ok_and(|file| file.uid() == me)
}

/// Whether a file belongs to the person running Stoke. Windows has no owner
/// that can be read this simply, so there a file that exists is taken as theirs.
#[cfg(not(unix))]
fn is_own(path: &Path) -> bool {
    path.is_file()
}

/// The folder of the Cargo project a file is part of: the nearest folder
/// above it that holds a `Cargo.toml`, when the file sits in that project's
/// `src` and the manifest is the user's own.
///
/// A Rust file anywhere else is a program by itself and is compiled alone,
/// even with a manifest in some folder above it. That manifest may be another
/// project's, or in a shared folder such as `/tmp` another person's, and Run
/// must not build and start that in place of the file in front.
fn cargo_root(script: &Path) -> Option<PathBuf> {
    let root = script
        .ancestors()
        .skip(1)
        .find(|dir| dir.join("Cargo.toml").is_file())?;
    (script.starts_with(root.join("src")) && is_own(&root.join("Cargo.toml")))
        .then(|| root.to_path_buf())
}

/// The folder compiled programs are written to, made if it is not there yet.
/// Only the user can look inside it.
pub fn scratch_dir() -> std::io::Result<PathBuf> {
    let dir = crate::settings::cache_dir().join("run");
    std::fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(dir)
}

/// macOS keeps a stand-in at `/usr/bin` for some tools that are not
/// installed: running one only prints an offer to install the real thing.
/// For such a path this names a command, with its arguments, that succeeds
/// only when the real tool is there.
fn stand_in_check(path: &Path) -> Option<(&'static str, &'static [&'static str])> {
    if !cfg!(target_os = "macos") || path.parent() != Some(Path::new("/usr/bin")) {
        return None;
    }
    match path.file_name()?.to_str()? {
        // Prints where the JDK is, or fails when there is none.
        "java" => Some(("/usr/libexec/java_home", &[])),
        // Prints where Apple's developer tools are, or fails likewise.
        "cc" | "c++" | "clang" | "clang++" | "gcc" | "g++" => {
            Some(("/usr/bin/xcode-select", &["-p"]))
        }
        _ => None,
    }
}

/// Whether a program found on disk is the real tool. Only a stand-in whose
/// check ran and failed is turned down: if the check itself cannot be run,
/// the program is given the benefit of the doubt.
fn is_real(path: &Path) -> bool {
    let Some((program, args)) = stand_in_check(path) else {
        return true;
    };
    std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map_or(true, |status| status.success())
}

/// Finds a program by name: on `PATH`, then in the places tools are usually
/// installed. An app started from the Finder gets a bare `PATH` that has
/// neither Homebrew nor `~/.cargo/bin` on it.
/// The folders searched for a tool, in order: those on `PATH`, where rustup
/// puts Rust, and where Unix systems usually keep the rest. An app started
/// from the Finder gets a `PATH` with none of those on it.
fn search_dirs(path: Option<OsString>, home: &Path) -> Vec<PathBuf> {
    let usual = ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"];
    path.map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .chain([home.join(".cargo").join("bin")])
        .chain(usual.iter().filter(|_| cfg!(unix)).map(PathBuf::from))
        // Only a full path names one place. A relative one, such as `.` on
        // `PATH` or a home folder that could not be found, means "whatever
        // folder Stoke happens to be in". On Windows `/usr/bin` means a
        // folder at the root of the current drive, which any user of the
        // machine may create. None of those may decide what gets run.
        .filter(|dir| dir.is_absolute())
        .collect()
}

/// Whether a C or C++ file is a header, which holds nothing to run.
fn is_header(script: &Path) -> bool {
    script
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| matches!(ext.to_lowercase().as_str(), "h" | "hpp" | "hh" | "hxx"))
}

/// Whether a shell script is zsh's rather than bash's: by its name, or by
/// the program its first line asks for.
fn wants_zsh(script: &Path, first_line: &str) -> bool {
    let name = script
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    name.ends_with(".zsh")
        || name.starts_with(".zsh")
        || first_line.strip_prefix("#!").is_some_and(|command| {
            command
                .split(|c: char| c == '/' || c.is_whitespace())
                .any(|word| word == "zsh")
        })
}

pub fn find_tool(names: &[&str]) -> Option<PathBuf> {
    let dirs = search_dirs(std::env::var_os("PATH"), &crate::settings::home_dir());
    let endings: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd", ".bat", ""]
    } else {
        &[""]
    };
    names.iter().find_map(|name| {
        dirs.iter().find_map(|dir| {
            endings
                .iter()
                .map(|ending| dir.join(format!("{name}{ending}")))
                .find(|path| path.is_file() && is_real(path))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(names: &[&str]) -> Option<PathBuf> {
        // Written out whole, not joined: joining would put a backslash in
        // it on Windows, and the tests below spell the path one way.
        Some(PathBuf::from(format!("/tools/{}", names[0])))
    }
    fn nothing(_: &[&str]) -> Option<PathBuf> {
        None
    }

    fn steps(lang: Lang, script: &str, args: &[&str]) -> Vec<Step> {
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        plan(
            &Request {
                lang,
                script: Path::new(script),
                args: &args,
                python: Some(Path::new("/usr/bin/python3")),
                first_line: "",
                scratch: &|| Ok(PathBuf::from("/scratch")),
            },
            &found,
        )
        .unwrap_or_else(|why| panic!("{script}: {why}"))
    }

    #[test]
    fn only_absolute_folders_are_searched_for_tools() {
        // The temporary folder is an absolute path on every system.
        let base = std::env::temp_dir();
        let listed = base.join("tools");
        let path = std::env::join_paths([
            PathBuf::from("relative"),
            PathBuf::from("."),
            listed.clone(),
        ])
        .unwrap();

        // With HOME unset the home folder comes out as ".", which must not
        // put a `.cargo/bin` beside wherever Stoke was started.
        let dirs = search_dirs(Some(path.clone()), Path::new("."));
        assert!(dirs.contains(&listed));
        assert!(dirs.iter().all(|dir| dir.is_absolute()), "{dirs:?}");

        // A real home folder adds the place rustup puts Rust.
        let home = base.join("home");
        let dirs = search_dirs(Some(path), &home);
        assert!(dirs.contains(&home.join(".cargo").join("bin")));
        assert!(dirs.iter().all(|dir| dir.is_absolute()), "{dirs:?}");
        // `/usr/bin` is a real place only on Unix. On Windows it would mean
        // a folder at the root of the current drive, which any user of the
        // machine may create.
        assert_eq!(dirs.contains(&PathBuf::from("/usr/bin")), cfg!(unix));
    }

    #[test]
    fn only_a_program_that_is_built_needs_the_build_folder() {
        let no_folder = || Err("no build folder".to_string());
        let ask = |lang, script: &str| {
            plan(
                &Request {
                    lang,
                    script: Path::new(script),
                    args: &[],
                    python: Some(Path::new("/tools/python")),
                    first_line: "",
                    scratch: &no_folder,
                },
                &found,
            )
        };
        for (lang, script) in [
            (Lang::Python, "/p/a.py"),
            (Lang::Java, "/p/A.java"),
            (Lang::Ruby, "/p/a.rb"),
            (Lang::Shell, "/p/a.sh"),
        ] {
            assert!(ask(lang, script).is_ok(), "{script}");
        }
        assert_eq!(
            ask(Lang::C, "/p/a.c").err().as_deref(),
            Some("no build folder")
        );
    }

    #[test]
    fn a_header_is_not_run_by_itself() {
        for (lang, script) in [
            (Lang::C, "/p/util.h"),
            (Lang::Cpp, "/p/util.hpp"),
            (Lang::Cpp, "/p/util.hh"),
        ] {
            let why = plan(
                &Request {
                    lang,
                    script: Path::new(script),
                    args: &[],
                    python: None,
                    first_line: "",
                    scratch: &|| Ok(PathBuf::from("/scratch")),
                },
                &found,
            )
            .expect_err("a header has no program to run");
            assert!(why.contains("header"), "{script}: {why}");
        }
    }

    #[test]
    fn a_script_that_asks_for_zsh_is_run_by_zsh() {
        let shell = |script: &str, first_line: &str| {
            let steps = plan(
                &Request {
                    lang: Lang::Shell,
                    script: Path::new(script),
                    args: &[],
                    python: None,
                    first_line,
                    scratch: &|| Ok(PathBuf::from("/scratch")),
                },
                &found,
            )
            .unwrap_or_else(|why| panic!("{script}: {why}"));
            steps[0]
                .program
                .file_name()
                .unwrap()
                .to_string_lossy()
                .to_string()
        };
        assert_eq!(shell("/p/a.sh", ""), "bash");
        assert_eq!(shell("/p/a.sh", "#!/bin/bash"), "bash");
        assert_eq!(shell("/p/a.zsh", ""), "zsh");
        // No telling ending: the first line decides.
        assert_eq!(shell("/p/setup", "#!/bin/zsh"), "zsh");
        assert_eq!(shell("/p/setup", "#!/usr/bin/env zsh -f"), "zsh");
        assert_eq!(shell("/p/setup", "#!/bin/sh"), "bash");
        assert_eq!(shell("/p/.zshrc", ""), "zsh");
    }

    /// A step as one line, the way it would be typed.
    fn typed(step: &Step) -> String {
        let mut words = vec![step.program.display().to_string()];
        words.extend(step.args.iter().map(|a| a.to_string_lossy().to_string()));
        words.join(" ")
    }

    #[test]
    fn scripts_are_handed_to_their_interpreter() {
        let cases = [
            (
                Lang::Python,
                "/p/main.py",
                "/usr/bin/python3 -u /p/main.py a b",
            ),
            (Lang::Java, "/p/Hello.java", "/tools/java /p/Hello.java a b"),
            (Lang::Ruby, "/p/app.rb", "/tools/ruby /p/app.rb a b"),
            (Lang::Shell, "/p/deploy.sh", "/tools/bash /p/deploy.sh a b"),
            (Lang::Shell, "/p/setup.zsh", "/tools/zsh /p/setup.zsh a b"),
        ];
        for (lang, script, want) in cases {
            let steps = steps(lang, script, &["a", "b"]);
            assert_eq!(steps.len(), 1, "{script}");
            assert_eq!(typed(&steps[0]), want);
            assert_eq!(steps[0].dir, Path::new("/p"));
            assert!(steps[0].interactive);
            assert_eq!(steps[0].note, None);
        }
    }

    #[test]
    fn compiled_languages_are_built_and_then_run() {
        let cases = [
            (Lang::C, "/p/util.c", "/tools/cc -x c /p/util.c -o "),
            (
                Lang::Cpp,
                "/p/engine.cpp",
                "/tools/c++ -x c++ -std=c++17 /p/engine.cpp -o ",
            ),
            (
                Lang::Rust,
                "/nowhere/point.rs",
                "/tools/rustc --edition 2021 /nowhere/point.rs -o ",
            ),
        ];
        for (lang, script, build) in cases {
            let steps = steps(lang, script, &["a", "b"]);
            assert_eq!(steps.len(), 2, "{script}");
            let (compile, run) = (&steps[0], &steps[1]);
            let name = Path::new(script).file_name().unwrap().to_string_lossy();

            // The compiler writes the program into Stoke's own folder.
            assert!(typed(compile).starts_with(build), "{}", typed(compile));
            assert_eq!(
                compile.args.last().map(PathBuf::from),
                Some(run.program.clone())
            );
            assert!(run.program.starts_with("/scratch"));
            assert_eq!(compile.note, Some(format!("Compiling {name}")));
            assert!(!compile.interactive);
            // The built program is Stoke's to delete; the compiler is not.
            assert!(run.temporary && !compile.temporary);

            // Then the program runs beside its source, with the arguments.
            assert_eq!(run.args, ["a", "b"]);
            assert_eq!(run.dir, Path::new(script).parent().unwrap());
            assert!(run.interactive);
        }
    }

    #[test]
    fn two_files_with_the_same_name_do_not_share_a_program() {
        let one = steps(Lang::C, "/p/one/main.c", &[]);
        let two = steps(Lang::C, "/p/two/main.c", &[]);
        assert_ne!(one[1].program, two[1].program);
        // The same file always builds to the same place.
        assert_eq!(
            one[1].program,
            steps(Lang::C, "/p/one/main.c", &[])[1].program
        );
    }

    #[test]
    fn a_rust_file_inside_a_cargo_project_is_run_by_cargo() {
        let root = std::env::temp_dir().join(format!("stoke-run-{}", std::process::id()));
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("Cargo.toml"), "[package]\n").unwrap();
        let main = root.join("src").join("main.rs");

        let steps = steps(Lang::Rust, &main.display().to_string(), &["a"]);
        assert_eq!(steps.len(), 1);
        assert_eq!(typed(&steps[0]), "/tools/cargo run -- a");
        assert_eq!(steps[0].dir, root);
        assert!(steps[0].interactive);
        // Run starts the whole project here, not the one file, and says so.
        let note = steps[0].note.clone().unwrap_or_default();
        assert!(note.contains("Cargo project"), "{note}");
        assert!(note.contains(&root.display().to_string()), "{note}");

        // Anywhere under the project's `src` is part of the project.
        let tool = root.join("src").join("bin").join("tool.rs");
        let steps = self::steps(Lang::Rust, &tool.display().to_string(), &[]);
        assert_eq!(typed(&steps[0]), "/tools/cargo run --");
    }

    #[test]
    fn a_rust_file_outside_a_projects_source_is_compiled_by_itself() {
        // A manifest in some folder above a file does not make the file part
        // of that project. Run must not build and start a project the file
        // merely sits under, in place of the file in front.
        let root = std::env::temp_dir().join(format!("stoke-loose-{}", std::process::id()));
        std::fs::create_dir_all(root.join("docs").join("deep")).unwrap();
        std::fs::write(root.join("Cargo.toml"), "[package]\n").unwrap();
        for loose in [
            root.join("snippet.rs"),
            root.join("docs").join("snippet.rs"),
            root.join("docs").join("deep").join("snippet.rs"),
        ] {
            let steps = steps(Lang::Rust, &loose.display().to_string(), &[]);
            assert_eq!(steps.len(), 2, "{}", loose.display());
            assert!(
                typed(&steps[0]).starts_with("/tools/rustc "),
                "{}",
                typed(&steps[0])
            );
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn a_manifest_counts_only_if_it_is_ones_own() {
        let mine = std::env::temp_dir().join(format!("stoke-own-{}", std::process::id()));
        std::fs::write(&mine, "").unwrap();
        assert!(is_own(&mine));
        let _ = std::fs::remove_file(&mine);
        assert!(!is_own(&mine), "a file that is not there is nobody's");
        // The system's own files belong to root, unless that is who runs this.
        // SAFETY: geteuid takes nothing, changes nothing and cannot fail.
        if unsafe { libc::geteuid() } != 0 {
            assert!(!is_own(Path::new("/etc/hosts")));
        }
    }

    #[test]
    fn what_cannot_be_run_says_why() {
        let ask = |lang,
                   script: &str,
                   python: Option<&Path>,
                   find: &dyn Fn(&[&str]) -> Option<PathBuf>| {
            plan(
                &Request {
                    lang,
                    script: Path::new(script),
                    args: &[],
                    python,
                    first_line: "",
                    scratch: &|| Ok(PathBuf::from("/scratch")),
                },
                find,
            )
        };
        let why = |r: Result<Vec<Step>, String>| r.expect_err("should not be runnable");

        assert!(why(ask(Lang::Json, "/p/a.json", None, &found)).contains("JSON"));
        assert!(why(ask(Lang::Other, "/p/notes.md", None, &found)).contains("run"));
        assert!(why(ask(Lang::Python, "/p/a.py", None, &found)).contains("Python"));
        for (lang, script, word) in [
            (Lang::Java, "/p/A.java", "Java"),
            (Lang::C, "/p/a.c", "C compiler"),
            (Lang::Cpp, "/p/a.cpp", "C++ compiler"),
            (Lang::Rust, "/nowhere/a.rs", "Rust"),
            (Lang::Ruby, "/p/a.rb", "Ruby"),
            (Lang::Shell, "/p/a.sh", "bash"),
        ] {
            let message = why(ask(lang, script, None, &nothing));
            // What is missing, then how to get it.
            let lines: Vec<&str> = message.lines().collect();
            assert_eq!(lines.len(), 2, "{script}: {message}");
            assert!(lines[0].contains(word), "{script}: {message}");
            assert!(lines[0].ends_with('.'), "{message}");
        }
        let python = why(ask(Lang::Python, "/p/a.py", None, &found));
        assert_eq!(python.lines().count(), 2, "{python}");
        // A .zsh script needs zsh itself.
        assert!(why(ask(Lang::Shell, "/p/a.zsh", None, &nothing)).contains("zsh"));
    }

    #[test]
    fn a_stand_in_for_a_tool_that_is_not_installed_is_checked() {
        // macOS keeps these at /usr/bin whether or not the real tool exists.
        let check = |path: &str| stand_in_check(Path::new(path)).map(|(program, _)| program);
        if cfg!(target_os = "macos") {
            assert_eq!(check("/usr/bin/java"), Some("/usr/libexec/java_home"));
            for compiler in ["cc", "c++", "clang", "clang++", "gcc", "g++"] {
                assert_eq!(
                    check(&format!("/usr/bin/{compiler}")),
                    Some("/usr/bin/xcode-select"),
                    "{compiler}"
                );
            }
        } else {
            assert_eq!(check("/usr/bin/java"), None);
            assert_eq!(check("/usr/bin/cc"), None);
        }
        // The real thing, installed somewhere else, needs no check.
        assert_eq!(check("/opt/homebrew/bin/java"), None);
        assert_eq!(check("/usr/local/bin/gcc"), None);
        // Nor does a tool macOS really ships.
        assert_eq!(check("/usr/bin/ruby"), None);
        assert_eq!(check("/bin/bash"), None);
    }

    /// Runs a real program in every language, by the same route the Run
    /// button takes. It needs the toolchains to be installed, so it is not
    /// part of the normal run:
    /// `cargo test real_programs -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_programs_run_in_every_language() {
        use crate::runner::{Runner, Stream};
        use std::time::{Duration, Instant};

        let dir = std::env::temp_dir().join(format!("stoke-real-{}", std::process::id()));
        let scratch = dir.join("scratch");
        std::fs::create_dir_all(&scratch).unwrap();
        let python = find_tool(&["python3", "python"]);
        let run = |lang: Lang, name: &str, source: &str, args: &[&str]| {
            let script = dir.join(name);
            std::fs::write(&script, source).unwrap();
            let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
            let steps = plan(
                &Request {
                    lang,
                    script: &script,
                    args: &args,
                    python: python.as_deref(),
                    first_line: source.lines().next().unwrap_or(""),
                    scratch: &|| Ok(scratch.clone()),
                },
                &find_tool,
            )
            .unwrap_or_else(|why| panic!("{name}: {why}"));
            let mut runner = Runner::default();
            let began = Instant::now();
            runner.start(steps, &script);
            while runner.running {
                runner.poll();
                assert!(
                    began.elapsed() < Duration::from_secs(120),
                    "{name} did not finish"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
            println!("{name}: {:.2?}", began.elapsed());
            (runner, script)
        };
        let printed = |runner: &Runner, stream: Stream| -> Vec<String> {
            runner
                .lines
                .iter()
                .filter(|l| l.stream == stream)
                .map(|l| l.text.clone())
                .collect()
        };

        let programs = [
            (
                Lang::Python,
                "hello.py",
                "import sys\nprint('hello from python', sys.argv[1])\n",
            ),
            (
                Lang::Java,
                "Hello.java",
                "public class Hello { public static void main(String[] a) { System.out.println(\"hello from java \" + a[0]); } }\n",
            ),
            (
                Lang::C,
                "hello.c",
                "#include <stdio.h>\nint main(int n, char **a) { printf(\"hello from c %s\\n\", a[1]); return 0; }\n",
            ),
            (
                Lang::Cpp,
                "hello.cpp",
                "#include <iostream>\nint main(int n, char **a) { std::cout << \"hello from cpp \" << a[1] << std::endl; }\n",
            ),
            (
                Lang::Rust,
                "hello.rs",
                "fn main() { let a = std::env::args().nth(1).unwrap(); println!(\"hello from rust {a}\"); }\n",
            ),
            (
                Lang::Ruby,
                "hello.rb",
                "puts \"hello from ruby #{ARGV[0]}\"\n",
            ),
            (Lang::Shell, "hello.sh", "echo \"hello from shell $1\"\n"),
        ];
        for (lang, name, source) in programs {
            let (runner, _) = run(lang, name, source, &["there"]);
            let out = printed(&runner, Stream::Out);
            let want = format!(
                "hello from {} there",
                name.rsplit('.')
                    .next()
                    .map(|e| match e {
                        "py" => "python",
                        "c" => "c",
                        "rs" => "rust",
                        "rb" => "ruby",
                        "sh" => "shell",
                        other => other,
                    })
                    .unwrap()
            );
            assert_eq!(
                out,
                [want],
                "{name}: stderr was {:?}",
                printed(&runner, Stream::Err)
            );
            assert_eq!(runner.last.map(|(code, _)| code), Some(Some(0)), "{name}");
        }
        // Nothing built for a run is left behind.
        assert_eq!(
            std::fs::read_dir(&scratch).unwrap().count(),
            0,
            "programs were left in the scratch folder"
        );

        // A mistake in each compiled language stops the run, and the message
        // says where it is in a form the output pane can jump to.
        let broken = [
            (
                Lang::C,
                "broken.c",
                "int main(void) {\n  return nope;\n}\n",
                2,
            ),
            (
                Lang::Cpp,
                "broken.cpp",
                "int main() {\n  return nope;\n}\n",
                2,
            ),
            (
                Lang::Rust,
                "broken.rs",
                "fn main() {\n    let x: u32 = nope;\n}\n",
                2,
            ),
            (
                Lang::Java,
                "Broken.java",
                "public class Broken {\n  int x = nope;\n}\n",
                2,
            ),
            (Lang::Ruby, "broken.rb", "x = 1\nnope_method(x)\n", 2),
            (Lang::Shell, "broken.sh", "echo ok\nnope_command\n", 2),
        ];
        for (lang, name, source, line) in broken {
            let (runner, script) = run(lang, name, source, &[]);
            assert_ne!(
                runner.last.map(|(code, _)| code),
                Some(Some(0)),
                "{name} should fail"
            );
            let errors = printed(&runner, Stream::Err);
            let found = errors
                .iter()
                .filter_map(|l| crate::tone::location(l))
                .any(|at| Path::new(&at.path).file_name() == script.file_name() && at.line == line);
            assert!(
                found,
                "{name}: no line pointed at {name}:{line} in {errors:#?}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_tool_that_exists_is_found_and_one_that_does_not_is_not() {
        // Every system this runs on has a shell or a command interpreter.
        let shell = if cfg!(windows) { "cmd" } else { "sh" };
        let path = find_tool(&["no-such-tool-stoke", shell]).expect("the system shell");
        assert!(path.is_file(), "{}", path.display());
        assert_eq!(find_tool(&["no-such-tool-stoke"]), None);
        assert_eq!(find_tool(&[]), None);
    }
}
