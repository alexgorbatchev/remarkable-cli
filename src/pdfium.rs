//! The PDFium library embedded in this executable.
use crate::error::{Result, ResultExt, message};
use std::path::Path;

/// Makes the embedded library available before the first PDF operation, so no
/// PDF command needs the network. An existing `PDFIUM_LIB_PATH` is used instead.
pub fn prepare() -> Result<()> {
    if std::env::var_os("PDFIUM_LIB_PATH").is_some_and(|path| Path::new(&path).exists()) {
        return Ok(());
    }
    let directory = pdfium_bundled::pdfium_cache_dir();
    std::fs::create_dir_all(&directory).context("creating PDFium directory")?;
    // Extraction rewrites the library in place, so concurrent first uses take turns.
    let lock = std::fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(directory.join(".lock"))
        .context("opening PDFium lock")?;
    lock.lock().context("locking PDFium directory")?;
    pdfium_bundled::ensure_pdfium_bundled()
        .map(drop)
        .map_err(|error| message(format!("PDFium initialization failed: {error}")))
}
