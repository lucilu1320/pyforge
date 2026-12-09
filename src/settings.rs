//! Session state, stored as a plain `key=value` file in the platform's config
//! directory. No serde: the format is five lines and should stay readable.

use std::fs;
use std::path::PathBuf;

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
        }
    }
}

pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn config_file() -> PathBuf {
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
        .join("pyforge")
        .join("session.conf")
}

impl Settings {
    pub fn load() -> Self {
        let mut s = Settings::default();
        let Ok(raw) = fs::read_to_string(config_file()) else {
            return s;
        };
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
            out.push_str(&format!("project={}\n", p.display()));
        }
        if let Some(p) = &self.python {
            out.push_str(&format!("python={}\n", p.display()));
        }
        for f in &self.open_files {
            out.push_str(&format!("file={}\n", f.display()));
        }
        for r in self.recent.iter().take(8) {
            out.push_str(&format!("recent={}\n", r.display()));
        }
        let _ = fs::write(path, out);
    }

    pub fn remember_project(&mut self, p: &PathBuf) {
        self.recent.retain(|r| r != p);
        self.recent.insert(0, p.clone());
        self.recent.truncate(8);
    }
}
