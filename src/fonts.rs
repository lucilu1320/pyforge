//! Uses the platform's own interface typefaces: San Francisco on macOS,
//! Segoe UI on Windows, Inter (or the desktop default) on Linux. Nothing is
//! bundled; if nothing suitable is found egui's built-in faces are used.

use std::path::{Path, PathBuf};

use egui::{FontData, FontDefinitions, FontFamily};

pub const STRONG: &str = "strong";

fn strong_family() -> FontFamily {
    FontFamily::Name(STRONG.into())
}

struct Face {
    file: &'static str,
    index: u32,
    /// Weight to select when the file is a variable font.
    wght: Option<f32>,
}

const fn f(file: &'static str) -> Face {
    Face {
        file,
        index: 0,
        wght: None,
    }
}

/// A weight picked out of a variable font, as macOS ships San Francisco.
const fn vf(file: &'static str, wght: f32) -> Face {
    Face {
        file,
        index: 0,
        wght: Some(wght),
    }
}

/// (regular, semibold) pairs from the same family, best first.
const UI_FACES: &[(Face, Option<Face>)] = &[
    (
        f("SF-Pro-Text-Regular.otf"),
        Some(f("SF-Pro-Text-Semibold.otf")),
    ),
    (f("SFNS.ttf"), Some(vf("SFNS.ttf", 600.0))),
    (f("segoeui.ttf"), Some(f("seguisb.ttf"))),
    (f("Inter-Regular.otf"), Some(f("Inter-SemiBold.otf"))),
    (f("Inter-Regular.ttf"), Some(f("Inter-SemiBold.ttf"))),
    (f("Cantarell-Regular.otf"), Some(f("Cantarell-Bold.otf"))),
    (f("NotoSans-Regular.ttf"), Some(f("NotoSans-SemiBold.ttf"))),
    (f("Ubuntu-R.ttf"), Some(f("Ubuntu-M.ttf"))),
    (f("DejaVuSans.ttf"), Some(f("DejaVuSans-Bold.ttf"))),
    (
        f("LiberationSans-Regular.ttf"),
        Some(f("LiberationSans-Bold.ttf")),
    ),
    (f("HelveticaNeue.ttc"), None),
    (f("arial.ttf"), Some(f("arialbd.ttf"))),
];

const MONO_FACES: &[Face] = &[
    f("SF-Mono-Regular.otf"),
    f("SFNSMono.ttf"),
    f("JetBrainsMono-Regular.ttf"),
    f("CascadiaMono.ttf"),
    f("CascadiaCode.ttf"),
    f("Menlo.ttc"),
    f("consola.ttf"),
    f("FiraCode-Regular.ttf"),
    f("SourceCodePro-Regular.otf"),
    f("UbuntuMono-R.ttf"),
    f("DejaVuSansMono.ttf"),
    f("LiberationMono-Regular.ttf"),
    f("NotoSansMono-Regular.ttf"),
];

fn roots() -> Vec<PathBuf> {
    let mut v = Vec::new();
    let home = crate::settings::home_dir();
    if cfg!(target_os = "macos") {
        v.push("/System/Library/Fonts".into());
        v.push("/Library/Fonts".into());
        v.push(home.join("Library/Fonts"));
    } else if cfg!(windows) {
        let win = std::env::var_os("WINDIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| "C:\\Windows".into());
        v.push(win.join("Fonts"));
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            v.push(PathBuf::from(local).join("Microsoft\\Windows\\Fonts"));
        }
    } else {
        v.push("/usr/share/fonts".into());
        v.push("/usr/local/share/fonts".into());
        v.push(home.join(".local/share/fonts"));
        v.push(home.join(".fonts"));
    }
    v
}

/// Indexes font files by lower-cased file name. Bounded depth and count so a
/// pathological font directory cannot slow start-up.
fn index_fonts() -> std::collections::HashMap<String, PathBuf> {
    let mut map = std::collections::HashMap::new();
    let mut budget = 20_000usize;
    fn walk(
        dir: &Path,
        depth: usize,
        map: &mut std::collections::HashMap<String, PathBuf>,
        budget: &mut usize,
    ) {
        if depth > 4 || *budget == 0 {
            return;
        }
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for e in rd.flatten() {
            if *budget == 0 {
                return;
            }
            *budget -= 1;
            let p = e.path();
            if p.is_dir() {
                walk(&p, depth + 1, map, budget);
            } else if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                let lower = name.to_ascii_lowercase();
                if lower.ends_with(".ttf") || lower.ends_with(".otf") || lower.ends_with(".ttc") {
                    map.entry(lower).or_insert(p);
                }
            }
        }
    }
    for r in roots() {
        walk(&r, 0, &mut map, &mut budget);
    }
    map
}

fn load(map: &std::collections::HashMap<String, PathBuf>, face: &Face) -> Option<FontData> {
    let path = map.get(&face.file.to_ascii_lowercase())?;
    let bytes = std::fs::read(path).ok()?;
    let mut data = FontData::from_owned(bytes);
    data.index = face.index;
    if let Some(w) = face.wght {
        data.tweak.coords = egui::epaint::text::VariationCoords::new([("wght", w)]);
    }
    Some(data)
}

pub fn install(ctx: &egui::Context) {
    let mut defs = FontDefinitions::default();
    let map = index_fonts();

    let mut ui_name: Option<String> = None;
    let mut strong_name: Option<String> = None;
    for (regular, strong) in UI_FACES {
        if let Some(data) = load(&map, regular) {
            defs.font_data.insert("ui".into(), data.into());
            ui_name = Some("ui".into());
            if let Some(s) = strong.as_ref().and_then(|s| load(&map, s)) {
                defs.font_data.insert("ui-strong".into(), s.into());
                strong_name = Some("ui-strong".into());
            }
            break;
        }
    }
    let mut mono_name: Option<String> = None;
    for face in MONO_FACES {
        if let Some(data) = load(&map, face) {
            defs.font_data.insert("code".into(), data.into());
            mono_name = Some("code".into());
            break;
        }
    }

    let fallback_prop = defs
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let fallback_mono = defs
        .families
        .get(&FontFamily::Monospace)
        .cloned()
        .unwrap_or_default();

    let mut prop = Vec::new();
    prop.extend(ui_name.clone());
    prop.extend(fallback_prop.clone());
    defs.families.insert(FontFamily::Proportional, prop);

    let mut strong = Vec::new();
    strong.extend(strong_name.or(ui_name));
    strong.extend(fallback_prop);
    defs.families.insert(strong_family(), strong);

    let mut mono = Vec::new();
    mono.extend(mono_name);
    mono.extend(fallback_mono);
    defs.families.insert(FontFamily::Monospace, mono);

    ctx.set_fonts(defs);
}

pub fn ui(size: f32) -> egui::FontId {
    egui::FontId::new(size, FontFamily::Proportional)
}
pub fn strong(size: f32) -> egui::FontId {
    egui::FontId::new(size, strong_family())
}
pub fn mono(size: f32) -> egui::FontId {
    egui::FontId::new(size, FontFamily::Monospace)
}
