//! Application shell: state, commands, and the layout that composes the
//! content layer (editor, output) with the glass control layer above it.

use std::cell::OnceCell;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::{
    Align, Align2, Context, CornerRadius, Id, Key, KeyboardShortcut, Layout, Modifiers, Pos2, Rect,
    Sense, Stroke, Ui, Vec2, ViewportCommand, pos2, vec2,
};

use crate::editor::{self, Buffer, Find};
use crate::explorer::{self, Explorer};
use crate::fonts;
use crate::glass::Glass;
use crate::highlight::Colouring;
use crate::kind::Kind;
use crate::lang::Lang;
use crate::logo::Logo;
use crate::motion;
use crate::overlays::{
    Confirm, Entry, FileDialog, FileMode, Menu, Outcome, Overlay, Palette, PaletteItem, Prompt,
    Purpose,
};
use crate::runner::{self, Runner, Stream};
use crate::settings::Settings;
use crate::theme::Theme;
use crate::tone::{self, Tone};
use crate::widgets::{self, BAR_H, Btn, EDGE, Env, Material, TITLE_H, icon};

mod view;

pub const APP_NAME: &str = "Stoke";

#[derive(Clone)]
pub enum Action {
    NewFile,
    OpenFileDialog,
    OpenFolderDialog,
    OpenPath(PathBuf),
    OpenFolder(PathBuf),
    /// Ends a visit: back to the folder and files that were open before it.
    ReopenSession,
    Save,
    SaveAs,
    SaveAsPath(PathBuf),
    SaveAsForce(PathBuf),
    SaveAll,
    CloseActive,
    CloseTab(Id),
    ForceClose(Id),
    SelectTab(usize),
    NextTab,
    PrevTab,
    Run,
    Stop,
    RunArgsPrompt,
    SetRunArgs(String),
    ClearOutput,
    CopyOutput,
    ToggleSidebar,
    ToggleOutput,
    ToggleAppearance,
    ToggleTransparency,
    ToggleMotion,
    Find,
    Replace,
    FindNext,
    FindPrev,
    GotoLinePrompt,
    GotoLine(usize),
    Commands,
    QuickOpen,
    MoreMenu(Pos2),
    ContextMenu {
        pos: Pos2,
        path: PathBuf,
        is_dir: bool,
    },
    ZoomIn,
    ZoomOut,
    ZoomReset,
    PickInterpreter,
    ToggleReading,
    /// Opens the file in front in the app the system uses for its kind.
    OpenOutside,
    SetInterpreter(PathBuf),
    TrustFolder(PathBuf),
    NewFilePrompt(PathBuf),
    NewFolderPrompt(PathBuf),
    CreateFile(PathBuf),
    CreateFolder(PathBuf),
    RenamePrompt(PathBuf),
    Rename(PathBuf, String),
    DeletePrompt(PathBuf),
    Delete(PathBuf),
    CopyPath(PathBuf),
    RefreshTree,
    Jump(PathBuf, usize),
    Quit,
    ForceQuit,
}

struct Toast {
    text: String,
    born: Instant,
    error: bool,
}

/// A project's own interpreter, waiting for the user to say whether to use it.
struct VenvOffer {
    folder: PathBuf,
    python: PathBuf,
}

/// The result of an interpreter search, and the folder it was made for.
type Search = (runner::Found, Option<PathBuf>);

pub struct App {
    env: Env,
    /// What the Markdown renderer keeps between frames.
    reading_cache: egui_commonmark::CommonMarkCache,
    /// Loads the pictures in documents, from each document's own folder.
    pictures: std::sync::Arc<crate::pictures::DocPictures>,
    logo: Logo,
    settings: Settings,
    tabs: Vec<Buffer>,
    active: usize,
    serial: u64,
    explorer: Explorer,
    runner: Runner,
    run_args: String,
    output_open: bool,
    output_h: f32,
    find: Find,
    overlay: Overlay,
    python: Option<PathBuf>,
    python_version: String,
    python_rx: Option<std::sync::mpsc::Receiver<Search>>,
    venv_offer: Option<VenvOffer>,
    /// Folders already asked about, so that an answer holds until the app is
    /// started again.
    venv_asked: Vec<PathBuf>,
    ctx: Context,
    toast: Option<Toast>,
    queue: Vec<Action>,
    after_save: Vec<Action>,
    quitting: bool,
    was_focused: bool,
    /// Started just to look at files from outside the last project. While
    /// this lasts the saved session is left alone, so the project comes back
    /// the next time Stoke is started on its own. Opening a folder ends it.
    visiting: bool,
    /// Whether the sidebar is showing during a visit. It starts hidden, and
    /// showing it does not change the saved setting.
    visit_sidebar: bool,
    title: String,
}

fn sc(mods: Modifiers, key: Key) -> KeyboardShortcut {
    KeyboardShortcut::new(mods, key)
}
fn cmd() -> Modifiers {
    Modifiers::COMMAND
}
fn cmd_shift() -> Modifiers {
    Modifiers::COMMAND | Modifiers::SHIFT
}
fn cmd_alt() -> Modifiers {
    Modifiers::COMMAND | Modifiers::ALT
}

/// Every command that has a key. Order matters: egui matches shortcuts
/// loosely on Shift/Alt, so the more specific chord must come first.
fn shortcuts() -> Vec<(KeyboardShortcut, Action)> {
    vec![
        (sc(cmd_shift(), Key::P), Action::Commands),
        (sc(cmd(), Key::P), Action::QuickOpen),
        (sc(cmd_shift(), Key::S), Action::SaveAs),
        (sc(cmd_shift(), Key::V), Action::ToggleReading),
        (sc(cmd(), Key::S), Action::Save),
        (sc(cmd_shift(), Key::O), Action::OpenFolderDialog),
        (sc(cmd(), Key::O), Action::OpenFileDialog),
        (sc(cmd(), Key::N), Action::NewFile),
        (sc(cmd(), Key::W), Action::CloseActive),
        (sc(cmd_alt(), Key::F), Action::Replace),
        (sc(cmd(), Key::F), Action::Find),
        (sc(cmd_shift(), Key::G), Action::FindPrev),
        (sc(cmd(), Key::G), Action::FindNext),
        (sc(cmd(), Key::L), Action::GotoLinePrompt),
        (sc(Modifiers::SHIFT, Key::F5), Action::Stop),
        (sc(Modifiers::NONE, Key::F5), Action::Run),
        (sc(cmd(), Key::R), Action::Run),
        (sc(cmd(), Key::Period), Action::Stop),
        (sc(cmd(), Key::B), Action::ToggleSidebar),
        (sc(cmd(), Key::J), Action::ToggleOutput),
        (sc(cmd(), Key::Plus), Action::ZoomIn),
        (sc(cmd(), Key::Equals), Action::ZoomIn),
        (sc(cmd(), Key::Minus), Action::ZoomOut),
        (sc(cmd(), Key::Num0), Action::ZoomReset),
        (
            sc(Modifiers::CTRL | Modifiers::SHIFT, Key::Tab),
            Action::PrevTab,
        ),
        (sc(Modifiers::CTRL, Key::Tab), Action::NextTab),
    ]
}

/// Whether Stoke was started just to look at files, as opposed to carrying
/// on with a project. That is so when it is started with files to open, none
/// of them a folder and none inside the folder that was open last time. A
/// visit shows those files alone, and leaves the saved session as it was.
fn starts_as_a_visit(wanted: &[PathBuf], last_folder: Option<&Path>) -> bool {
    !wanted.is_empty()
        && wanted.iter().all(|path| !path.is_dir())
        && last_folder
            .is_none_or(|folder| !wanted.iter().any(|path| explorer::contains(folder, path)))
}

/// The file and line that a line of a program's output points at, if there
/// is such a file to jump to. `ran_in` is the folder the program ran in,
/// which a path that is not absolute is relative to.
fn jump_target(line: &str, ran_in: Option<&Path>) -> Option<(PathBuf, usize)> {
    let at = tone::location(line)?;
    let path = PathBuf::from(&at.path);
    let path = if path.is_absolute() {
        path
    } else {
        ran_in?.join(path)
    };
    path.is_file().then_some((path, at.line))
}

/// The file that is really handed over when `path` is opened in another
/// app, or why it is not.
fn outside_target(path: &Path) -> Result<PathBuf, String> {
    // Only a full path: one starting with `-` would be read as an option.
    if !path.is_absolute() {
        return Err("the file has no full path".to_string());
    }
    // Where the file really is. A name in a folder someone else made can be
    // a link to something quite different, and the system opens what a link
    // points at: it runs it, if that is a program.
    let real = std::fs::canonicalize(path).map_err(|e| e.to_string())?;
    let name = real.file_name().unwrap_or_default().to_string_lossy();
    if !real.is_file() || !crate::office::is_workbook(&name) {
        return Err("it is not a workbook".to_string());
    }
    // And what it is, not only what it is called. Every workbook is a zip
    // file. Some systems choose the program by what is in a file, and would
    // take a script with a workbook's name for a script.
    let mut start = [0_u8; 4];
    let read = std::fs::File::open(&real).and_then(|mut file| {
        use std::io::Read;
        file.read_exact(&mut start)
    });
    if read.is_err() || start != *b"PK\x03\x04" {
        return Err("it is not a workbook".to_string());
    }
    Ok(real)
}

/// A file's real place in the form Windows' file manager takes, or nothing
/// if it should not be handed over.
fn plain_windows_path(real: &Path) -> Option<PathBuf> {
    let text = real.to_str()?;
    // Windows writes a real path as `\\?\C:\...`. Without those first four
    // characters it is the path as everyone else writes it.
    let plain = text.strip_prefix(r"\\?\").unwrap_or(text);
    // It has to start with a drive. Anything else is on another machine.
    let mut start = plain.chars();
    let on_a_drive =
        start.next().is_some_and(|c| c.is_ascii_alphabetic()) && start.next() == Some(':');
    // The file manager reads a comma as the end of the path.
    (on_a_drive && !plain.contains(',')).then(|| PathBuf::from(plain))
}

/// Hands a file to the app the system opens its kind with: a workbook to
/// the spreadsheet program, say, where it can be changed.
fn open_outside(path: &Path) -> Result<(), String> {
    // The path that was checked is the very one handed over.
    let real = outside_target(path)?;
    let target = if cfg!(windows) {
        plain_windows_path(&real)
            .ok_or_else(|| "its path cannot be given to another app".to_string())?
    } else {
        real
    };
    let opener = if cfg!(target_os = "macos") {
        "/usr/bin/open"
    } else if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    let mut child = std::process::Command::new(opener)
        .arg(&target)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    // It ends as soon as it has passed the file on. Wait for that off to
    // one side, so that it is not left behind as a finished process.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Where a finished line of a tool's output points. The disk is asked once
/// for each line and the answer kept: the pane is redrawn many times a second,
/// and what a program printed must not be able to keep the disk busy.
fn jump_of(line: &runner::OutLine, ran_in: Option<&Path>) -> Option<(PathBuf, usize)> {
    if line.stream != Stream::Err || !line.done {
        return None;
    }
    line.jump
        .get_or_init(|| jump_target(&line.text, ran_in))
        .clone()
}

impl App {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        open: Option<PathBuf>,
        icon: &egui::IconData,
    ) -> Self {
        let settings = Settings::load();
        fonts::install(&cc.egui_ctx);
        let theme = Theme::of(settings.mode);
        theme.apply(&cc.egui_ctx);
        motion::set_reduced(&cc.egui_ctx, settings.reduce_motion);

        let env = Env {
            theme,
            glass: Glass::new(cc.gl.as_ref()),
            reduce_transparency: settings.reduce_transparency,
        };

        let mut app = Self {
            env,
            reading_cache: egui_commonmark::CommonMarkCache::default(),
            pictures: Default::default(),
            logo: Logo::new(&cc.egui_ctx, icon),
            tabs: Vec::new(),
            active: 0,
            serial: 0,
            explorer: Explorer::default(),
            runner: Runner::default(),
            run_args: String::new(),
            output_open: false,
            output_h: settings.output_h,
            find: Find::default(),
            overlay: Overlay::None,
            python: settings.python.clone(),
            python_version: String::new(),
            python_rx: None,
            venv_offer: None,
            venv_asked: Vec::new(),
            ctx: cc.egui_ctx.clone(),
            toast: None,
            queue: Vec::new(),
            after_save: Vec::new(),
            quitting: false,
            was_focused: true,
            visiting: false,
            visit_sidebar: false,
            title: String::new(),
            settings,
        };

        // What Stoke was started to open: a path on the command line, and
        // files the system handed over at launch (a double-click in the
        // Finder, a drop on the Dock icon).
        let mut wanted: Vec<PathBuf> = open.into_iter().collect();
        wanted.extend(crate::open_files::take());
        let last_folder = app.settings.project.clone().filter(|p| p.is_dir());
        app.visiting = starts_as_a_visit(&wanted, last_folder.as_deref());

        // Restore the last session, unless this is a visit to other files.
        if !app.visiting {
            app.resume_session();
            app.active = app.settings.active.min(app.tabs.len().saturating_sub(1));
        }
        for p in wanted {
            if p.is_dir() {
                app.queue.push(Action::OpenFolder(p));
            } else if p.is_file() {
                app.queue.push(Action::OpenPath(p));
            } else {
                // A path that does not exist yet: start a file with that name.
                app.new_file();
                if let Some(b) = app.tabs.last_mut() {
                    b.set_path(p);
                    b.dirty = true;
                }
            }
        }
        app.resolve_python();
        crate::open_files::set_context(&cc.egui_ctx);
        cc.egui_ctx.add_bytes_loader(app.pictures.clone());
        app
    }

    // ------------------------------------------------------------ state ----

    fn project(&self) -> Option<&Path> {
        self.explorer.root.as_deref()
    }

    fn active_buf(&mut self) -> Option<&mut Buffer> {
        self.tabs.get_mut(self.active)
    }

    fn tab_index(&self, id: Id) -> Option<usize> {
        self.tabs.iter().position(|b| b.id == id)
    }

    fn next_serial(&mut self) -> u64 {
        self.serial += 1;
        self.serial
    }

    fn toast(&mut self, text: impl Into<String>, error: bool) {
        self.toast = Some(Toast {
            text: text.into(),
            born: Instant::now(),
            error,
        });
    }

    /// Finds the interpreter off the UI thread: probing PATH spawns processes,
    /// which must never cost a frame.
    fn resolve_python(&mut self) {
        let preferred = self.settings.python.clone();
        let project = self.project().map(|p| p.to_path_buf());
        let trusted = project.as_deref().is_some_and(|p| self.settings.trusts(p));
        let ctx = self.ctx.clone();
        let (tx, rx) = std::sync::mpsc::channel::<Search>();
        std::thread::spawn(move || {
            let found = runner::resolve(preferred, project.as_deref(), trusted);
            let _ = tx.send((found, project));
            ctx.request_repaint();
        });
        self.python_rx = Some(rx);
    }

    /// Takes the result of a search. A project interpreter that was held back
    /// is kept to ask about, once per folder until the app is started again.
    fn apply_found(&mut self, (found, project): Search) {
        self.python = found.python;
        self.python_version = found.version;
        self.venv_offer = match (project, found.held_back) {
            (Some(folder), Some(python)) if !self.venv_asked.contains(&folder) => {
                Some(VenvOffer { folder, python })
            }
            _ => None,
        };
    }

    /// Asks whether to use the project's own interpreter. Using it means
    /// running a program that came with the folder, so the user decides.
    fn offer_venv(&mut self) {
        if self.overlay.is_open() {
            return;
        }
        let Some(offer) = self.venv_offer.take() else {
            return;
        };
        if self.project() != Some(offer.folder.as_path()) {
            return;
        }
        self.venv_asked.push(offer.folder.clone());
        let folder = offer
            .folder
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let env = offer
            .python
            .strip_prefix(&offer.folder)
            .ok()
            .and_then(|rest| rest.components().next())
            .map(|c| c.as_os_str().to_string_lossy().to_string())
            .unwrap_or_default();
        let s = self.next_serial();
        // Neither button is prominent, so Return takes the first one and
        // cannot agree by accident: the sheet may open while the user types.
        self.overlay = Overlay::Confirm(Confirm::new(
            "Use the Python in this folder?",
            &format!(
                "“{folder}” has its own Python in “{env}”. Using it means running a program from this folder, so only use it if you trust where the folder came from. Otherwise Stoke keeps to the Python installed on this computer."
            ),
            vec![
                ("Don’t Use".into(), Btn::Glass, vec![]),
                (
                    "Use This Python".into(),
                    Btn::Glass,
                    vec![Action::TrustFolder(offer.folder)],
                ),
            ],
            s,
        ));
    }

    fn start_dir(&self) -> PathBuf {
        self.tabs
            .get(self.active)
            .and_then(|b| b.path.as_ref())
            .and_then(|p| p.parent())
            .map(|p| p.to_path_buf())
            .or_else(|| self.project().map(|p| p.to_path_buf()))
            .unwrap_or_else(crate::settings::home_dir)
    }

    fn new_file(&mut self) {
        let n = self.tabs.iter().filter(|b| b.path.is_none()).count() + 1;
        let serial = self.next_serial();
        self.tabs.push(Buffer::untitled(serial, n));
        self.active = self.tabs.len() - 1;
    }

    fn open_path(&mut self, path: &Path, announce: bool) {
        if let Some(i) = self
            .tabs
            .iter()
            .position(|b| b.path.as_deref() == Some(path))
        {
            self.active = i;
            self.tabs[i].want_focus = true;
            return;
        }
        let serial = self.next_serial();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        // A workbook is not text. A helper process reads it, and its tab
        // shows the sheets when they arrive.
        let opened = if crate::office::is_workbook(&name) {
            Ok(Buffer::open_book(
                serial,
                path,
                crate::book::Book::open(path),
            ))
        } else {
            Buffer::open(serial, path)
        };
        match opened {
            Ok(b) => {
                // Replace a pristine "Untitled" tab instead of piling up tabs.
                if let Some(cur) = self.tabs.get(self.active)
                    && cur.path.is_none()
                    && !cur.dirty
                    && cur.text.is_empty()
                {
                    self.tabs.remove(self.active);
                }
                self.tabs.push(b);
                self.active = self.tabs.len() - 1;
                if announce {
                    self.persist();
                }
            }
            Err(e) => {
                if announce {
                    let name = path
                        .file_name()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_default();
                    self.toast(format!("Couldn’t open {name}: {e}"), true);
                }
            }
        }
    }

    fn close_index(&mut self, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        self.tabs.remove(i);
        if self.active > i || self.active >= self.tabs.len() {
            self.active = self.active.saturating_sub(1);
        }
        if let Some(b) = self.active_buf() {
            b.want_focus = true;
        }
        self.persist();
    }

    fn save_index(&mut self, i: usize) -> bool {
        let Some(b) = self.tabs.get_mut(i) else {
            return false;
        };
        match b.save() {
            Ok(()) => true,
            Err(e) => {
                let name = b.title.clone();
                self.toast(format!("Couldn’t save {name}: {e}"), true);
                false
            }
        }
    }

    /// Opens the folder and the files that were open when Stoke was last
    /// used on a project, beside whatever is open now.
    fn resume_session(&mut self) {
        if let Some(p) = self.settings.project.clone().filter(|p| p.is_dir()) {
            self.explorer.set_root(Some(p));
        }
        for f in self.settings.open_files.clone() {
            if f.is_file() {
                self.open_path(&f, false);
            }
        }
    }

    /// Whether the sidebar is showing.
    fn sidebar_shown(&self) -> bool {
        if self.visiting {
            self.visit_sidebar
        } else {
            self.settings.sidebar
        }
    }

    fn show_sidebar(&mut self, shown: bool) {
        if self.visiting {
            self.visit_sidebar = shown;
        } else {
            self.settings.sidebar = shown;
        }
    }

    fn persist(&mut self) {
        // A visit leaves the saved folder and files as they were.
        if !self.visiting {
            self.settings.project = self.explorer.root.clone();
            self.settings.open_files = self.tabs.iter().filter_map(|b| b.path.clone()).collect();
            self.settings.active = self.active;
        }
        self.settings.output_h = self.output_h;
        self.settings.save();
    }

    // ---------------------------------------------------------- commands ----

    fn shortcut_text(&self, ctx: &Context, action: &Action) -> String {
        let want = std::mem::discriminant(action);
        shortcuts()
            .into_iter()
            .find(|(_, a)| std::mem::discriminant(a) == want)
            .map(|(s, _)| ctx.format_shortcut(&s))
            .unwrap_or_default()
    }

    fn command_items(&self, ctx: &Context) -> Vec<PaletteItem> {
        let mut v: Vec<(&str, Action)> = vec![
            ("New File", Action::NewFile),
            ("Open File…", Action::OpenFileDialog),
            ("Open Folder…", Action::OpenFolderDialog),
            ("Go to File…", Action::QuickOpen),
            ("Save", Action::Save),
            ("Save As…", Action::SaveAs),
            ("Save All", Action::SaveAll),
            ("Close Tab", Action::CloseActive),
            ("Run", Action::Run),
            ("Stop", Action::Stop),
            ("Run Arguments…", Action::RunArgsPrompt),
            ("Find…", Action::Find),
            ("Find and Replace…", Action::Replace),
            ("Go to Line…", Action::GotoLinePrompt),
            ("Reading View", Action::ToggleReading),
            ("Toggle Sidebar", Action::ToggleSidebar),
            ("Toggle Output", Action::ToggleOutput),
            ("Clear Output", Action::ClearOutput),
            ("Copy Output", Action::CopyOutput),
            ("Switch Appearance", Action::ToggleAppearance),
            ("Reduce Transparency", Action::ToggleTransparency),
            ("Reduce Motion", Action::ToggleMotion),
            ("Increase Text Size", Action::ZoomIn),
            ("Decrease Text Size", Action::ZoomOut),
            ("Reset Text Size", Action::ZoomReset),
            ("Choose Python Interpreter…", Action::PickInterpreter),
            ("Refresh File Tree", Action::RefreshTree),
        ];
        v.retain(|(_, a)| !matches!(a, Action::Stop) || self.runner.running);
        v.into_iter()
            .map(|(title, action)| PaletteItem {
                title: title.to_string(),
                detail: self.shortcut_text(ctx, &action),
                action,
            })
            .collect()
    }

    fn more_menu(&self, ctx: &Context, anchor: Pos2) -> Menu {
        let k = |a: &Action| self.shortcut_text(ctx, a);
        let item = |label: &str, a: Action| Entry::item(label, k(&a), a);
        let entries = vec![
            item("New File", Action::NewFile),
            item("Open File…", Action::OpenFileDialog),
            item("Open Folder…", Action::OpenFolderDialog),
            Entry::Separator,
            item("Save", Action::Save),
            item("Save As…", Action::SaveAs),
            item("Close Tab", Action::CloseActive),
            Entry::Separator,
            item("Find…", Action::Find),
            item("Go to Line…", Action::GotoLinePrompt),
            item("Go to File…", Action::QuickOpen),
            Entry::Separator,
            item("Show Output", Action::ToggleOutput),
            item("Run Arguments…", Action::RunArgsPrompt),
            item("Python Interpreter…", Action::PickInterpreter),
            Entry::Separator,
            Entry::check(
                "Dark Appearance",
                self.env.theme.dark(),
                Action::ToggleAppearance,
            ),
            Entry::check(
                "Reduce Transparency",
                self.settings.reduce_transparency,
                Action::ToggleTransparency,
            ),
            Entry::check(
                "Reduce Motion",
                self.settings.reduce_motion,
                Action::ToggleMotion,
            ),
        ];
        let serial = self.serial;
        Menu::new(format!("more-{serial}"), anchor, true, entries)
    }

    fn perform(&mut self, ctx: &Context, action: Action) {
        // A workbook is shown, not edited, and its tab has no text. Nothing
        // that saves, runs or searches a tab's text applies to it.
        let on_a_workbook = self.tabs.get(self.active).is_some_and(|b| b.book.is_some());
        if on_a_workbook
            && matches!(
                action,
                Action::Save
                    | Action::SaveAs
                    | Action::Run
                    | Action::Find
                    | Action::Replace
                    | Action::ToggleReading
                    | Action::GotoLinePrompt
                    | Action::GotoLine(_)
            )
        {
            return;
        }
        match action {
            Action::NewFile => self.new_file(),
            Action::OpenFileDialog => {
                let s = self.next_serial();
                self.overlay = Overlay::Files(FileDialog::new(
                    FileMode::OpenFile,
                    &self.start_dir(),
                    "",
                    s,
                ));
            }
            Action::OpenFolderDialog => {
                let s = self.next_serial();
                let start = self
                    .project()
                    .map(|p| p.to_path_buf())
                    .unwrap_or_else(crate::settings::home_dir);
                let start = start.parent().map(|p| p.to_path_buf()).unwrap_or(start);
                self.overlay = Overlay::Files(FileDialog::new(FileMode::OpenFolder, &start, "", s));
            }
            Action::OpenPath(p) => self.open_path(&p, true),
            Action::OpenFolder(p) => {
                // Choosing a folder is starting on a project: from here on
                // the session is saved as usual.
                self.visiting = false;
                self.explorer.set_root(Some(p.clone()));
                self.settings.remember_project(&p);
                self.settings.sidebar = true;
                self.resolve_python();
                self.persist();
            }
            Action::ReopenSession => {
                // The file in front stays in front; the project's own files
                // open behind it.
                let front = self.tabs.get(self.active).and_then(|b| b.path.clone());
                self.visiting = false;
                self.resume_session();
                if let Some(i) = front.and_then(|front| {
                    self.tabs
                        .iter()
                        .position(|b| b.path.as_deref() == Some(front.as_path()))
                }) {
                    self.active = i;
                }
                self.settings.sidebar = true;
                self.resolve_python();
                self.persist();
            }
            Action::Save => {
                let i = self.active;
                match self.tabs.get(i).map(|b| b.path.is_some()) {
                    Some(true) => {
                        if self.save_index(i) {
                            self.explorer.refresh();
                            let next = std::mem::take(&mut self.after_save);
                            self.queue.extend(next);
                        } else {
                            self.after_save.clear();
                        }
                    }
                    Some(false) => self.perform(ctx, Action::SaveAs),
                    None => {}
                }
            }
            Action::SaveAs => {
                if let Some(b) = self.tabs.get(self.active) {
                    let name = if b.path.is_some() {
                        b.title.clone()
                    } else {
                        "untitled.py".to_string()
                    };
                    let s = self.next_serial();
                    self.overlay = Overlay::Files(FileDialog::new(
                        FileMode::SaveAs,
                        &self.start_dir(),
                        &name,
                        s,
                    ));
                }
            }
            Action::SaveAsPath(p) => {
                let same = self.tabs.get(self.active).and_then(|b| b.path.as_ref()) == Some(&p);
                if p.exists() && !same {
                    let name = p
                        .file_name()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_default();
                    let s = self.next_serial();
                    self.overlay = Overlay::Confirm(Confirm::new(
                        &format!("Replace “{name}”?"),
                        "A file with this name already exists in this folder. Replacing it overwrites its contents.",
                        vec![
                            ("Cancel".into(), Btn::Glass, vec![]),
                            (
                                "Replace".into(),
                                Btn::Destructive,
                                vec![Action::SaveAsForce(p)],
                            ),
                        ],
                        s,
                    ));
                } else {
                    self.perform(ctx, Action::SaveAsForce(p));
                }
            }
            Action::SaveAsForce(p) => {
                let i = self.active;
                if let Some(b) = self.tabs.get_mut(i) {
                    b.set_path(p);
                    if self.save_index(i) {
                        self.explorer.refresh();
                        self.persist();
                        let next = std::mem::take(&mut self.after_save);
                        self.queue.extend(next);
                    } else {
                        self.after_save.clear();
                    }
                }
            }
            Action::SaveAll => {
                for i in 0..self.tabs.len() {
                    if self.tabs[i].dirty && self.tabs[i].path.is_some() {
                        self.save_index(i);
                    }
                }
                self.explorer.refresh();
            }
            Action::CloseActive => {
                if let Some(id) = self.tabs.get(self.active).map(|b| b.id) {
                    self.perform(ctx, Action::CloseTab(id));
                }
            }
            Action::CloseTab(id) => {
                let Some(i) = self.tab_index(id) else { return };
                if self.tabs[i].dirty {
                    self.active = i;
                    let name = self.tabs[i].title.clone();
                    let s = self.next_serial();
                    self.after_save = vec![Action::ForceClose(id)];
                    self.overlay = Overlay::Confirm(Confirm::new(
                        &format!("Save changes to “{name}”?"),
                        "Your changes will be lost if you don’t save them.",
                        vec![
                            (
                                "Don’t Save".into(),
                                Btn::Destructive,
                                vec![Action::ForceClose(id)],
                            ),
                            ("Cancel".into(), Btn::Glass, vec![]),
                            ("Save".into(), Btn::Prominent, vec![Action::Save]),
                        ],
                        s,
                    ));
                } else {
                    self.close_index(i);
                }
            }
            Action::ForceClose(id) => {
                self.after_save.clear();
                if let Some(i) = self.tab_index(id) {
                    self.close_index(i);
                }
            }
            Action::SelectTab(i) => {
                if i < self.tabs.len() {
                    self.active = i;
                    self.tabs[i].want_focus = true;
                }
            }
            Action::NextTab | Action::PrevTab => {
                let n = self.tabs.len();
                if n > 0 {
                    self.active = if matches!(action, Action::NextTab) {
                        (self.active + 1) % n
                    } else {
                        (self.active + n - 1) % n
                    };
                    self.tabs[self.active].want_focus = true;
                }
            }
            Action::Run => {
                let i = self.active;
                let Some(b) = self.tabs.get(i) else { return };
                if b.path.is_none() {
                    self.after_save = vec![Action::Run];
                    self.perform(ctx, Action::SaveAs);
                    return;
                }
                if b.dirty && !self.save_index(i) {
                    return;
                }
                let script = self.tabs[i].path.clone().unwrap();
                self.output_open = true;
                if let Some(rx) = self.python_rx.take() {
                    // Still probing: this is the one place worth waiting for it.
                    if let Ok(search) = rx.recv_timeout(Duration::from_secs(5)) {
                        self.apply_found(search);
                    }
                }
                let lang = self.tabs[i].lang;
                let args: Vec<String> =
                    self.run_args.split_whitespace().map(String::from).collect();
                let first_line = self.tabs[i].text.lines().next().unwrap_or("");
                let steps = crate::run::plan(
                    &crate::run::Request {
                        lang,
                        script: &script,
                        args: &args,
                        python: self.python.as_deref(),
                        first_line,
                        scratch: &|| {
                            crate::run::scratch_dir().map_err(|e| {
                                format!("Stoke could not make its folder for built programs: {e}.")
                            })
                        },
                    },
                    &crate::run::find_tool,
                );
                match steps {
                    Ok(steps) => self.runner.start(steps, &script),
                    Err(why) => {
                        self.runner.clear();
                        // The first line says what is wrong. Any after it say
                        // what to do about it, and are not themselves errors.
                        for (i, text) in why.lines().enumerate() {
                            self.runner.lines.push(runner::OutLine {
                                stream: if i == 0 { Stream::Err } else { Stream::Out },
                                text: text.to_string(),
                                done: true,
                                echo: None,
                                jump: OnceCell::new(),
                            });
                        }
                    }
                }
            }
            Action::Stop => {
                if self.runner.running {
                    self.runner.stop();
                }
            }
            Action::RunArgsPrompt => {
                let s = self.next_serial();
                self.overlay = Overlay::Prompt(Prompt::new(
                    "Run Arguments",
                    "Passed to your script on every run, separated by spaces.",
                    &self.run_args.clone(),
                    "Done",
                    Purpose::RunArgs,
                    s,
                ));
            }
            Action::SetRunArgs(a) => self.run_args = a,
            Action::ClearOutput => self.runner.clear(),
            Action::CopyOutput => {
                let all: Vec<&str> = self.runner.lines.iter().map(|l| l.text.as_str()).collect();
                ctx.copy_text(all.join("\n"));
                self.toast("Output copied", false);
            }
            Action::ToggleSidebar => self.show_sidebar(!self.sidebar_shown()),
            Action::ToggleOutput => self.output_open = !self.output_open,
            Action::ToggleAppearance => {
                self.settings.mode = self.settings.mode.flip();
                self.env.theme = Theme::of(self.settings.mode);
                self.env.theme.apply(ctx);
                self.persist();
            }
            Action::ToggleTransparency => {
                self.settings.reduce_transparency = !self.settings.reduce_transparency;
                self.env.reduce_transparency = self.settings.reduce_transparency;
                self.persist();
            }
            Action::ToggleMotion => {
                self.settings.reduce_motion = !self.settings.reduce_motion;
                motion::set_reduced(ctx, self.settings.reduce_motion);
                self.persist();
            }
            Action::OpenOutside => {
                let path = self.tabs.get(self.active).and_then(|b| b.path.clone());
                if let Some(path) = path
                    && let Err(why) = open_outside(&path)
                {
                    self.toast(format!("Couldn’t open it in another app: {why}"), true);
                }
            }
            Action::ToggleReading => {
                // Only prose has a reading view, and only a table a table
                // view; code stays in the editor.
                if let Some(b) = self.active_buf()
                    && (b.prose || b.table)
                {
                    b.reading = !b.reading;
                    b.want_focus = !b.reading;
                }
            }
            Action::Find | Action::Replace => {
                if self.tabs.is_empty() {
                    return;
                }
                // Find works on the text in the editor, so show it.
                if let Some(b) = self.active_buf() {
                    b.reading = false;
                }
                let sel = self.tabs.get(self.active).and_then(|b| b.selected_text());
                let was_open = self.find.open;
                self.find.open = true;
                if matches!(action, Action::Replace) {
                    self.find.with_replace = true;
                } else if !was_open {
                    self.find.with_replace = false;
                }
                if let Some(s) = sel {
                    self.find.query = s;
                }
                self.find.focus = true;
            }
            Action::FindNext | Action::FindPrev => {
                let forward = matches!(action, Action::FindNext);
                if !self.find.open {
                    self.perform(ctx, Action::Find);
                }
                if let Some(b) = self.tabs.get_mut(self.active) {
                    self.find.sync(b);
                    self.find.step(b, forward);
                }
            }
            Action::GotoLinePrompt => {
                if let Some(b) = self.tabs.get(self.active) {
                    let line = b.line.to_string();
                    let total = b.hl.line_count();
                    let s = self.next_serial();
                    self.overlay = Overlay::Prompt(Prompt::new(
                        "Go to Line",
                        &format!("Enter a line number from 1 to {total}."),
                        &line,
                        "Go",
                        Purpose::GotoLine,
                        s,
                    ));
                }
            }
            Action::GotoLine(n) => {
                if let Some(b) = self.active_buf() {
                    b.goto_line(n);
                }
            }
            Action::Commands => {
                let items = self.command_items(ctx);
                let s = self.next_serial();
                self.overlay = Overlay::Palette(Palette::new("Search commands", items, s));
            }
            Action::QuickOpen => {
                let Some(root) = self.project().map(|p| p.to_path_buf()) else {
                    self.perform(ctx, Action::OpenFileDialog);
                    return;
                };
                let items = explorer::walk_files(&root, 6000)
                    .into_iter()
                    .map(|p| {
                        let rel = p.strip_prefix(&root).unwrap_or(&p);
                        PaletteItem {
                            title: p
                                .file_name()
                                .map(|s| s.to_string_lossy().to_string())
                                .unwrap_or_default(),
                            detail: rel
                                .parent()
                                .map(|d| d.display().to_string())
                                .unwrap_or_default(),
                            action: Action::OpenPath(p.clone()),
                        }
                    })
                    .collect();
                let s = self.next_serial();
                self.overlay = Overlay::Palette(Palette::new("Go to file", items, s));
            }
            Action::MoreMenu(anchor) => {
                self.serial += 1;
                self.overlay = Overlay::Menu(self.more_menu(ctx, anchor));
            }
            Action::ContextMenu { pos, path, is_dir } => {
                let dir = if is_dir {
                    path.clone()
                } else {
                    path.parent().map(|p| p.to_path_buf()).unwrap_or_default()
                };
                let is_root = self.project() == Some(path.as_path());
                let mut entries = vec![
                    Entry::item("New File…", "", Action::NewFilePrompt(dir.clone())),
                    Entry::item("New Folder…", "", Action::NewFolderPrompt(dir)),
                ];
                if !is_root {
                    entries.push(Entry::Separator);
                    entries.push(Entry::item(
                        "Rename…",
                        "",
                        Action::RenamePrompt(path.clone()),
                    ));
                    entries.push(Entry::destructive(
                        "Delete",
                        Action::DeletePrompt(path.clone()),
                    ));
                }
                entries.push(Entry::Separator);
                entries.push(Entry::item("Copy Path", "", Action::CopyPath(path)));
                entries.push(Entry::item("Refresh", "", Action::RefreshTree));
                let s = self.next_serial();
                let mut menu = Menu::new(format!("ctx-{s}"), pos, false, entries);
                menu.width = 200.0;
                self.overlay = Overlay::Menu(menu);
            }
            Action::ZoomIn => self.settings.font_size = (self.settings.font_size + 1.0).min(28.0),
            Action::ZoomOut => self.settings.font_size = (self.settings.font_size - 1.0).max(9.0),
            Action::ZoomReset => self.settings.font_size = 13.5,
            Action::PickInterpreter => {
                let start = self
                    .python
                    .as_ref()
                    .and_then(|p| p.parent())
                    .filter(|p| p.is_dir())
                    .map(|p| p.to_path_buf())
                    .unwrap_or_else(|| self.start_dir());
                let s = self.next_serial();
                self.overlay =
                    Overlay::Files(FileDialog::new(FileMode::Interpreter, &start, "", s));
            }
            Action::TrustFolder(folder) => {
                self.settings.trust(&folder);
                self.persist();
                self.resolve_python();
            }
            Action::SetInterpreter(p) => {
                let version = runner::version_of(&p);
                if version.to_lowercase().starts_with("python") {
                    self.settings.python = Some(p.clone());
                    self.python = Some(p);
                    self.python_version = version;
                    // A picked interpreter comes first, so there is nothing
                    // left to ask about the folder's own, and a search that
                    // is still running must not replace the pick.
                    self.venv_offer = None;
                    self.python_rx = None;
                    self.persist();
                } else {
                    self.toast("That file doesn’t look like a Python interpreter", true);
                }
            }
            Action::NewFilePrompt(dir) => {
                let s = self.next_serial();
                self.overlay = Overlay::Prompt(Prompt::new(
                    "New File",
                    "",
                    "",
                    "Create",
                    Purpose::NewFile(dir),
                    s,
                ));
            }
            Action::NewFolderPrompt(dir) => {
                let s = self.next_serial();
                self.overlay = Overlay::Prompt(Prompt::new(
                    "New Folder",
                    "",
                    "",
                    "Create",
                    Purpose::NewFolder(dir),
                    s,
                ));
            }
            Action::CreateFile(p) => {
                let p = if p.extension().is_none() {
                    p.with_extension("py")
                } else {
                    p
                };
                if p.exists() {
                    self.toast("A file with that name already exists", true);
                } else if let Err(e) = std::fs::write(&p, "") {
                    self.toast(format!("Couldn’t create file: {e}"), true);
                } else {
                    self.explorer.reveal(&p);
                    self.open_path(&p, true);
                }
            }
            Action::CreateFolder(p) => {
                if let Err(e) = std::fs::create_dir(&p) {
                    self.toast(format!("Couldn’t create folder: {e}"), true);
                }
                self.explorer.refresh();
            }
            Action::RenamePrompt(p) => {
                let name = p
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                let s = self.next_serial();
                self.overlay = Overlay::Prompt(Prompt::new(
                    "Rename",
                    "",
                    &name,
                    "Rename",
                    Purpose::Rename(p),
                    s,
                ));
            }
            Action::Rename(from, name) => {
                let to = from.with_file_name(&name);
                if to.exists() {
                    self.toast("That name is already taken", true);
                } else if let Err(e) = std::fs::rename(&from, &to) {
                    self.toast(format!("Couldn’t rename: {e}"), true);
                } else {
                    for b in self.tabs.iter_mut() {
                        if let Some(bp) = b.path.clone() {
                            if bp == from {
                                b.set_path(to.clone());
                            } else if let Ok(rest) = bp.strip_prefix(&from) {
                                b.set_path(to.join(rest));
                            }
                        }
                    }
                    self.explorer.refresh();
                    self.persist();
                }
            }
            Action::DeletePrompt(p) => {
                let name = p
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                let what = if p.is_dir() {
                    "This folder and everything inside it"
                } else {
                    "This file"
                };
                let s = self.next_serial();
                self.overlay = Overlay::Confirm(Confirm::new(
                    &format!("Delete “{name}”?"),
                    &format!("{what} will be deleted permanently. You can’t undo this."),
                    vec![
                        ("Cancel".into(), Btn::Glass, vec![]),
                        ("Delete".into(), Btn::Destructive, vec![Action::Delete(p)]),
                    ],
                    s,
                ));
            }
            Action::Delete(p) => {
                let res = if p.is_dir() {
                    std::fs::remove_dir_all(&p)
                } else {
                    std::fs::remove_file(&p)
                };
                match res {
                    Ok(()) => {
                        let gone: Vec<Id> = self
                            .tabs
                            .iter()
                            .filter(|b| b.path.as_ref().is_some_and(|bp| bp.starts_with(&p)))
                            .map(|b| b.id)
                            .collect();
                        for id in gone {
                            if let Some(i) = self.tab_index(id) {
                                self.close_index(i);
                            }
                        }
                        self.explorer.refresh();
                    }
                    Err(e) => self.toast(format!("Couldn’t delete: {e}"), true),
                }
            }
            Action::CopyPath(p) => {
                ctx.copy_text(p.display().to_string());
                self.toast("Path copied", false);
            }
            Action::RefreshTree => self.explorer.refresh(),
            Action::Jump(p, line) => {
                self.open_path(&p, true);
                if let Some(b) = self
                    .tabs
                    .iter_mut()
                    .find(|b| b.path.as_deref() == Some(p.as_path()))
                {
                    b.goto_line(line);
                }
            }
            Action::Quit => {
                let dirty: Vec<String> = self
                    .tabs
                    .iter()
                    .filter(|b| b.dirty)
                    .map(|b| b.title.clone())
                    .collect();
                if dirty.is_empty() {
                    self.perform(ctx, Action::ForceQuit);
                } else {
                    let s = self.next_serial();
                    let msg = if dirty.len() == 1 {
                        format!("“{}” has changes that haven’t been saved.", dirty[0])
                    } else {
                        format!(
                            "{} files have changes that haven’t been saved.",
                            dirty.len()
                        )
                    };
                    self.overlay = Overlay::Confirm(Confirm::new(
                        "Quit without saving?",
                        &msg,
                        vec![
                            (
                                "Discard Changes".into(),
                                Btn::Destructive,
                                vec![Action::ForceQuit],
                            ),
                            ("Cancel".into(), Btn::Glass, vec![]),
                        ],
                        s,
                    ));
                }
            }
            Action::ForceQuit => {
                self.quitting = true;
                self.runner.stop_quiet();
                self.persist();
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_is_given_the_checked_path_in_a_form_it_takes() {
        let plain = |path: &str| plain_windows_path(Path::new(path));
        // The real place of a file, as Windows writes it, and as its file
        // manager wants it.
        assert_eq!(
            plain(r"\\?\C:\Users\a\book.xlsx"),
            Some(PathBuf::from(r"C:\Users\a\book.xlsx"))
        );
        assert_eq!(
            plain(r"C:\Users\a\book.xlsx"),
            Some(PathBuf::from(r"C:\Users\a\book.xlsx"))
        );
        // A file on another machine is not handed over.
        assert_eq!(plain(r"\\?\UNC\server\share\book.xlsx"), None);
        assert_eq!(plain(r"\\server\share\book.xlsx"), None);
        // The file manager reads a comma as the end of the path.
        assert_eq!(plain(r"\\?\C:\Users\a\one,two.xlsx"), None);
    }

    #[cfg(unix)]
    #[test]
    fn only_a_real_workbook_is_handed_to_another_app() {
        let dir = std::env::temp_dir().join(format!("stoke-outside-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("folder.xlsx")).unwrap();
        let real = dir.join("real.xlsx");
        // Every workbook is a zip file, and a zip file starts like this.
        std::fs::write(&real, b"PK\x03\x04 and the rest").unwrap();
        // A workbook's name on something else: a program that opens files
        // by what is in them would take this for a script.
        let script = dir.join("script.xlsx");
        std::fs::write(&script, "#!/bin/sh\necho run\n").unwrap();
        let empty = dir.join("empty.xlsx");
        std::fs::write(&empty, "").unwrap();
        let payload = dir.join("payload");
        std::fs::write(&payload, "#!/bin/sh\necho run\n").unwrap();
        // What a cloned repository can hold: a name that says workbook,
        // pointing at a program. The system would run what it points at.
        let disguised = dir.join("report.xlsx");
        std::os::unix::fs::symlink(&payload, &disguised).unwrap();
        let alias = dir.join("alias.xlsx");
        std::os::unix::fs::symlink(&real, &alias).unwrap();

        let real_place = std::fs::canonicalize(&real).unwrap();
        assert_eq!(outside_target(&real), Ok(real_place.clone()));
        // A link to a workbook is followed, and the workbook itself is what
        // is handed over.
        assert_eq!(outside_target(&alias), Ok(real_place));
        assert!(outside_target(&disguised).is_err());
        assert!(outside_target(&script).is_err());
        assert!(outside_target(&empty).is_err());
        assert!(outside_target(&payload).is_err());
        assert!(outside_target(&dir.join("folder.xlsx")).is_err());
        assert!(outside_target(&dir.join("gone.xlsx")).is_err());
        assert!(outside_target(Path::new("real.xlsx")).is_err());
        assert!(outside_target(Path::new("-a.xlsx")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn where_a_line_of_output_points_is_looked_up_once() {
        let file = std::env::temp_dir().join(format!("stoke-jump-{}.c", std::process::id()));
        std::fs::write(&file, "int main() {}\n").unwrap();
        let line = |stream, done| runner::OutLine {
            stream,
            text: format!("{}:1:5: error: nope", file.display()),
            done,
            echo: None,
            jump: OnceCell::new(),
        };

        let error = line(Stream::Err, true);
        assert_eq!(jump_of(&error, None), Some((file.clone(), 1)));
        // A line still being written is left alone, and so is what the
        // program itself printed.
        assert_eq!(jump_of(&line(Stream::Err, false), None), None);
        assert_eq!(jump_of(&line(Stream::Out, true), None), None);

        // The pane is redrawn many times a second. The disk is asked about a
        // line once, and the answer kept, so the file going away changes
        // nothing for a line already looked up.
        std::fs::remove_file(&file).unwrap();
        assert_eq!(jump_of(&error, None), Some((file.clone(), 1)));
        assert_eq!(jump_of(&line(Stream::Err, true), None), None);
    }

    #[test]
    fn opening_a_file_from_elsewhere_is_a_visit() {
        let base = std::env::temp_dir().join(format!("stoke-visit-{}", std::process::id()));
        let project = base.join("project");
        std::fs::create_dir_all(&project).unwrap();
        let inside = project.join("main.py");
        let outside = base.join("notes.md");
        std::fs::write(&inside, "").unwrap();
        std::fs::write(&outside, "").unwrap();
        let visit = |wanted: &[&Path], last: Option<&Path>| {
            let wanted: Vec<PathBuf> = wanted.iter().map(|p| p.to_path_buf()).collect();
            starts_as_a_visit(&wanted, last)
        };

        // Started with nothing to open: carry on where things were left.
        assert!(!visit(&[], Some(&project)));
        assert!(!visit(&[], None));
        // A file that belongs to the last folder is part of that work.
        assert!(!visit(&[&inside], Some(&project)));
        // A file from somewhere else is shown on its own...
        assert!(visit(&[&outside], Some(&project)));
        assert!(visit(
            &[&outside, &base.join("new-file.txt")],
            Some(&project)
        ));
        // ...as is any file when no folder was open before.
        assert!(visit(&[&inside], None));
        // Opening a folder is starting on a project, not a visit.
        assert!(!visit(&[&base], Some(&project)));
        assert!(!visit(&[&outside, &base], Some(&project)));
        // One file from the project among others keeps the project.
        assert!(!visit(&[&outside, &inside], Some(&project)));
    }
}
