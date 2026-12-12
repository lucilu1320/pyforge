//! Runs the current file and streams its output back.
//!
//! Output is read as raw chunks rather than lines, so a bare `input()` prompt
//! (no trailing newline) shows up immediately instead of hanging behind the
//! line buffer. The child gets `-u` for the same reason.

use std::cell::OnceCell;
use std::collections::VecDeque;
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::run::Step;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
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
    /// The file and line this line points at, once that has been looked up.
    pub jump: OnceCell<Option<(PathBuf, usize)>>,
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
    /// Steps still to come once the one running now succeeds.
    pending: VecDeque<Step>,
    /// Programs built for this run, deleted when it ends.
    temporary: Vec<PathBuf>,
    /// The folder the current step runs in. Paths in its output that are not
    /// absolute are relative to this.
    pub dir: Option<PathBuf>,
}

#[cfg(windows)]
pub(crate) fn hide_console(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}
#[cfg(not(windows))]
pub(crate) fn hide_console(_cmd: &mut Command) {}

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
            jump: OnceCell::new(),
        });
    }

    /// Runs `steps` one after another, each only if the one before it
    /// succeeded. `script` is the file being run, named at the top of the
    /// output.
    pub fn start(&mut self, steps: Vec<Step>, script: &Path) {
        if self.running {
            self.stop();
        }
        self.clear();
        self.note(format!(
            "{}  ·  {}",
            script
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default(),
            script.parent().unwrap_or(Path::new(".")).display()
        ));
        // Programs built for this run are Stoke's to delete, whether or not
        // the run gets as far as starting them.
        self.temporary = steps
            .iter()
            .filter(|step| step.temporary)
            .map(|step| step.program.clone())
            .collect();
        self.pending = steps.into();
        self.advance();
        if self.running {
            self.started = Some(Instant::now());
        }
    }

    /// Starts the next step, if there is one. Returns whether one is now
    /// running.
    fn advance(&mut self) -> bool {
        let Some(step) = self.pending.pop_front() else {
            return false;
        };
        if let Some(note) = &step.note {
            self.note(note.clone());
        }
        self.dir = Some(step.dir.clone());

        let mut cmd = Command::new(&step.program);
        cmd.args(&step.args)
            .current_dir(&step.dir)
            // A compiler is given nothing to read, so it can never sit
            // waiting for input that the user thinks is going to their program.
            .stdin(if step.interactive {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        hide_console(&mut cmd);
        own_group(&mut cmd);

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                self.lines.push(OutLine {
                    stream: Stream::Err,
                    text: format!("could not start {}: {e}", step.program.display()),
                    done: true,
                    echo: None,
                    jump: OnceCell::new(),
                });
                // Nothing ran, so there is no result to report: leave the
                // message to speak for itself.
                self.running = false;
                self.finish(None);
                return false;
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
        true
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
                jump: OnceCell::new(),
            }),
        }
    }

    pub fn stop(&mut self) {
        if let Some(c) = &self.child
            && let Ok(mut c) = c.lock()
        {
            kill_tree(&mut c);
        }
        self.finish(None);
    }

    /// Kills the child without reporting it; used when the app is closing.
    pub fn stop_quiet(&mut self) {
        if let Some(c) = &self.child
            && let Ok(mut c) = c.lock()
        {
            kill_tree(&mut c);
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
        self.pending.clear();
        // Programs compiled for this run have done their job.
        for program in self.temporary.drain(..) {
            let _ = std::fs::remove_file(program);
        }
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
                // A step that succeeded hands over to the next one. Only the
                // last step, or one that failed, ends the run.
                if code != Some(0) || !self.advance() {
                    self.finish(code);
                }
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
                            jump: OnceCell::new(),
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
                            jump: OnceCell::new(),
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

/// What the search for an interpreter settled on.
pub struct Found {
    /// The interpreter to run scripts with, if there is one.
    pub python: Option<PathBuf>,
    /// What it prints for `--version`. Empty when there is no interpreter.
    pub version: String,
    /// The project's own interpreter, when it was passed over because the
    /// folder is not trusted. It has not been run.
    pub held_back: Option<PathBuf>,
}

/// Settles on an interpreter: the one the user picked, then the project's
/// virtual environment, then the system's.
///
/// The project's own interpreter is only used, or even asked for its version,
/// when `trusted` says the user has agreed to it for this folder. Otherwise it
/// is reported in `held_back` and the system's interpreter is used instead.
pub fn resolve(picked: Option<PathBuf>, project: Option<&Path>, trusted: bool) -> Found {
    let picked = picked.filter(|p| p.components().count() == 1 || p.is_file());
    let (python, held_back) = match picked {
        Some(p) => (Some(p), None),
        None => match project.and_then(project_venv) {
            Some(venv) if trusted => (Some(venv), None),
            venv => (discover_system(), venv),
        },
    };
    let version = python.as_deref().map(version_of).unwrap_or_default();
    Found {
        python,
        version,
        held_back,
    }
}

/// The interpreter of a virtual environment inside `root`, if there is one.
///
/// This only looks. It must not run what it finds: a downloaded project can
/// put any program under one of these names.
pub fn project_venv(root: &Path) -> Option<PathBuf> {
    for venv in [".venv", "venv", "env"] {
        for rel in ["bin/python3", "bin/python", "Scripts/python.exe"] {
            let p = root.join(venv).join(rel);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

/// Finds an interpreter on PATH or where the system usually keeps one.
/// Gives a program a process group of its own, so that it and everything it
/// starts can be ended together.
#[cfg(unix)]
pub(crate) fn own_group(cmd: &mut Command) {
    use std::os::unix::process::CommandExt;
    cmd.process_group(0);
}

#[cfg(not(unix))]
pub(crate) fn own_group(_cmd: &mut Command) {}

/// Ends a program and whatever it started: the command a shell script is in
/// the middle of, a compiler's linker, a server it left running. Ending only
/// the program itself would leave those behind with nothing to stop them.
pub(crate) fn kill_tree(child: &mut Child) {
    // Only while it is still running. Once it has been waited for, its
    // number may have been given to some other program.
    if !matches!(child.try_wait(), Ok(None)) {
        return;
    }
    #[cfg(unix)]
    if let Ok(pid) = libc::pid_t::try_from(child.id())
        && pid > 0
    {
        // SAFETY: `kill` takes two integers and touches no memory. A negative
        // first argument addresses the process group the child leads, which
        // it does because `own_group` started it that way.
        unsafe {
            libc::kill(-pid, libc::SIGKILL);
        }
    }
    #[cfg(windows)]
    {
        // `taskkill /T` ends a program together with all it started.
        let system = std::env::var_os("SystemRoot")
            .map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
        let mut cmd = Command::new(system.join("System32").join("taskkill.exe"));
        cmd.args(["/T", "/F", "/PID"])
            .arg(child.id().to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        hide_console(&mut cmd);
        let _ = cmd.status();
    }
    let _ = child.kill();
}

fn discover_system() -> Option<PathBuf> {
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
    // On Windows these would be folders at the root of the current drive,
    // which any user of the machine may create.
    .find(|p| p.is_absolute() && p.is_file() && works(p))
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::{Mutex, MutexGuard};

    /// Tests that start programs run one at a time. Otherwise a script one
    /// test has just written can be refused ("text file busy") because
    /// another test was starting a program at that moment.
    static SPAWNING: Mutex<()> = Mutex::new(());

    fn one_at_a_time() -> MutexGuard<'static, ()> {
        SPAWNING.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A scratch folder that is removed when the test ends.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("stoke-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Writes a stand-in interpreter. Where a script can be made runnable,
    /// running it creates the file `marker`.
    fn fake_python(at: &Path, marker: &Path) {
        fs::create_dir_all(at.parent().unwrap()).unwrap();
        let script = format!(
            "#!/bin/sh\ntouch '{}'\necho 'Python 9.9.9'\n",
            marker.display()
        );
        fs::write(at, script).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(at, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    /// Where a virtual environment in `root` keeps its interpreter.
    fn venv_python(root: &Path) -> PathBuf {
        let rel = if cfg!(windows) {
            "Scripts/python.exe"
        } else {
            "bin/python3"
        };
        root.join(".venv").join(rel)
    }

    #[test]
    fn an_untrusted_folders_interpreter_is_held_back_and_not_run() {
        let _guard = one_at_a_time();
        let dir = Scratch::new("untrusted");
        let (venv, ran) = (venv_python(&dir.0), dir.0.join("ran"));
        fake_python(&venv, &ran);

        let found = resolve(None, Some(&dir.0), false);

        assert_ne!(found.python, Some(venv.clone()));
        assert_eq!(found.held_back, Some(venv));
        assert!(!ran.exists(), "the folder's interpreter was run");
    }

    #[test]
    fn a_trusted_folders_interpreter_is_used() {
        let _guard = one_at_a_time();
        let dir = Scratch::new("trusted");
        let (venv, ran) = (venv_python(&dir.0), dir.0.join("ran"));
        fake_python(&venv, &ran);

        let found = resolve(None, Some(&dir.0), true);

        assert_eq!(found.python, Some(venv));
        assert_eq!(found.held_back, None);
        #[cfg(unix)]
        assert_eq!(found.version, "Python 9.9.9");
    }

    #[test]
    fn a_picked_interpreter_comes_before_the_folders() {
        let _guard = one_at_a_time();
        let dir = Scratch::new("picked");
        let (venv, ran) = (venv_python(&dir.0), dir.0.join("ran"));
        fake_python(&venv, &ran);
        let picked = dir.0.join("elsewhere").join("python3");
        fake_python(&picked, &dir.0.join("picked-ran"));

        let found = resolve(Some(picked.clone()), Some(&dir.0), false);

        assert_eq!(found.python, Some(picked));
        assert_eq!(found.held_back, None);
        assert!(!ran.exists(), "the folder's interpreter was run");
    }

    #[test]
    fn a_folder_without_an_environment_holds_nothing_back() {
        let _guard = one_at_a_time();
        let dir = Scratch::new("plain");

        let found = resolve(None, Some(&dir.0), false);

        assert_eq!(project_venv(&dir.0), None);
        assert_eq!(found.held_back, None);
    }

    // ---- running steps ----------------------------------------------------

    #[cfg(unix)]
    fn sh(script: &str, interactive: bool) -> Step {
        Step {
            program: PathBuf::from("/bin/sh"),
            args: vec!["-c".into(), script.into()],
            dir: std::env::temp_dir(),
            note: None,
            interactive,
            temporary: false,
        }
    }

    /// Whether a process is still running.
    #[cfg(unix)]
    fn alive(pid: i32) -> bool {
        // SAFETY: signal 0 sends nothing. It only asks whether the process
        // could be signalled, which it can while it exists.
        if unsafe { libc::kill(pid, 0) } != 0 {
            return false;
        }
        // A program that has ended keeps its number until its parent collects
        // it, which is not this test's to do. `ps` marks such a one with a Z.
        let state = Command::new("ps")
            .args(["-o", "stat=", "-p", &pid.to_string()])
            .output()
            .map(|out| String::from_utf8_lossy(&out.stdout).to_string())
            .unwrap_or_default();
        !state.contains('Z')
    }

    /// Waits for `ready` to come true, as something a program does shortly
    /// after starting.
    #[cfg(unix)]
    fn wait_for(what: &str, mut ready: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !ready() {
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[cfg(unix)]
    #[test]
    fn stopping_a_run_also_stops_what_the_program_started() {
        let _guard = one_at_a_time();
        let dir = Scratch::new("tree");
        let note = dir.0.join("child.pid");
        // A script that starts something of its own and waits for it, as a
        // script that starts a server does.
        let script = format!("sleep 317 & echo $! > '{}'; wait", note.display());
        let mut runner = Runner::default();
        runner.start(vec![sh(&script, true)], Path::new("/p/serve.sh"));

        let mut child = 0;
        wait_for("the script did not start its own program", || {
            child = fs::read_to_string(&note)
                .ok()
                .and_then(|s| s.trim().parse().ok())
                .unwrap_or(0);
            child > 0
        });
        assert!(alive(child));

        runner.stop();

        wait_for("what the script started outlived Stop", || !alive(child));
    }

    #[cfg(unix)]
    #[test]
    fn a_build_that_is_stopped_leaves_no_program_behind() {
        let _guard = one_at_a_time();
        let dir = Scratch::new("halfbuilt");
        let program = dir.0.join("built");
        // A stand-in compiler that has written its output and is still busy.
        let compile = sh(&format!("touch '{}'; sleep 318", program.display()), false);
        let run = Step {
            program: program.clone(),
            args: Vec::new(),
            dir: dir.0.clone(),
            note: None,
            interactive: true,
            temporary: true,
        };
        let mut runner = Runner::default();
        runner.start(vec![compile, run], Path::new("/p/main.c"));
        wait_for("the stand-in compiler wrote nothing", || program.exists());

        runner.stop();

        assert!(!program.exists());
    }

    /// Lets a run finish, as the app does by asking every frame.
    #[cfg(unix)]
    fn run_to_end(runner: &mut Runner) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while runner.running {
            runner.poll();
            assert!(Instant::now() < deadline, "the run did not finish");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// What the programs wrote, leaving out Stoke's own notes.
    #[cfg(unix)]
    fn written(runner: &Runner) -> Vec<&str> {
        runner
            .lines
            .iter()
            .filter(|l| l.stream != Stream::Note)
            .map(|l| l.text.as_str())
            .collect()
    }

    #[cfg(unix)]
    #[test]
    fn steps_run_in_order_and_share_the_output() {
        let _guard = one_at_a_time();
        let mut runner = Runner::default();
        runner.start(
            vec![sh("echo one", false), sh("echo two", true)],
            Path::new("/p/main.c"),
        );
        run_to_end(&mut runner);

        assert_eq!(written(&runner), ["one", "two"]);
        assert_eq!(runner.last.map(|(code, _)| code), Some(Some(0)));
        // The file being run is named at the top.
        assert!(runner.lines[0].text.starts_with("main.c"));
        assert_eq!(runner.lines[0].stream, Stream::Note);
    }

    #[cfg(unix)]
    #[test]
    fn a_step_that_fails_stops_the_ones_after_it() {
        let _guard = one_at_a_time();
        let mut runner = Runner::default();
        runner.start(
            vec![sh("echo broken >&2; exit 3", false), sh("echo never", true)],
            Path::new("/p/main.c"),
        );
        run_to_end(&mut runner);

        assert_eq!(written(&runner), ["broken"]);
        assert_eq!(runner.last.map(|(code, _)| code), Some(Some(3)));
    }

    #[cfg(unix)]
    #[test]
    fn only_the_users_program_is_given_what_they_type() {
        let _guard = one_at_a_time();
        let mut runner = Runner::default();
        // A compiler that waited for input would hang the run. With nothing
        // to read, `cat` ends at once and the program after it starts.
        runner.start(
            vec![sh("cat", false), sh("read name; echo hello $name", true)],
            Path::new("/p/main.c"),
        );
        let deadline = Instant::now() + Duration::from_secs(20);
        while runner.stdin.is_none() {
            runner.poll();
            assert!(Instant::now() < deadline, "the program never started");
            assert!(runner.running, "the run ended before the program started");
            std::thread::sleep(Duration::from_millis(5));
        }
        runner.send_stdin("Asha");
        run_to_end(&mut runner);

        assert!(
            written(&runner).contains(&"hello Asha"),
            "{:?}",
            written(&runner)
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_step_announces_itself_and_a_built_program_is_deleted_afterwards() {
        use std::os::unix::fs::PermissionsExt;
        let _guard = one_at_a_time();
        let dir = Scratch::new("built");
        let program = dir.0.join("program");
        fs::write(&program, "#!/bin/sh\necho built\n").unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();

        let mut runner = Runner::default();
        runner.start(
            vec![
                Step {
                    note: Some("Compiling main.c".into()),
                    ..sh("true", false)
                },
                Step {
                    program: program.clone(),
                    args: vec![],
                    dir: dir.0.clone(),
                    note: None,
                    interactive: true,
                    temporary: true,
                },
            ],
            Path::new("/p/main.c"),
        );
        run_to_end(&mut runner);

        let notes: Vec<&str> = runner
            .lines
            .iter()
            .filter(|l| l.stream == Stream::Note)
            .map(|l| l.text.as_str())
            .collect();
        assert_eq!(notes.len(), 2, "{notes:?}");
        assert_eq!(notes[1], "Compiling main.c");
        assert_eq!(written(&runner), ["built"]);
        assert!(!program.exists(), "the built program was left behind");
        // Paths in the program's output are relative to where it ran.
        assert_eq!(runner.dir.as_deref(), Some(dir.0.as_path()));
    }
}
