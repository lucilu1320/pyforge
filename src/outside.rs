//! Files Stoke does not show itself, and hands to the program the system
//! uses for them: a presentation, an older spreadsheet, a PDF.
//!
//! Handing a file to the system is what a double-click in the file manager
//! does, and for some files that means running them. So only kinds of
//! document are handed over, and only when the file really is one: where it
//! really is, a regular file, and starting with the bytes its kind starts
//! with. A cloned folder can hold a name that says "slides" on a link to a
//! program.

use std::path::{Path, PathBuf};

use egui::{Align, Align2, Layout, Rect, Ui, pos2, vec2};

use crate::fonts;
use crate::widgets::{self, Btn, Env};

/// The kinds of file that are handed over.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Slides,
    Sheet,
    Document,
    Pdf,
}

impl Kind {
    /// The kind of a file, going by its name. Nothing for a file that is
    /// not a document of a kind handed over.
    pub fn of(name: &str) -> Option<Kind> {
        let (_, ending) = name.rsplit_once('.')?;
        known(&ending.to_lowercase()).map(|(kind, _)| kind)
    }

    /// The kind of the file at `path`, if it is a document that is handed
    /// over: named like one and starting as one starts. A private key is
    /// text and ends in `.key`, as a Keynote presentation does, and only the
    /// presentation is a document.
    pub fn at(path: &Path) -> Option<Kind> {
        let name = path.file_name()?.to_string_lossy().to_lowercase();
        let kind = Kind::of(&name)?;
        let (_, ending) = name.rsplit_once('.')?;
        first_bytes(path)
            .is_ok_and(|start| starts_right(ending, &start))
            .then_some(kind)
    }

    /// What such a file is called.
    pub fn title(self) -> &'static str {
        match self {
            Kind::Slides => "Presentation",
            Kind::Sheet => "Spreadsheet",
            Kind::Document => "Document",
            Kind::Pdf => "PDF",
        }
    }
}

/// What the tab's own buttons ask for.
pub enum Ask {
    OpenInApp,
    QuickLook,
}

/// Draws the tab of a document that is handed to another app: what it is,
/// and the ways to see it.
pub fn show(
    ui: &mut Ui,
    env: &Env,
    (title, kind): (&str, Kind),
    rect: Rect,
    top_inset: f32,
) -> Option<Ask> {
    let t = env.theme;
    let mut child = widgets::child(ui, rect, Layout::top_down(Align::Min), ("outside", title));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    child.add_space(top_inset + 14.0);
    let summary = format!("{}  ·  Opens in its own app", kind.title());
    let head = crate::grid::heading(&mut child, t, rect.width(), title, &summary);

    let left = head.left() + 5.0;
    let words = match kind {
        // The newer kind has a view here, so say which this is.
        Kind::Sheet => "Stoke shows .xlsx workbooks. This kind of spreadsheet it does not.",
        Kind::Slides => "Stoke does not show presentations.",
        Kind::Document => "Stoke does not show this kind of document.",
        Kind::Pdf => "Stoke does not show PDFs.",
    };
    let p = child.painter().clone();
    widgets::text(
        &p,
        pos2(left, head.bottom() + 30.0),
        Align2::LEFT_CENTER,
        words,
        fonts::ui(13.0),
        t.label,
    );
    let how = if HAS_QUICK_LOOK {
        "Open it in the app your system uses for it, or take a quick look at it."
    } else {
        "Open it in the app your system uses for it."
    };
    widgets::text(
        &p,
        pos2(left, head.bottom() + 52.0),
        Align2::LEFT_CENTER,
        how,
        fonts::ui(13.0),
        t.label2,
    );

    let mut ask = None;
    let row = head.bottom() + 76.0;
    let open = Rect::from_min_size(pos2(left, row), vec2(124.0, 30.0));
    if widgets::push_button(
        &child,
        env,
        open,
        "outside.open",
        "Open in App",
        Btn::Glass,
        1.0,
    )
    .clicked()
    {
        ask = Some(Ask::OpenInApp);
    }
    if HAS_QUICK_LOOK {
        let look = Rect::from_min_size(pos2(open.right() + 10.0, row), vec2(112.0, 30.0));
        if widgets::push_button(
            &child,
            env,
            look,
            "outside.look",
            "Quick Look",
            Btn::Glass,
            1.0,
        )
        .clicked()
        {
            ask = Some(Ask::QuickLook);
        }
    }
    ask
}

/// The bytes a zip file starts with. The newer office formats are zip files.
const ZIP: &[u8] = b"PK\x03\x04";
/// The bytes the older office formats start with.
const OLD_OFFICE: &[u8] = b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1";

/// What a file with this ending is, and the bytes it has to start with. The
/// endings listed here are all that is ever handed over.
fn known(ending: &str) -> Option<(Kind, &'static [u8])> {
    Some(match ending {
        "pptx" | "pptm" | "ppsx" | "potx" | "key" | "odp" => (Kind::Slides, ZIP),
        "ppt" | "pps" => (Kind::Slides, OLD_OFFICE),
        "xlsx" | "xlsm" | "xlsb" | "ods" | "numbers" => (Kind::Sheet, ZIP),
        "xls" => (Kind::Sheet, OLD_OFFICE),
        "docx" | "docm" | "odt" | "pages" => (Kind::Document, ZIP),
        "doc" => (Kind::Document, OLD_OFFICE),
        "pdf" => (Kind::Pdf, b"%PDF-"),
        _ => return None,
    })
}

/// The first few bytes of a regular file.
fn first_bytes(path: &Path) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let mut start = Vec::new();
    crate::files::open_regular(path)?
        .take(8)
        .read_to_end(&mut start)?;
    Ok(start)
}

/// Whether a file with this ending may start with these bytes.
fn starts_right(ending: &str, start: &[u8]) -> bool {
    known(ending).is_some_and(|(_, bytes)| start.starts_with(bytes))
}

/// The file that is really handed over when `path` is opened in another
/// app, or why it is not.
pub fn target(path: &Path) -> Result<PathBuf, String> {
    let not_one = || "it is not the kind of file its name says".to_string();
    // Only a full path: one starting with `-` would be read as an option.
    if !path.is_absolute() {
        return Err("the file has no full path".to_string());
    }
    // Where the file really is. A name in a folder someone else made can be
    // a link to something quite different, and the system opens what a link
    // points at: it runs it, if that is a program.
    let real = std::fs::canonicalize(path).map_err(|e| e.to_string())?;
    let name = real.file_name().unwrap_or_default().to_string_lossy();
    let ending = name
        .rsplit_once('.')
        .map(|(_, ending)| ending.to_lowercase())
        .ok_or_else(not_one)?;
    // And what it is, not only what it is called. Some systems choose the
    // program by what is in a file, and would take a script with a
    // document's name for a script.
    // Only a regular file is read: a pipe or a device is turned down
    // without being waited on.
    let start = first_bytes(&real).map_err(|_| not_one())?;
    if !starts_right(&ending, &start) {
        return Err(not_one());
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

/// Starts a program that passes a file on. With `heard`, the program is one
/// that ends at once and says by how it ends whether it found an app for the
/// file: it is given a moment to say so, and a refusal comes back as an
/// error instead of a click that does nothing.
fn hand(program: &str, flags: &[&str], file: &Path, heard: bool) -> Result<(), String> {
    let mut child = std::process::Command::new(program)
        .args(flags)
        .arg(file)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let asked = std::time::Instant::now();
    while heard && asked.elapsed() < std::time::Duration::from_millis(700) {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(_)) => return Err("no app on this system opens it".to_string()),
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(10)),
            Err(_) => break,
        }
    }
    // Still busy, or not one to listen to. Wait for it off to one side, so
    // that it is not left behind as a finished process.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Hands a document to the app the system opens its kind with, where it can
/// be changed.
pub fn open_in_app(path: &Path) -> Result<(), String> {
    // The path that was checked is the very one handed over.
    let real = target(path)?;
    if cfg!(target_os = "macos") {
        hand("/usr/bin/open", &[], &real, true)
    } else if cfg!(windows) {
        // Windows reads the plainer form of a path more loosely than the
        // real one: it drops a dot or a space at the end of a folder's name.
        // The plain form is used only if it still names the very same file.
        let plain = plain_windows_path(&real)
            .filter(|plain| std::fs::canonicalize(plain).is_ok_and(|again| again == real))
            .ok_or_else(|| "its path cannot be given to another app".to_string())?;
        // The file manager says nothing useful by how it ends.
        hand("explorer", &[], &plain, false)
    } else {
        hand("xdg-open", &[], &real, true)
    }
}

/// Whether this system has a quick preview to offer.
pub const HAS_QUICK_LOOK: bool = cfg!(target_os = "macos");

/// Shows a document in the system's quick preview, without opening its app.
pub fn quick_look(path: &Path) -> Result<(), String> {
    if !HAS_QUICK_LOOK {
        return Err("this system has no quick preview".to_string());
    }
    // The preview stays up until it is closed, so it is not waited for.
    hand("/usr/bin/qlmanage", &["-p"], &target(path)?, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ZIP: &[u8] = b"PK\x03\x04 and the rest";
    const OLD_OFFICE: &[u8] = b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1 and the rest";

    #[test]
    fn documents_are_known_by_their_endings_and_nothing_else_is() {
        let cases: [(Kind, &[&str]); 4] = [
            (
                Kind::Slides,
                &[
                    "talk.pptx",
                    "TALK.PPTX",
                    "old.ppt",
                    "show.ppsx",
                    "deck.key",
                    "open.odp",
                ],
            ),
            (
                Kind::Sheet,
                &[
                    "old.xls",
                    "bin.xlsb",
                    "open.ods",
                    "mac.numbers",
                    "new.xlsx",
                    "macro.xlsm",
                ],
            ),
            (
                Kind::Document,
                &["letter.docx", "old.doc", "open.odt", "mac.pages"],
            ),
            (Kind::Pdf, &["paper.pdf", "PAPER.PDF"]),
        ];
        for (kind, names) in cases {
            for name in names {
                assert_eq!(Kind::of(name), Some(kind), "{name}");
            }
        }
        // Above all, nothing the system would run.
        for name in [
            "main.py",
            "notes.txt",
            "tool.sh",
            "run.command",
            "Thing.app",
            "setup.exe",
            "lib.jar",
            "disk.dmg",
            "install.pkg",
            "archive.zip",
            "page.html",
            // Written as text, and edited as text like any other file.
            "note.rtf",
            "pptx",
            "talk.pptx.sh",
        ] {
            assert_eq!(Kind::of(name), None, "{name}");
        }
    }

    #[test]
    fn a_file_has_to_start_as_its_kind_starts() {
        for ending in ["pptx", "xlsx", "docx", "key", "odt", "numbers"] {
            assert!(starts_right(ending, ZIP), "{ending}");
            assert!(!starts_right(ending, OLD_OFFICE), "{ending}");
            assert!(!starts_right(ending, b"#!/bin/sh\n"), "{ending}");
        }
        for ending in ["ppt", "xls", "doc"] {
            assert!(starts_right(ending, OLD_OFFICE), "{ending}");
            assert!(!starts_right(ending, ZIP), "{ending}");
        }
        assert!(starts_right("pdf", b"%PDF-1.7\n"));
        assert!(!starts_right("pdf", ZIP));
        // Too short to tell, or an ending that is not handed over at all.
        assert!(!starts_right("pptx", b"PK"));
        assert!(!starts_right("pdf", b""));
        assert!(!starts_right("sh", b"#!/bin/sh\n"));
    }

    #[test]
    fn a_text_file_with_a_documents_ending_is_still_a_text_file() {
        let dir = std::env::temp_dir().join(format!("stoke-kinds-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("folder.pptx")).unwrap();
        let write = |name: &str, bytes: &[u8]| {
            let path = dir.join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        };
        // A private key is text, and `.key` is also what Keynote calls its
        // presentations. Only the second is handed to another app.
        let secret = write("server.key", b"-----BEGIN PRIVATE KEY-----\nMIIE\n");
        let deck = write("deck.key", ZIP);
        assert_eq!(Kind::at(&secret), None);
        assert_eq!(Kind::at(&deck), Some(Kind::Slides));
        assert_eq!(
            Kind::at(&write("paper.pdf", b"%PDF-1.7\n")),
            Some(Kind::Pdf)
        );
        assert_eq!(Kind::at(&write("notes.pdf", b"just notes\n")), None);
        assert_eq!(Kind::at(&write("main.py", ZIP)), None);
        assert_eq!(Kind::at(&dir.join("folder.pptx")), None);
        assert_eq!(Kind::at(&dir.join("gone.pptx")), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_cannot_open_the_file_is_heard() {
        let file = Path::new("/tmp/talk.pptx");
        let sh = |script: &str| hand("/bin/sh", &["-c", script, "sh"], file, true);
        assert!(sh("exit 0").is_ok());
        // As when no app on the system opens that kind of file.
        assert!(sh("exit 1").is_err());
        // One that is still busy after a moment is left to get on with it.
        let started = std::time::Instant::now();
        assert!(sh("sleep 2").is_ok());
        assert!(started.elapsed() < std::time::Duration::from_millis(1800));
        // And one that is not listened to is not waited for at all.
        assert!(hand("/bin/sh", &["-c", "exit 1", "sh"], file, false).is_ok());
    }

    #[test]
    fn windows_is_given_the_checked_path_in_a_form_it_takes() {
        let plain = |path: &str| plain_windows_path(Path::new(path));
        // The real place of a file, as Windows writes it, and as its file
        // manager wants it.
        assert_eq!(
            plain(r"\\?\C:\Users\a\talk.pptx"),
            Some(PathBuf::from(r"C:\Users\a\talk.pptx"))
        );
        assert_eq!(
            plain(r"C:\Users\a\talk.pptx"),
            Some(PathBuf::from(r"C:\Users\a\talk.pptx"))
        );
        // A file on another machine is not handed over.
        assert_eq!(plain(r"\\?\UNC\server\share\talk.pptx"), None);
        assert_eq!(plain(r"\\server\share\talk.pptx"), None);
        // The file manager reads a comma as the end of the path.
        assert_eq!(plain(r"\\?\C:\Users\a\one,two.pptx"), None);
    }

    #[cfg(unix)]
    #[test]
    fn only_a_real_document_is_handed_to_another_app() {
        let dir = std::env::temp_dir().join(format!("stoke-outside-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("folder.pptx")).unwrap();
        let write = |name: &str, bytes: &[u8]| {
            let path = dir.join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        };
        let real = write("real.pptx", ZIP);
        let old = write("old.ppt", OLD_OFFICE);
        let paper = write("paper.pdf", b"%PDF-1.7\n");
        // A document's name on something else: a program that opens files by
        // what is in them would take this for a script.
        let script = write("script.pptx", b"#!/bin/sh\necho run\n");
        let empty = write("empty.pptx", b"");
        let payload = write("payload", b"#!/bin/sh\necho run\n");
        // What a cloned repository can hold: a name that says slides, on a
        // link to a program. The system would run what it points at.
        let disguised = dir.join("talk.pptx");
        std::os::unix::fs::symlink(&payload, &disguised).unwrap();
        let alias = dir.join("alias.pptx");
        std::os::unix::fs::symlink(&real, &alias).unwrap();

        let place = |path: &Path| std::fs::canonicalize(path).unwrap();
        assert_eq!(target(&real), Ok(place(&real)));
        assert_eq!(target(&old), Ok(place(&old)));
        assert_eq!(target(&paper), Ok(place(&paper)));
        // A link to a document is followed, and the document itself is what
        // is handed over.
        assert_eq!(target(&alias), Ok(place(&real)));
        for refused in [
            disguised,
            script,
            empty,
            payload,
            dir.join("folder.pptx"),
            dir.join("gone.pptx"),
            PathBuf::from("real.pptx"),
            PathBuf::from("-a.pptx"),
        ] {
            assert!(target(&refused).is_err(), "{}", refused.display());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
