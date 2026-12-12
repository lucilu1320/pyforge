//! A workbook open in a tab: its sheets, read by a helper process.
//!
//! The window never reads a workbook itself (see `src/office.rs` for why).
//! It starts a second copy of Stoke with `--read-workbook <file>`, which
//! reads the file, writes the sheets to its output and ends. The window
//! waits for it on another thread, and stops it if it runs too long, grows
//! too large or writes too much. A workbook built to do harm can at worst
//! make its own tab say that it could not be read.

use std::ffi::OsString;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use crate::office::{self, Sheet};
use crate::runner;
use crate::table::Table;
use crate::word;

/// The argument that makes Stoke start as the helper instead of opening a
/// window.
pub const HELPER_FLAG: &str = "--read-workbook";
/// The same, to read a Word document.
pub const DOC_FLAG: &str = "--read-document";
/// What the helper exits with when it has a reason to give, on its error
/// output, for not reading the file.
const REFUSED: i32 = 2;

/// How far the helper may go before it is stopped.
pub struct Limits {
    pub time: Duration,
    /// Memory in use, in kilobytes.
    pub memory_kb: u64,
    /// Bytes of output.
    pub output: usize,
}

/// A workbook file larger than this is not read at all.
const MAX_FILE: u64 = 64 * 1024 * 1024;

pub const LIMITS: Limits = Limits {
    time: Duration::from_secs(10),
    memory_kb: 1024 * 1024,
    // Room for all the text the helper may send, and its framing.
    output: office::MAX_BOOK_BYTES + 1024 * 1024,
};

/// Runs a program that reads a workbook and returns what it wrote, unless
/// it fails or goes beyond a limit, in which case it is stopped and the
/// reason comes back in words for the user.
pub fn run_helper(program: &Path, args: &[OsString], limits: &Limits) -> Result<Vec<u8>, String> {
    let failed = || "The file could not be read.".to_string();
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    runner::hide_console(&mut cmd);
    runner::own_group(&mut cmd);
    let mut child = cmd
        .spawn()
        .map_err(|_| "Stoke could not start its reader.".to_string())?;

    // What the helper writes is gathered on threads of their own, so that it
    // is never left waiting for room to write while it is being watched.
    let cap = limits.output;
    let too_much = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&too_much);
    let stdout = child.stdout.take();
    let written = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(pipe) = stdout {
            let _ = pipe.take(cap as u64 + 1).read_to_end(&mut bytes);
        }
        if bytes.len() > cap {
            flag.store(true, Ordering::Relaxed);
        }
        bytes
    });
    let stderr = child.stderr.take();
    let said = std::thread::spawn(move || {
        let mut text = Vec::new();
        if let Some(mut pipe) = stderr {
            // The first lines are kept. The rest is read and dropped.
            let _ = pipe.by_ref().take(4096).read_to_end(&mut text);
            let _ = std::io::copy(&mut pipe, &mut std::io::sink());
        }
        String::from_utf8_lossy(&text).into_owned()
    });

    let started = Instant::now();
    let mut weighed = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {}
            Err(_) => {
                let _ = child.kill();
                return Err(failed());
            }
        }
        let why = if started.elapsed() > limits.time {
            Some("This file took too long to read, so Stoke stopped reading it.")
        } else if too_much.load(Ordering::Relaxed) {
            Some("This file is too large for Stoke to show.")
        } else if weighed.elapsed() > Duration::from_millis(150) {
            weighed = Instant::now();
            (memory_kb(child.id()) > limits.memory_kb)
                .then_some("Reading this file took too much memory, so Stoke stopped reading it.")
        } else {
            None
        };
        if let Some(why) = why {
            // The threads end by themselves once the helper is gone. They
            // are not waited for: nothing they hold is wanted any more.
            runner::kill_tree(&mut child);
            let _ = child.wait();
            return Err(why.to_string());
        }
        std::thread::sleep(Duration::from_millis(15));
    };
    let bytes = written.join().unwrap_or_default();
    let said = said.join().unwrap_or_default();
    // The limit can be passed in the moment before the helper ends.
    if too_much.load(Ordering::Relaxed) {
        return Err("This file is too large for Stoke to show.".to_string());
    }
    match status.code() {
        Some(0) => Ok(bytes),
        // Its own reason for not reading the file, on its first line.
        Some(REFUSED) => Err(said
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .map_or_else(failed, str::to_string)),
        // It failed some other way. What it printed is its own business.
        _ => Err(failed()),
    }
}

/// How much memory a process has in use, in kilobytes, or 0 if that cannot
/// be found out. macOS will not hold a process to a memory limit, so the
/// helper is weighed from outside while it runs.
#[cfg(unix)]
fn memory_kb(pid: u32) -> u64 {
    Command::new("ps")
        .args(["-o", "rss=", "-p", &pid.to_string()])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .and_then(|out| String::from_utf8_lossy(&out.stdout).trim().parse().ok())
        .unwrap_or(0)
}

/// On Windows the helper is not weighed. The time limit still holds.
#[cfg(not(unix))]
fn memory_kb(_pid: u32) -> u64 {
    0
}

/// What the helper does: reads the workbook and says what to write to its
/// output and its error output, and what to exit with.
pub fn answer(path: Option<&Path>) -> (i32, Vec<u8>, String) {
    let read = path
        .ok_or_else(|| "No workbook was named.".to_string())
        .and_then(office::read_workbook);
    match read {
        Ok(sheets) => (0, office::encode(&sheets), String::new()),
        Err(why) => (REFUSED, Vec::new(), why),
    }
}

/// The helper's answer for a Word document, as `answer` is for a workbook.
pub fn answer_document(path: Option<&Path>) -> (i32, Vec<u8>, String) {
    let read = path
        .ok_or_else(|| "No document was named.".to_string())
        .and_then(word::read_document);
    match read {
        Ok(markdown) => (0, word::encode(&markdown), String::new()),
        Err(why) => (REFUSED, Vec::new(), why),
    }
}

/// What Stoke does when it is started as the helper: `args` are what it was
/// started with, after its own name. Nothing, if it was not started as one.
pub fn helper(mut args: impl Iterator<Item = OsString>) -> Option<(i32, Vec<u8>, String)> {
    let flag = args.next()?;
    let file = args.next().map(std::path::PathBuf::from);
    if flag == HELPER_FLAG {
        Some(answer(file.as_deref()))
    } else if flag == DOC_FLAG {
        Some(answer_document(file.as_deref()))
    } else {
        None
    }
}

/// Why a file is not worth starting the helper for, if it is not: something
/// that is not a file, or one far larger than anything that could be shown.
fn not_worth_reading(path: &Path) -> Option<&'static str> {
    match std::fs::metadata(path) {
        Ok(file) if !file.is_file() => Some("This is not a file."),
        Ok(file) if file.len() > MAX_FILE => Some("This file is too large for Stoke to show."),
        _ => None,
    }
}

/// Has the helper read `path`, on a thread of its own, and sends back what
/// `finish` makes of the helper's answer.
fn read_in_helper<T: Send + 'static>(
    path: &Path,
    flag: &'static str,
    finish: fn(&[u8]) -> Result<T, String>,
) -> Receiver<Result<T, String>> {
    let (tx, rx) = channel();
    let file = path.to_path_buf();
    std::thread::spawn(move || {
        let read = std::env::current_exe()
            .map_err(|_| "Stoke could not start its reader.".to_string())
            .and_then(|stoke| {
                let args = [OsString::from(flag), file.into_os_string()];
                run_helper(&stoke, &args, &LIMITS)
            })
            .and_then(|bytes| finish(&bytes));
        let _ = tx.send(read);
    });
    rx
}

/// A Word document that is being read, has been read, or could not be.
pub struct Doc {
    state: DocState,
}

enum DocState {
    Reading(Receiver<Result<String, String>>),
    /// Its text has arrived and been handed to the tab.
    Shown,
    Failed(String),
}

impl Doc {
    /// A document that could not be read, and why.
    pub fn failed(why: &str) -> Doc {
        Doc {
            state: DocState::Failed(why.to_string()),
        }
    }

    /// Starts reading a document. Its text arrives later: see `arrived`.
    pub fn open(path: &Path) -> Doc {
        match not_worth_reading(path) {
            Some(why) => Doc::failed(why),
            None => Doc::waiting(read_in_helper(path, DOC_FLAG, word::decode)),
        }
    }

    /// A document whose text will come through `rx`.
    fn waiting(rx: Receiver<Result<String, String>>) -> Doc {
        Doc {
            state: DocState::Reading(rx),
        }
    }

    /// The document's text, the one time it arrives.
    pub fn arrived(&mut self) -> Option<String> {
        let DocState::Reading(rx) = &self.state else {
            return None;
        };
        match rx.try_recv() {
            Ok(Ok(markdown)) => {
                self.state = DocState::Shown;
                Some(markdown)
            }
            Ok(Err(why)) => {
                self.state = DocState::Failed(why);
                None
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.state = DocState::Failed("The document could not be read.".to_string());
                None
            }
        }
    }

    /// Whether the document is still being read.
    pub fn reading(&self) -> bool {
        matches!(self.state, DocState::Reading(_))
    }

    /// Why the document could not be read, if it could not.
    pub fn failure(&self) -> Option<&str> {
        match &self.state {
            DocState::Failed(why) => Some(why),
            _ => None,
        }
    }
}

/// One sheet, ready to be drawn.
pub struct Page {
    pub name: String,
    pub hidden: bool,
    pub cut: bool,
    pub text: String,
    pub table: Table,
}

enum State {
    Reading(Receiver<Result<Vec<Page>, String>>),
    Ready(Vec<Page>),
    Failed(String),
}

pub struct Book {
    state: State,
    /// Which sheet is showing.
    pub active: usize,
}

impl Book {
    /// Starts reading a workbook. The sheets arrive later: see `pages`.
    pub fn open(path: &Path) -> Book {
        match not_worth_reading(path) {
            Some(why) => Book::failed(why),
            // Each sheet's rows are found on that thread too, and not on
            // the one that draws the window: a large sheet takes a moment.
            None => Book::waiting(read_in_helper(path, HELPER_FLAG, |bytes| {
                office::decode(bytes).map(pages)
            })),
        }
    }

    /// A workbook whose sheets will come through `rx`.
    fn waiting(rx: Receiver<Result<Vec<Page>, String>>) -> Book {
        Book {
            state: State::Reading(rx),
            active: 0,
        }
    }

    /// A workbook that could not be read, and why.
    pub fn failed(why: &str) -> Book {
        Book {
            state: State::Failed(why.to_string()),
            active: 0,
        }
    }

    /// Takes the sheets in if they have arrived. Returns whether the
    /// workbook is still being read.
    pub fn reading(&mut self) -> bool {
        if let State::Reading(rx) = &self.state {
            match rx.try_recv() {
                Ok(Ok(pages)) => self.state = State::Ready(pages),
                Ok(Err(why)) => self.state = State::Failed(why),
                Err(std::sync::mpsc::TryRecvError::Empty) => return true,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.state = State::Failed("The workbook could not be read.".to_string());
                }
            }
        }
        false
    }

    /// The sheets, once read.
    pub fn pages(&self) -> Option<&[Page]> {
        match &self.state {
            State::Ready(pages) => Some(pages),
            _ => None,
        }
    }

    /// Why the workbook could not be read, if it could not.
    pub fn failure(&self) -> Option<&str> {
        match &self.state {
            State::Failed(why) => Some(why),
            _ => None,
        }
    }
}

fn pages(sheets: Vec<Sheet>) -> Vec<Page> {
    sheets
        .into_iter()
        .map(|sheet| Page {
            table: Table::read_sheet(&sheet.csv),
            name: sheet.name,
            hidden: sheet.hidden,
            cut: sheet.cut,
            text: sheet.csv,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join(name)
    }

    #[test]
    fn the_helper_answers_with_the_sheets_or_with_a_reason() {
        let (code, out, err) = answer(Some(&fixture("sample.xlsx")));
        assert_eq!((code, err.as_str()), (0, ""));
        let sheets = office::decode(&out).unwrap();
        assert_eq!(sheets.len(), 3);
        let pages = pages(sheets);
        assert_eq!(pages[0].name, "Hiring");
        assert_eq!(pages[0].table.rows(), 5);
        assert_eq!(pages[0].table.header[..2], ["A", "B"]);

        let (code, out, err) = answer(Some(&fixture("not-a-workbook.xlsx")));
        assert_eq!(code, REFUSED);
        assert!(out.is_empty());
        assert!(err.contains("workbook"), "{err}");
        assert_eq!(answer(None).0, REFUSED);
    }

    #[test]
    fn sheets_arrive_some_time_after_the_tab_opens() {
        let (tx, rx) = channel();
        let mut book = Book::waiting(rx);
        // Nothing yet: the tab says it is reading, and has no sheets.
        assert!(book.reading());
        assert!(book.pages().is_none() && book.failure().is_none());

        let sheets = office::decode(&answer(Some(&fixture("sample.xlsx"))).1).unwrap();
        tx.send(Ok(pages(sheets))).unwrap();
        assert!(!book.reading());
        assert_eq!(book.pages().map(<[Page]>::len), Some(3));

        // A reader that ends without an answer leaves a reason, not a tab
        // that says "reading" for ever.
        let (tx, rx) = channel::<Result<Vec<Page>, String>>();
        let mut book = Book::waiting(rx);
        drop(tx);
        assert!(!book.reading());
        assert!(book.failure().is_some());
    }

    #[test]
    fn the_helper_reads_what_it_is_asked_to_and_is_otherwise_not_a_helper() {
        let args =
            |list: &[&std::ffi::OsStr]| list.iter().map(|a| OsString::from(*a)).collect::<Vec<_>>();
        let book = fixture("sample.xlsx");
        let doc = fixture("sample.docx");

        let (code, out, _) =
            helper(args(&[HELPER_FLAG.as_ref(), book.as_os_str()]).into_iter()).unwrap();
        assert_eq!(code, 0);
        assert_eq!(office::decode(&out).unwrap().len(), 3);

        let (code, out, _) =
            helper(args(&[DOC_FLAG.as_ref(), doc.as_os_str()]).into_iter()).unwrap();
        assert_eq!(code, 0);
        assert!(word::decode(&out).unwrap().starts_with("# Hiring report\n"));

        // A document given to the workbook reader is refused, not guessed at.
        let (code, out, why) =
            helper(args(&[HELPER_FLAG.as_ref(), doc.as_os_str()]).into_iter()).unwrap();
        assert_eq!((code, out.len()), (REFUSED, 0));
        assert!(!why.is_empty());

        // Started any other way, Stoke is the app and opens a window.
        assert!(helper(args(&[doc.as_os_str()]).into_iter()).is_none());
        assert!(helper(args(&[]).into_iter()).is_none());
    }

    #[test]
    fn a_documents_text_arrives_once_some_time_after_the_tab_opens() {
        let (tx, rx) = channel();
        let mut doc = Doc::waiting(rx);
        assert!(doc.reading());
        assert_eq!(doc.arrived(), None);

        tx.send(Ok("# Title\n".to_string())).unwrap();
        assert_eq!(doc.arrived().as_deref(), Some("# Title\n"));
        // It is handed over once. After that the tab has it.
        assert_eq!(doc.arrived(), None);
        assert!(!doc.reading() && doc.failure().is_none());

        // A reader that ends without an answer leaves a reason.
        let (tx, rx) = channel::<Result<String, String>>();
        let mut doc = Doc::waiting(rx);
        drop(tx);
        assert_eq!(doc.arrived(), None);
        assert!(!doc.reading() && doc.failure().is_some());
    }

    #[cfg(unix)]
    fn sh(script: &str, limits: &Limits) -> Result<Vec<u8>, String> {
        run_helper(
            Path::new("/bin/sh"),
            &[OsString::from("-c"), OsString::from(script)],
            limits,
        )
    }

    #[cfg(unix)]
    const ROOMY: Limits = Limits {
        time: Duration::from_secs(20),
        memory_kb: 4 * 1024 * 1024,
        output: 1024 * 1024,
    };

    #[cfg(unix)]
    #[test]
    fn what_the_helper_writes_comes_back() {
        assert_eq!(
            sh("printf 'sheets go here'", &ROOMY).unwrap(),
            b"sheets go here"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_helper_that_gives_a_reason_has_it_passed_on() {
        let why = sh("echo 'This file is not a workbook.' >&2; exit 2", &ROOMY).unwrap_err();
        assert_eq!(why, "This file is not a workbook.");
        // One that just fails gets words of Stoke's own, not its noise.
        let why = sh(
            "echo 'thread main panicked at foo.rs' >&2; exit 101",
            &ROOMY,
        )
        .unwrap_err();
        assert!(!why.contains("panicked"), "{why}");
        assert!(why.ends_with('.'), "{why}");
    }

    #[cfg(unix)]
    #[test]
    fn a_helper_that_takes_too_long_is_stopped() {
        let limits = Limits {
            time: Duration::from_millis(300),
            ..ROOMY
        };
        let started = Instant::now();
        let why = sh("sleep 319", &limits).unwrap_err();
        assert!(why.contains("too long"), "{why}");
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[cfg(unix)]
    #[test]
    fn a_helper_that_writes_too_much_is_stopped() {
        let limits = Limits {
            output: 10_000,
            ..ROOMY
        };
        let started = Instant::now();
        // Without the limit this would write for as long as it was let.
        let why = sh("yes 'a sheet with no end'", &limits).unwrap_err();
        assert!(why.contains("too large"), "{why}");
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[cfg(unix)]
    #[test]
    fn a_helper_that_grows_too_large_is_stopped() {
        let limits = Limits {
            memory_kb: 60 * 1024,
            ..ROOMY
        };
        let started = Instant::now();
        // A shell holding a few hundred megabytes in one variable.
        let script = "x=$(head -c 300000000 /dev/zero | tr '\\0' a); sleep 320";
        let why = sh(script, &limits).unwrap_err();
        assert!(why.contains("too much memory"), "{why}");
        assert!(started.elapsed() < Duration::from_secs(15));
    }
}
