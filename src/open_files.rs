//! Files the system asks PyForge to open: from the Finder (Open With, a
//! double-click once PyForge is the default) or by dropping them on the Dock
//! icon. On macOS these arrive as a message to the application, not as
//! command-line arguments, and can arrive before the window exists, so they
//! wait here until the app takes them.

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

static PENDING: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
static CONTEXT: OnceLock<egui::Context> = OnceLock::new();

/// Called once the UI exists, so that later arrivals wake it up.
pub fn set_context(ctx: &egui::Context) {
    let _ = CONTEXT.set(ctx.clone());
    // Anything that arrived before now is waiting: have it taken at once.
    ctx.request_repaint();
}

/// Queues paths to be opened and wakes the UI if it is idle.
// Only macOS hands files over this way; elsewhere only the tests call it.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn push(paths: Vec<PathBuf>) {
    if paths.is_empty() {
        return;
    }
    // A poisoned lock only means another thread panicked mid-push; the list
    // itself is still a list of paths.
    PENDING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .extend(paths);
    if let Some(ctx) = CONTEXT.get() {
        ctx.request_repaint();
    }
}

/// Takes everything queued so far, in the order it arrived.
pub fn take() -> Vec<PathBuf> {
    std::mem::take(&mut *PENDING.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Listens for the system's request to open files. Must run after the event
/// loop is made and before it runs: when PyForge is launched to open a file,
/// the request comes while the app is still starting up.
#[cfg(target_os = "macos")]
pub fn listen() {
    macos::install();
}

#[cfg(not(target_os = "macos"))]
pub fn listen() {}

#[cfg(target_os = "macos")]
mod macos {
    use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
    use objc2::{ffi, sel};
    use objc2_foundation::{NSArray, NSURL};

    /// The class of winit's application delegate. winit sets its own delegate
    /// when the event loop is made and panics if it is replaced, and the class
    /// has no method for opening files. So PyForge adds that one method to it.
    const WINIT_DELEGATE: &std::ffi::CStr = c"WinitApplicationDelegate";

    type OpenUrls = unsafe extern "C-unwind" fn(&AnyObject, Sel, &AnyObject, &NSArray<NSURL>);

    /// `-[NSApplicationDelegate application:openURLs:]`, which AppKit calls
    /// with the files to open, during start-up or while running.
    unsafe extern "C-unwind" fn open_urls(
        _this: &AnyObject,
        _cmd: Sel,
        _app: &AnyObject,
        urls: &NSArray<NSURL>,
    ) {
        let paths = urls.iter().filter_map(|url| url.to_file_path()).collect();
        super::push(paths);
    }

    pub fn install() {
        // The class exists once the event loop has been made.
        let Some(class) = AnyClass::get(WINIT_DELEGATE) else {
            eprintln!("pyforge: cannot receive files from the Finder: no {WINIT_DELEGATE:?} class");
            return;
        };
        let f: OpenUrls = open_urls;
        // SAFETY: the function matches the type encoding given: it returns
        // nothing (v) and takes self (@), the selector (:) and two objects
        // (@@). Adding a method to a registered class is allowed, and
        // `class_addMethod` leaves the class alone if it already has one.
        let added = unsafe {
            ffi::class_addMethod(
                class as *const AnyClass as *mut AnyClass,
                sel!(application:openURLs:),
                std::mem::transmute::<OpenUrls, Imp>(f),
                c"v@:@@".as_ptr(),
            )
        };
        if !added.as_bool() {
            eprintln!("pyforge: cannot receive files from the Finder: winit already handles them");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_handed_over_once_in_the_order_they_came() {
        push(vec![PathBuf::from("/tmp/a.py"), PathBuf::from("/tmp/b.py")]);
        push(vec![PathBuf::from("/tmp/project")]);

        assert_eq!(
            take(),
            vec![
                PathBuf::from("/tmp/a.py"),
                PathBuf::from("/tmp/b.py"),
                PathBuf::from("/tmp/project"),
            ]
        );
        assert_eq!(take(), Vec::<PathBuf>::new());
    }
}
