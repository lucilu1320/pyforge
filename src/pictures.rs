//! Loads the pictures a document shows, and nothing else.
//!
//! A Markdown file can name any path as a picture. Left to the toolkit's own
//! file loader, opening a downloaded README could make PyForge read a device
//! such as `/dev/zero` without end, or pull in a file of any size from
//! anywhere on disk. So that loader is not installed. This one only reads an
//! ordinary file of bounded size that lies inside the document's own folder.

use std::collections::HashMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use egui::load::{Bytes, BytesLoadResult, BytesLoader, BytesPoll, LoadError};

use crate::reader::percent_decoded;

/// Addresses this loader answers to. Nothing else in the app produces them.
const SCHEME: &str = "pyforge-doc://";
/// Stands between the document's folder and the path the document wrote.
/// A real folder path never contains it, so the first one is always ours.
const MARK: &str = "/./";
/// The largest picture that will be read.
pub const MAX_BYTES: u64 = 16 * 1024 * 1024;

/// Why a picture was not loaded.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refused {
    /// Not one of this loader's addresses.
    NotOurs,
    /// No such file.
    Missing,
    /// The path leads out of the document's folder.
    Outside,
    /// A folder, a device, or anything else that is not an ordinary file.
    NotAFile,
    /// Larger than [`MAX_BYTES`].
    TooLarge,
}

/// The prefix that turns a path written in a document in `folder` into an
/// address for this loader. None if the folder cannot be found.
pub fn scheme_for(folder: &Path) -> Option<String> {
    let folder = std::fs::canonicalize(folder).ok()?;
    Some(format!("{SCHEME}{}{MARK}", folder.display()))
}

/// The file an address stands for, if the document is allowed to show it.
pub fn resolve(uri: &str) -> Result<PathBuf, Refused> {
    let (folder, written) = uri
        .strip_prefix(SCHEME)
        .and_then(|rest| rest.split_once(MARK))
        .ok_or(Refused::NotOurs)?;
    let folder = Path::new(folder);
    // Resolving the path follows every `..` and symbolic link, so what is
    // checked below is where the file really is, not how it was written.
    let path = std::fs::canonicalize(folder.join(percent_decoded(written)))
        .map_err(|_| Refused::Missing)?;
    if !path.starts_with(folder) {
        return Err(Refused::Outside);
    }
    let meta = std::fs::metadata(&path).map_err(|_| Refused::Missing)?;
    if !meta.is_file() {
        return Err(Refused::NotAFile);
    }
    if meta.len() > MAX_BYTES {
        return Err(Refused::TooLarge);
    }
    Ok(path)
}

/// Reads a picture, never taking in more than [`MAX_BYTES`] even if the file
/// grows between being checked and being read.
fn read(uri: &str) -> Result<Arc<[u8]>, String> {
    let path = resolve(uri).map_err(|why| format!("{why:?}"))?;
    let file = std::fs::File::open(&path).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(format!("{:?}", Refused::TooLarge));
    }
    Ok(bytes.into())
}

/// Each address asked for, with the picture's bytes or why it was refused.
type Seen = HashMap<String, Result<Arc<[u8]>, String>>;

/// The loader egui asks for the bytes of a document's pictures.
#[derive(Default)]
pub struct DocPictures {
    /// What each address gave last time, so a picture is read once.
    seen: Mutex<Seen>,
}

impl DocPictures {
    fn seen(&self) -> std::sync::MutexGuard<'_, Seen> {
        self.seen.lock().unwrap_or_else(|e| e.into_inner())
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
        let mut seen = self.seen();
        match seen.entry(uri.to_string()).or_insert_with(|| read(uri)) {
            Ok(bytes) => Ok(BytesPoll::Ready {
                size: None,
                bytes: Bytes::Shared(bytes.clone()),
                mime: None,
            }),
            Err(why) => Err(LoadError::Loading(why.clone())),
        }
    }

    fn forget(&self, uri: &str) {
        self.seen().remove(uri);
    }

    fn forget_all(&self) {
        self.seen().clear();
    }

    fn byte_size(&self) -> usize {
        self.seen()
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

    fn address(base: &Path, written: &str) -> String {
        format!("{}{written}", scheme_for(&base.join("doc")).unwrap())
    }

    #[test]
    fn a_picture_inside_the_documents_folder_is_found() {
        let base = setting("inside");
        let want = base.join("doc").join("img").join("a b.png");
        assert_eq!(resolve(&address(&base, "img/a b.png")), Ok(want.clone()));
        assert_eq!(resolve(&address(&base, "img/a%20b.png")), Ok(want.clone()));
        assert_eq!(resolve(&address(&base, "./img/../img/a b.png")), Ok(want));
    }

    #[test]
    fn a_document_cannot_reach_outside_its_folder() {
        let base = setting("outside");
        for written in [
            "../secret.png",
            "img/../../secret.png",
            "/etc/hosts",
            "/dev/zero",
        ] {
            assert_eq!(
                resolve(&address(&base, written)),
                Err(Refused::Outside),
                "{written}"
            );
        }
        let abs = base.join("secret.png");
        assert_eq!(
            resolve(&address(&base, &abs.display().to_string())),
            Err(Refused::Outside)
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_link_inside_the_folder_that_points_out_of_it_is_refused() {
        let base = setting("symlink");
        std::os::unix::fs::symlink("/dev/zero", base.join("doc").join("zero.png")).unwrap();
        std::os::unix::fs::symlink(base.join("secret.png"), base.join("doc").join("s.png"))
            .unwrap();
        assert_eq!(resolve(&address(&base, "zero.png")), Err(Refused::Outside));
        assert_eq!(resolve(&address(&base, "s.png")), Err(Refused::Outside));
    }

    #[test]
    fn only_ordinary_files_of_bounded_size_are_read() {
        let base = setting("kinds");
        assert_eq!(resolve(&address(&base, "img")), Err(Refused::NotAFile));
        assert_eq!(
            resolve(&address(&base, "img/none.png")),
            Err(Refused::Missing)
        );

        let big = base.join("doc").join("big.png");
        fs::File::create(&big)
            .unwrap()
            .set_len(MAX_BYTES + 1)
            .unwrap();
        assert_eq!(resolve(&address(&base, "big.png")), Err(Refused::TooLarge));
        let fits = base.join("doc").join("fits.png");
        fs::File::create(&fits).unwrap().set_len(MAX_BYTES).unwrap();
        assert_eq!(resolve(&address(&base, "fits.png")), Ok(fits));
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
        let ctx = egui::Context::default();
        egui_extras::install_image_loaders(&ctx);
        ctx.add_bytes_loader(Arc::new(DocPictures::default()));
        let uri = address(&base, "img/icon.png");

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
        let base = setting("refused");
        let loader = DocPictures::default();
        let ctx = egui::Context::default();
        assert!(matches!(
            loader.load(&ctx, &address(&base, "/dev/zero")),
            Err(LoadError::Loading(_))
        ));
        assert_eq!(loader.byte_size(), 0);
    }

    #[test]
    fn other_kinds_of_address_are_not_answered() {
        for uri in [
            "file:///etc/hosts",
            "https://example.org/a.png",
            "/etc/hosts",
            "",
        ] {
            assert_eq!(resolve(uri), Err(Refused::NotOurs), "{uri}");
        }
    }
}
