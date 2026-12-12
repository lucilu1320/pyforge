//! Opening files that may not be what they are named.

use std::fs::File;
use std::path::Path;

/// Opens a regular file to be read. Anything else is refused: a folder, a
/// device, or a named pipe, which would otherwise hold the window up for as
/// long as nothing writes to it.
pub fn open_regular(path: &Path) -> std::io::Result<File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    // Without this, opening a named pipe waits until something writes to it.
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK);
    }
    let file = options.open(path)?;
    // Asked of the open file itself, so that nothing can be put in its place
    // between the asking and the reading.
    if !file.metadata()?.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "not a regular file",
        ));
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("stoke-files-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_file_is_opened_and_a_folder_is_not() {
        let dir = scratch("plain");
        let file = dir.join("a.txt");
        std::fs::write(&file, "hello").unwrap();
        let mut text = String::new();
        open_regular(&file)
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        assert_eq!(text, "hello");
        assert!(open_regular(&dir).is_err());
        assert!(open_regular(&dir.join("gone.txt")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_named_pipe_is_refused_at_once() {
        use std::os::unix::ffi::OsStrExt;
        let dir = scratch("pipe");
        let pipe = dir.join("slides.pptx");
        let name = std::ffi::CString::new(pipe.as_os_str().as_bytes()).unwrap();
        // SAFETY: `name` is a valid C string for the length of the call.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        // Nothing will ever write to this pipe. Opening it the plain way
        // would wait for a writer for ever, and the window with it.
        let started = std::time::Instant::now();
        assert!(open_regular(&pipe).is_err());
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
