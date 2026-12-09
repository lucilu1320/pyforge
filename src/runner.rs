//! Runs the current file and streams its output back.
//!
//! Output is read as raw chunks rather than lines, so a bare `input()` prompt
//! (no trailing newline) shows up immediately instead of hanging behind the
//! line buffer. The child gets `-u` for the same reason.

use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Stream {
    Out,
    Err,
    Note,
}

pub struct OutLine {
    pub stream: Stream,
    pub text: String,
    pub done: bool,
    /// Byte offset where typed input was appended to a prompt, if any.
    pub echo: Option<usize>,
}

enum Msg {
    Chunk(Stream, String),
    Exit(Option<i32>),
}

#[derive(Default)]
pub struct Runner {
    child: Option<Arc<Mutex<Child>>>,
    stdin: Option<std::process::ChildStdin>,
    rx: Option<Receiver<Msg>>,
    pub lines: Vec<OutLine>,
    pub running: bool,
    pub started: Option<Instant>,
    pub last: Option<(Option<i32>, Duration)>,
    pub input: String,
}

#[cfg(windows)]
fn hide_console(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}
#[cfg(not(windows))]
fn hide_console(_cmd: &mut Command) {}

impl Runner {
    pub fn clear(&mut self) {
        self.lines.clear();
        self.last = None;
    }

    pub fn note(&mut self, text: impl Into<String>) {
        self.lines.push(OutLine {
            stream: Stream::Note,
            text: text.into(),
            done: true,
            echo: None,
        });
    }

    pub fn start(&mut self, python: &Path, script: &Path, args: &str) {
        if self.running {
            self.stop();
        }
        self.clear();
        let dir = script.parent().unwrap_or(Path::new(".")).to_path_buf();
        let mut cmd = Command::new(python);
        cmd.arg("-u").arg(script);
        for a in args.split_whitespace() {
            cmd.arg(a);
        }
        cmd.current_dir(&dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        hide_console(&mut cmd);

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                self.lines.push(OutLine {
                    stream: Stream::Err,
                    text: format!("could not start {}: {e}", python.display()),
                    done: true,
                    echo: None,
                });
                return;
            }
        };

        let (tx, rx) = channel::<Msg>();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        self.stdin = child.stdin.take();

        if let Some(o) = stdout {
            pump(o, Stream::Out, tx.clone());
        }
        if let Some(e) = stderr {
            pump(e, Stream::Err, tx.clone());
        }

        let child = Arc::new(Mutex::new(child));
        let waiter = Arc::clone(&child);
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(Duration::from_millis(25));
                let status = {
                    waiter
                        .lock()
                        .ok()
                        .and_then(|mut c| c.try_wait().ok().flatten())
                };
                if let Some(st) = status {
                    let _ = tx.send(Msg::Exit(st.code()));
                    return;
                }
            }
        });

        self.child = Some(child);
        self.rx = Some(rx);
        self.running = true;
        self.started = Some(Instant::now());
        self.note(format!(
            "{}  ·  {}",
            script
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default(),
            dir.display()
        ));
    }

    pub fn send_stdin(&mut self, line: &str) {
        let Some(stdin) = self.stdin.as_mut() else {
            return;
        };
        let _ = stdin.write_all(line.as_bytes());
        let _ = stdin.write_all(b"\n");
        let _ = stdin.flush();
        // Echo what was typed on the prompt's own line, as a terminal would.
        match self.lines.last_mut() {
            Some(last) if !last.done => {
                last.echo = Some(last.text.len());
                last.text.push_str(line);
                last.done = true;
            }
            _ => self.lines.push(OutLine {
                stream: Stream::Note,
                text: line.to_string(),
                done: true,
                echo: Some(0),
            }),
        }
    }

    pub fn stop(&mut self) {
        if let Some(c) = &self.child
            && let Ok(mut c) = c.lock()
        {
            let _ = c.kill();
        }
        self.finish(None);
    }

    /// Kills the child without reporting it; used when the app is closing.
    pub fn stop_quiet(&mut self) {
        if let Some(c) = &self.child
            && let Ok(mut c) = c.lock()
        {
            let _ = c.kill();
        }
        self.finish(None);
    }

    fn finish(&mut self, code: Option<i32>) {
        let elapsed = self.started.take().map(|s| s.elapsed()).unwrap_or_default();
        if self.running {
            self.last = Some((code, elapsed));
        }
        self.running = false;
        self.child = None;
        self.stdin = None;
        self.rx = None;
        for l in self.lines.iter_mut() {
            l.done = true;
        }
    }

    /// Drains whatever arrived since the last frame. Returns true if anything
    /// changed, so the caller can keep the output panel pinned to the bottom.
    pub fn poll(&mut self) -> bool {
        let Some(rx) = self.rx.take() else {
            return false;
        };
        let mut dirty = false;
        let mut exit: Option<Option<i32>> = None;
        // Bounded per frame: a runaway print loop must not stall the UI.
        for _ in 0..512 {
            match rx.try_recv() {
                Ok(Msg::Chunk(s, t)) => {
                    dirty = true;
                    self.push_owned(s, t);
                }
                Ok(Msg::Exit(code)) => {
                    exit = Some(code);
                    break;
                }
                Err(_) => break,
            }
        }
        match exit {
            None => self.rx = Some(rx),
            Some(code) => {
                // The process is gone but its pipes may still hold the last
                // of its output; wait briefly for the readers to hit EOF.
                let deadline = Instant::now() + Duration::from_millis(300);
                while let Ok(msg) =
                    rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
                {
                    if let Msg::Chunk(s, t) = msg {
                        self.push_owned(s, t);
                    }
                }
                self.finish(code);
                dirty = true;
            }
        }
        dirty
    }

    /// Appends a chunk, continuing the previous line when it had no newline.
    fn push_owned(&mut self, stream: Stream, chunk: String) {
        let chunk = chunk.replace('\r', "");
        let mut rest = chunk.as_str();
        while !rest.is_empty() {
            let open = self
                .lines
                .last()
                .map(|l| !l.done && l.stream == stream)
                .unwrap_or(false);
            match rest.find('\n') {
                Some(i) => {
                    let (head, tail) = rest.split_at(i);
                    if open {
                        let last = self.lines.last_mut().unwrap();
                        last.text.push_str(head);
                        last.done = true;
                    } else {
                        self.lines.push(OutLine {
                            stream,
                            text: head.to_string(),
                            done: true,
                            echo: None,
                        });
                    }
                    rest = &tail[1..];
                }
                None => {
                    if open {
                        self.lines.last_mut().unwrap().text.push_str(rest);
                    } else {
                        self.lines.push(OutLine {
                            stream,
                            text: rest.to_string(),
                            done: false,
                            echo: None,
                        });
                    }
                    break;
                }
            }
        }
        // Keep memory bounded on chatty programs.
        if self.lines.len() > 8000 {
            let drop = self.lines.len() - 6000;
            self.lines.drain(0..drop);
        }
    }
}

fn pump<R: Read + Send + 'static>(r: R, stream: Stream, tx: Sender<Msg>) {
    std::thread::spawn(move || {
        let mut r = BufReader::new(r);
        let mut buf = [0u8; 4096];
        let mut pending: Vec<u8> = Vec::new();
        loop {
            match r.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    pending.extend_from_slice(&buf[..n]);
                    // Only emit up to the last valid UTF-8 boundary.
                    let text = match std::str::from_utf8(&pending) {
                        Ok(s) => {
                            let s = s.to_string();
                            pending.clear();
                            s
                        }
                        Err(e) => {
                            let good = e.valid_up_to();
                            let s = String::from_utf8_lossy(&pending[..good]).to_string();
                            pending.drain(..good);
                            if pending.len() > 8 {
                                pending.clear();
                            }
                            s
                        }
                    };
                    if !text.is_empty() && tx.send(Msg::Chunk(stream, text)).is_err() {
                        return;
                    }
                }
                Err(_) => break,
            }
        }
        if !pending.is_empty() {
            let _ = tx.send(Msg::Chunk(
                stream,
                String::from_utf8_lossy(&pending).to_string(),
            ));
        }
    });
}

/// Finds an interpreter: the project's virtual environment first, then PATH.
pub fn discover(project: Option<&Path>) -> Option<PathBuf> {
    if let Some(root) = project {
        for venv in [".venv", "venv", "env"] {
            for rel in ["bin/python3", "bin/python", "Scripts/python.exe"] {
                let p = root.join(venv).join(rel);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    let works = |program: &Path| {
        let mut cmd = Command::new(program);
        cmd.arg("--version")
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        hide_console(&mut cmd);
        cmd.status().map(|s| s.success()).unwrap_or(false)
    };
    for name in ["python3", "python", "py"] {
        if works(Path::new(name)) {
            return Some(PathBuf::from(name));
        }
    }
    // An app started from the Finder or a launcher gets a bare PATH, so also
    // look where Homebrew and the system put Python.
    [
        "/opt/homebrew/bin/python3",
        "/usr/local/bin/python3",
        "/usr/bin/python3",
    ]
    .iter()
    .map(PathBuf::from)
    .find(|p| p.is_file() && works(p))
}

pub fn version_of(python: &Path) -> String {
    let mut cmd = Command::new(python);
    cmd.arg("--version");
    hide_console(&mut cmd);
    match cmd.output() {
        Ok(o) => {
            let s = if o.stdout.is_empty() {
                o.stderr
            } else {
                o.stdout
            };
            String::from_utf8_lossy(&s).trim().to_string()
        }
        Err(_) => "not found".into(),
    }
}
