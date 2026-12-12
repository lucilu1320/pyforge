//! Session state, stored as a plain `key=value` file in the platform's config
//! directory. No serde: the format is five lines and should stay readable.

use std::fs;
use std::path::{Path, PathBuf};

use crate::theme::Mode;

pub struct Settings {
    pub mode: Mode,
    pub font_size: f32,
    pub project: Option<PathBuf>,
    pub open_files: Vec<PathBuf>,
    pub active: usize,
    pub python: Option<PathBuf>,
    pub sidebar: bool,
    pub sidebar_w: f32,
    pub output_h: f32,
    pub reduce_transparency: bool,
    pub reduce_motion: bool,
    pub recent: Vec<PathBuf>,
    /// Folders whose own Python interpreter the user has agreed to use.
    pub trusted: Vec<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: Mode::Dark,
            font_size: 13.5,
            project: None,
            open_files: Vec::new(),
            active: 0,
            python: None,
            sidebar: true,
            sidebar_w: 244.0,
            output_h: 250.0,
            reduce_transparency: false,
            reduce_motion: false,
            recent: Vec::new(),
            trusted: Vec::new(),
        }
    }
}

pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// The name of Stoke's folder among the system's settings and caches.
const FOLDER: &str = "stoke";
/// What that folder was called until the app was renamed in December 2026.
const OLD_FOLDER: &str = "pyforge";

fn config_file() -> PathBuf {
    config_base().join(FOLDER).join("session.conf")
}

/// Where the system keeps each app's settings.
fn config_base() -> PathBuf {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        Some(home_dir().join("Library").join("Application Support"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| Some(home_dir().join(".config")))
    };
    base.unwrap_or_else(home_dir)
}

/// A folder of Stoke's own for files it can make again, such as programs
/// compiled for a run. It is inside the user's home, not the shared temporary
/// folder, where another user of the machine could swap a file under us.
pub fn cache_dir() -> PathBuf {
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA")
            .or_else(|| std::env::var_os("APPDATA"))
            .map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        Some(home_dir().join("Library").join("Caches"))
    } else {
        std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| Some(home_dir().join(".cache")))
    };
    base.unwrap_or_else(home_dir).join(FOLDER)
}

/// Copies the settings kept under the app's old name to where they are kept
/// now, the first time it starts under the new name. The old file is left
/// where it is. Returns whether anything was copied.
fn carry_over(old: &Path, new: &Path) -> bool {
    if new.exists() || !old.is_file() {
        return false;
    }
    new.parent()
        .is_some_and(|dir| fs::create_dir_all(dir).is_ok() && fs::copy(old, new).is_ok())
}

/// One `key=path` line, or nothing when the path cannot be stored safely.
///
/// The file holds one entry per line, so a path containing a line break would
/// be read back as extra entries: a file named `a.py\npython=/tmp/x` would
/// choose the interpreter. Such a path is left out of the session instead.
///
/// So is a path that starts or ends with a space: loading trims each value,
/// and the trimmed path names a different place. For a trusted folder that
/// would hand the trust to its neighbour.
fn path_line(key: &str, path: &Path) -> String {
    let text = path.display().to_string();
    if text.chars().any(char::is_control) || text != text.trim() {
        return String::new();
    }
    format!("{key}={text}\n")
}

/// Where a folder really is, so that one folder reached by two routes (a
/// symbolic link, a `..`) counts as the same folder.
fn real_location(folder: &Path) -> PathBuf {
    fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf())
}

impl Settings {
    pub fn load() -> Self {
        carry_over(
            &config_base().join(OLD_FOLDER).join("session.conf"),
            &config_file(),
        );
        match fs::read_to_string(config_file()) {
            Ok(raw) => Self::parse(&raw),
            Err(_) => Settings::default(),
        }
    }

    /// Reads the text of a session file. Unknown lines are skipped.
    fn parse(raw: &str) -> Self {
        let mut s = Settings::default();
        for line in raw.lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let v = v.trim();
            match k.trim() {
                "theme" => {
                    s.mode = if v == "light" {
                        Mode::Light
                    } else {
                        Mode::Dark
                    }
                }
                "font_size" => {
                    if let Ok(f) = v.parse::<f32>() {
                        s.font_size = f.clamp(9.0, 28.0);
                    }
                }
                "project" if !v.is_empty() => s.project = Some(PathBuf::from(v)),
                "file" if !v.is_empty() => s.open_files.push(PathBuf::from(v)),
                "active" => s.active = v.parse().unwrap_or(0),
                "python" if !v.is_empty() => s.python = Some(PathBuf::from(v)),
                "sidebar" => s.sidebar = v != "0",
                "sidebar_w" => s.sidebar_w = v.parse::<f32>().unwrap_or(244.0).clamp(180.0, 460.0),
                "output_h" => s.output_h = v.parse::<f32>().unwrap_or(250.0).clamp(120.0, 700.0),
                "reduce_transparency" => s.reduce_transparency = v == "1",
                "reduce_motion" => s.reduce_motion = v == "1",
                "recent" if !v.is_empty() => s.recent.push(PathBuf::from(v)),
                "trusted" if !v.is_empty() => s.trusted.push(PathBuf::from(v)),
                _ => {}
            }
        }
        s
    }

    pub fn save(&self) {
        let path = config_file();
        if let Some(dir) = path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let _ = fs::write(path, self.serialize());
    }

    /// The text of the session file: one `key=value` entry per line.
    fn serialize(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("theme={}\n", self.mode.as_str()));
        out.push_str(&format!("font_size={}\n", self.font_size));
        out.push_str(&format!("sidebar={}\n", if self.sidebar { 1 } else { 0 }));
        out.push_str(&format!("active={}\n", self.active));
        out.push_str(&format!("sidebar_w={}\n", self.sidebar_w));
        out.push_str(&format!("output_h={}\n", self.output_h));
        out.push_str(&format!(
            "reduce_transparency={}\n",
            self.reduce_transparency as u8
        ));
        out.push_str(&format!("reduce_motion={}\n", self.reduce_motion as u8));
        if let Some(p) = &self.project {
            out.push_str(&path_line("project", p));
        }
        if let Some(p) = &self.python {
            out.push_str(&path_line("python", p));
        }
        for f in &self.open_files {
            out.push_str(&path_line("file", f));
        }
        for r in self.recent.iter().take(8) {
            out.push_str(&path_line("recent", r));
        }
        for t in &self.trusted {
            out.push_str(&path_line("trusted", t));
        }
        out
    }

    /// Whether the user has agreed to use the interpreter inside `folder`.
    /// Agreeing to a folder says nothing about the folders in or around it.
    pub fn trusts(&self, folder: &Path) -> bool {
        self.trusted.contains(&real_location(folder))
    }

    /// Records that the user agreed to use the interpreter inside `folder`.
    pub fn trust(&mut self, folder: &Path) {
        let folder = real_location(folder);
        if !self.trusted.contains(&folder) {
            self.trusted.push(folder);
        }
    }

    pub fn remember_project(&mut self, p: &PathBuf) {
        self.recent.retain(|r| r != p);
        self.recent.insert(0, p.clone());
        self.recent.truncate(8);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_kept_under_the_old_name_are_carried_over_once() {
        let base = std::env::temp_dir().join(format!("rename-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let old = base.join("old-name").join("session.conf");
        let new = base.join("new-name").join("session.conf");
        std::fs::create_dir_all(old.parent().unwrap()).unwrap();
        std::fs::write(&old, "theme=dark\n").unwrap();

        // The first start under the new name takes the old settings along.
        assert!(carry_over(&old, &new));
        assert_eq!(std::fs::read_to_string(&new).unwrap(), "theme=dark\n");
        // The old file stays, for an older copy of the app to go on using.
        assert!(old.is_file());

        // From then on the new file is the one that counts.
        std::fs::write(&new, "theme=light\n").unwrap();
        assert!(!carry_over(&old, &new));
        assert_eq!(std::fs::read_to_string(&new).unwrap(), "theme=light\n");

        // With nothing to carry over, nothing is made.
        let fresh = base.join("fresh").join("session.conf");
        assert!(!carry_over(&base.join("none").join("session.conf"), &fresh));
        assert!(!fresh.exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    fn paths(list: &[&str]) -> Vec<PathBuf> {
        list.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn a_path_with_a_line_break_cannot_add_entries() {
        let s = Settings {
            project: Some(PathBuf::from("/tmp/p\npython=/tmp/evil-1")),
            open_files: paths(&["/tmp/a.py\npython=/tmp/evil-2", "/tmp/b.py"]),
            recent: paths(&["/tmp/r\r\npython=/tmp/evil-3"]),
            trusted: paths(&["/tmp/t\ntrusted=/tmp/evil-folder"]),
            ..Settings::default()
        };
        let back = Settings::parse(&s.serialize());
        assert_eq!(back.python, None);
        assert_eq!(back.trusted, paths(&[]));
        assert_eq!(back.project, None);
        assert_eq!(back.open_files, paths(&["/tmp/b.py"]));
        assert_eq!(back.recent, paths(&[]));
    }

    #[test]
    fn a_path_that_would_come_back_changed_is_left_out() {
        // Loading trims each value, so these would name a different place.
        let s = Settings {
            python: Some(PathBuf::from("/usr/bin/python3 ")),
            trusted: paths(&["/home/me/project ", "/home/me/other\u{a0}"]),
            ..Settings::default()
        };
        let back = Settings::parse(&s.serialize());
        assert_eq!(back.python, None);
        assert!(!back.trusts(Path::new("/home/me/project")));
        assert!(!back.trusts(Path::new("/home/me/other")));
        assert_eq!(back.trusted, paths(&[]));
    }

    #[test]
    fn ordinary_paths_come_back_as_saved() {
        let s = Settings {
            project: Some(PathBuf::from("/home/me/my project")),
            python: Some(PathBuf::from("/usr/bin/python3")),
            open_files: paths(&["/home/me/my project/a=b.py", "/home/me/ünï.py"]),
            recent: paths(&["/home/me/my project", "/home/me/other"]),
            ..Settings::default()
        };
        let back = Settings::parse(&s.serialize());
        assert_eq!(back.project, Some(PathBuf::from("/home/me/my project")));
        assert_eq!(back.python, Some(PathBuf::from("/usr/bin/python3")));
        assert_eq!(
            back.open_files,
            paths(&["/home/me/my project/a=b.py", "/home/me/ünï.py"])
        );
        assert_eq!(
            back.recent,
            paths(&["/home/me/my project", "/home/me/other"])
        );
    }

    #[test]
    fn a_folder_is_trusted_only_after_the_user_agrees() {
        let project = Path::new("/home/me/project");
        let mut s = Settings::default();
        assert!(!s.trusts(project));

        s.trust(project);

        assert!(s.trusts(project));
        assert!(!s.trusts(Path::new("/home/me/project/inner")));
        assert!(!s.trusts(Path::new("/home/me")));
        assert!(!s.trusts(Path::new("/home/me/other")));
    }

    #[test]
    fn trust_survives_saving_and_loading() {
        let mut s = Settings::default();
        s.trust(Path::new("/home/me/project"));

        let back = Settings::parse(&s.serialize());

        assert!(back.trusts(Path::new("/home/me/project")));
        assert!(!back.trusts(Path::new("/home/me/other")));
    }

    #[test]
    fn a_folder_reached_by_another_route_is_the_same_folder() {
        let dir = std::env::temp_dir();
        let name = dir.file_name().expect("the temp folder has a name");
        let roundabout = dir.join("..").join(name);
        let mut s = Settings::default();

        s.trust(&dir);

        assert!(s.trusts(&roundabout));
    }
}
