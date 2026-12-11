//! Loads the pictures a document shows, and nothing else.
//!
//! A Markdown file can name any path as a picture. Left to the toolkit's own
//! file loader, opening a downloaded README could make PyForge read a device
//! such as `/dev/zero` without end, or pull in a file of any size from
//! anywhere on disk. So that loader is not installed. This one only reads an
//! ordinary file of bounded size that lies inside the document's own folder.
//!
//! The folder is never taken from the address. The reading view registers
//! each document's folder here and gets back a key that is random for every
//! run of the app. A document cannot know that key, so it cannot write an
//! address that names some other folder as its own.

use std::collections::HashMap;
use std::collections::hash_map::RandomState;
use std::fs::File;
use std::hash::BuildHasher as _;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use egui::load::{Bytes, BytesLoadResult, BytesLoader, BytesPoll, LoadError};

use crate::reader::percent_decoded;

/// Addresses this loader answers to. Nothing else in the app produces them.
const SCHEME: &str = "pyforge-doc://";
/// The largest picture that will be read.
pub const MAX_BYTES: u64 = 16 * 1024 * 1024;

/// Why a picture was not loaded.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refused {
    /// Not one of this loader's addresses.
    NotOurs,
    /// The address carries a key no open document was given.
    UnknownDocument,
    /// No such file, or it could not be opened.
    Missing,
    /// The path leads out of the document's folder.
    Outside,
    /// A folder, a device, or anything else that is not an ordinary file.
    NotAFile,
    /// Larger than [`MAX_BYTES`].
    TooLarge,
}

/// Each address asked for, with the picture's bytes or why it was refused.
type Seen = HashMap<String, Result<Arc<[u8]>, Refused>>;

/// A poisoned lock only means another thread panicked while holding it. The
/// maps behind these locks are still whole, so carry on with them.
fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// The loader egui asks for the bytes of a document's pictures.
#[derive(Default)]
pub struct DocPictures {
    /// Seeded at random for each run, so keys cannot be worked out.
    keys: RandomState,
    /// The folder each key stands for.
    folders: Mutex<HashMap<String, PathBuf>>,
    /// What each address gave last time, so a picture is read once.
    seen: Mutex<Seen>,
}

impl DocPictures {
    /// Registers a document's folder and returns the prefix that turns a path
    /// written in that document into an address for this loader. None if the
    /// folder cannot be found.
    pub fn scheme_for(&self, folder: &Path) -> Option<String> {
        let folder = std::fs::canonicalize(folder).ok()?;
        let key = format!("{:016x}", self.keys.hash_one(&folder));
        locked(&self.folders).entry(key.clone()).or_insert(folder);
        Some(format!("{SCHEME}{key}/"))
    }

    /// Where the file behind an address really is, if that is inside the
    /// folder of the document it was registered for.
    fn locate(&self, uri: &str) -> Result<PathBuf, Refused> {
        let (key, written) = uri
            .strip_prefix(SCHEME)
            .and_then(|rest| rest.split_once('/'))
            .ok_or(Refused::NotOurs)?;
        let folder = locked(&self.folders)
            .get(key)
            .cloned()
            .ok_or(Refused::UnknownDocument)?;
        let written = percent_decoded(written);
        // Joining an absolute path would throw the folder away.
        if written.starts_with(['/', '\\']) || Path::new(&written).is_absolute() {
            return Err(Refused::Outside);
        }
        // Resolving the path follows every `..` and symbolic link, so what
        // is checked is where the file really is, not how it was written.
        let path = std::fs::canonicalize(folder.join(written)).map_err(|_| Refused::Missing)?;
        if path.starts_with(&folder) {
            Ok(path)
        } else {
            Err(Refused::Outside)
        }
    }

    /// Reads the picture behind an address, or says why not.
    fn read(&self, uri: &str) -> Result<Arc<[u8]>, Refused> {
        let path = self.locate(uri)?;
        // Look before opening: opening a pipe or a device can block.
        let looked = std::fs::metadata(&path).map_err(|_| Refused::Missing)?;
        if !looked.is_file() {
            return Err(Refused::NotAFile);
        }
        let file = File::open(&path).map_err(|_| Refused::Missing)?;
        // Then judge the file that was actually opened, in case something
        // else was put at that path in between.
        let opened = file.metadata().map_err(|_| Refused::Missing)?;
        if !opened.is_file() {
            return Err(Refused::NotAFile);
        }
        if opened.len() > MAX_BYTES {
            return Err(Refused::TooLarge);
        }
        // And never take in more than the limit, even if the file grows.
        let mut bytes = Vec::new();
        file.take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| Refused::Missing)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(Refused::TooLarge);
        }
        Ok(bytes.into())
    }
}

impl BytesLoader for DocPictures {
    fn id(&self) -> &str {
        concat!(module_path!(), "::DocPictures")
    }

    fn load(&self, _ctx: &egui::Context, uri: &str) -> BytesLoadResult {
        if !uri.starts_with(SCHEME) {
            return Err(LoadError::NotSupported);
        }
        let mut seen = locked(&self.seen);
        match seen
            .entry(uri.to_string())
            .or_insert_with(|| self.read(uri))
        {
            Ok(bytes) => Ok(BytesPoll::Ready {
                size: None,
                bytes: Bytes::Shared(bytes.clone()),
                mime: None,
            }),
            Err(why) => Err(LoadError::Loading(format!("{why:?}"))),
        }
    }

    fn forget(&self, uri: &str) {
        locked(&self.seen).remove(uri);
    }

    fn forget_all(&self) {
        locked(&self.seen).clear();
    }

    fn byte_size(&self) -> usize {
        locked(&self.seen)
            .values()
            .map(|r| r.as_ref().map_or(0, |bytes| bytes.len()))
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A document folder `doc` beside a file the document must not reach.
    fn setting(name: &str) -> PathBuf {
        let base =
            std::env::temp_dir().join(format!("pyforge-pictures-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("doc").join("img")).unwrap();
        fs::write(base.join("doc").join("img").join("a b.png"), b"png").unwrap();
        fs::write(base.join("secret.png"), b"secret").unwrap();
        fs::canonicalize(&base).unwrap()
    }

    /// The address of something written in the document in `base/doc`.
    fn address(loader: &DocPictures, base: &Path, written: &str) -> String {
        format!("{}{written}", loader.scheme_for(&base.join("doc")).unwrap())
    }

    #[test]
    fn a_picture_inside_the_documents_folder_is_found() {
        let (loader, base) = (DocPictures::default(), setting("inside"));
        let want = base.join("doc").join("img").join("a b.png");
        for written in ["img/a b.png", "img/a%20b.png", "./img/../img/a b.png"] {
            assert_eq!(
                loader.locate(&address(&loader, &base, written)),
                Ok(want.clone()),
                "{written}"
            );
        }
        assert_eq!(
            loader
                .read(&address(&loader, &base, "img/a b.png"))
                .unwrap()[..],
            b"png"[..]
        );
    }

    #[test]
    fn a_document_cannot_reach_outside_its_folder() {
        let (loader, base) = (DocPictures::default(), setting("outside"));
        let absolute = base.join("secret.png").display().to_string();
        for written in [
            "../secret.png",
            "img/../../secret.png",
            "/etc/hosts",
            "/dev/zero",
            "%2Fdev%2Fzero",
            absolute.as_str(),
        ] {
            assert_eq!(
                loader.read(&address(&loader, &base, written)),
                Err(Refused::Outside),
                "{written}"
            );
        }
    }

    #[test]
    fn a_document_cannot_write_an_address_of_its_own() {
        let (loader, base) = (DocPictures::default(), setting("forged"));
        let real = address(&loader, &base, "");
        // Another run of the app would give the folder above a different key.
        let elsewhere = DocPictures::default()
            .scheme_for(&base)
            .expect("the folder exists");
        for forged in [
            format!("{SCHEME}{}/./secret.png", base.display()),
            format!("{SCHEME}{}/secret.png", base.display()),
            format!("{SCHEME}/secret.png"),
            format!("{SCHEME}0000000000000000/secret.png"),
            format!("{elsewhere}secret.png"),
        ] {
            assert_eq!(
                loader.read(&forged),
                Err(Refused::UnknownDocument),
                "{forged}"
            );
        }
        // Even its own real key only reaches its own folder.
        assert_eq!(
            loader.read(&format!("{real}../secret.png")),
            Err(Refused::Outside)
        );
    }

    #[test]
    fn keys_cannot_be_worked_out_from_the_folder() {
        let base = setting("keys");
        let (one, two) = (DocPictures::default(), DocPictures::default());
        assert_ne!(one.scheme_for(&base), two.scheme_for(&base));
        // Within one run a folder keeps its key, so pictures stay cached.
        assert_eq!(one.scheme_for(&base), one.scheme_for(&base));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_inside_the_folder_that_points_out_of_it_is_refused() {
        let (loader, base) = (DocPictures::default(), setting("symlink"));
        std::os::unix::fs::symlink("/dev/zero", base.join("doc").join("zero.png")).unwrap();
        std::os::unix::fs::symlink(base.join("secret.png"), base.join("doc").join("s.png"))
            .unwrap();
        for written in ["zero.png", "s.png"] {
            assert_eq!(
                loader.read(&address(&loader, &base, written)),
                Err(Refused::Outside),
                "{written}"
            );
        }
    }

    #[test]
    fn only_ordinary_files_of_bounded_size_are_read() {
        let (loader, base) = (DocPictures::default(), setting("kinds"));
        let read = |written: &str| loader.read(&address(&loader, &base, written));
        assert_eq!(read("img"), Err(Refused::NotAFile));
        assert_eq!(read("img/none.png"), Err(Refused::Missing));

        let big = base.join("doc").join("big.png");
        File::create(&big).unwrap().set_len(MAX_BYTES + 1).unwrap();
        assert_eq!(read("big.png"), Err(Refused::TooLarge));
        let fits = base.join("doc").join("fits.png");
        File::create(&fits).unwrap().set_len(MAX_BYTES).unwrap();
        assert_eq!(read("fits.png").map(|b| b.len() as u64), Ok(MAX_BYTES));
    }

    #[test]
    fn a_real_picture_comes_out_decoded() {
        use egui::load::{ImagePoll, SizeHint};
        let base = setting("decode");
        fs::write(
            base.join("doc").join("img").join("icon.png"),
            include_bytes!("../assets/icon-256.png"),
        )
        .unwrap();
        let loader = Arc::new(DocPictures::default());
        let ctx = egui::Context::default();
        egui_extras::install_image_loaders(&ctx);
        ctx.add_bytes_loader(loader.clone());
        let uri = address(&loader, &base, "img/icon.png");

        // Decoding may happen on another thread: ask until it is done.
        for _ in 0..500 {
            match ctx.try_load_image(&uri, SizeHint::default()) {
                Ok(ImagePoll::Ready { image }) => {
                    assert_eq!((image.width(), image.height()), (256, 256));
                    return;
                }
                Ok(ImagePoll::Pending { .. }) => {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                Err(e) => panic!("the picture failed to load: {e}"),
            }
        }
        panic!("the picture never finished loading");
    }

    #[test]
    fn a_refused_picture_reports_an_error_and_reads_nothing() {
        let (loader, base) = (DocPictures::default(), setting("refused"));
        let ctx = egui::Context::default();
        assert!(matches!(
            loader.load(&ctx, &address(&loader, &base, "/dev/zero")),
            Err(LoadError::Loading(_))
        ));
        assert_eq!(loader.byte_size(), 0);
    }

    #[test]
    fn other_kinds_of_address_are_not_answered() {
        let loader = DocPictures::default();
        let ctx = egui::Context::default();
        for uri in [
            "file:///etc/hosts",
            "https://example.org/a.png",
            "/etc/hosts",
            "",
        ] {
            assert_eq!(loader.read(uri), Err(Refused::NotOurs), "{uri}");
            assert!(matches!(
                loader.load(&ctx, uri),
                Err(LoadError::NotSupported)
            ));
        }
    }
}
