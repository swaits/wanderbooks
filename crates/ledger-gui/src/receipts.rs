//! Pure receipt and document rendering (toolkit-free).
//!
//! PDFs are rasterized by the one extractor in `ledger-import` (pure Rust,
//! plan P6), images decoded with `image`; Markdown and plain text are read
//! as UTF-8 and drawn as text, so they follow the theme and select like any
//! text. Bytes are read through the verifying blob store: a corrupt blob
//! shows as an error, never as a picture.
//!
//! Tiles draw a thumbnail, not the file: its first page, [`THUMB_PX`] wide.
//! The live viewer keeps each thumbnail on disk as `<sha>.png` ([`thumb_dir`]).
//! A file's name is its content's hash, so a thumbnail always matches the
//! file the books hold: a changed file is another hash.

use ledger_store::BlobStore;
use std::path::PathBuf;

/// What a render made: pages as pictures, or a text file's text. Pure
/// (no toolkit): `ui/receipts.rs` turns pages into images.
pub enum Rendered {
    Pages(Vec<image::RgbaImage>),
    Text { text: String, markdown: bool },
}

/// The largest text file shown as text: past it the viewer says so
/// rather than lay out megabytes of text every frame.
pub const MAX_TEXT_BYTES: usize = 2 * 1024 * 1024;

/// A thumbnail's width in pixels: a tile's picture is 260 points wide at
/// most, twice that on a high-density screen.
pub const THUMB_PX: f32 = 560.0;

/// A thumbnail's greatest height in pixels: a tile shows only the top of
/// the first page (170 points of a 180 to 260 point width), so the rest
/// is cut, and a long receipt costs no more than a short one.
pub const THUMB_MAX_H: u32 = 420;

/// The longest side of any texture drawn: GPUs refuse larger (8192 is
/// the least a GPU device must take), and a refused texture panics.
pub const MAX_SIDE: f32 = 8192.0;

/// A text thumbnail keeps only this much of its text: a tile shows a few
/// lines.
const THUMB_TEXT_BYTES: usize = 2048;

/// A page shown in full is rendered at most this many pixels on its
/// longest side: a letter page at twice its points (612 x 792).
const PAGE_PX: u32 = 1584;

/// Where the live viewer keeps thumbnails: the user's cache directory
/// (`$XDG_CACHE_HOME`, else `~/.cache`), `wanderbooks/thumbs/v1-560`;
/// the version and width name how they were drawn, so a change in either
/// is a new directory, never an old picture. None without a home.
pub fn thumb_dir() -> Option<PathBuf> {
    // A relative XDG_CACHE_HOME is ignored, as the XDG spec says.
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))?;
    Some(base.join("wanderbooks").join("thumbs").join("v1-560"))
}

/// A thumbnail: the top of the first page, [`THUMB_PX`] wide (never
/// scaled up) and at most [`THUMB_MAX_H`] tall. The blob is read through
/// the verifying store every time, so a corrupt or missing file is an
/// error, never a picture; its thumbnail is then read from `dir` when it
/// is there, else drawn (a PDF's first page, an image) and kept in `dir`.
/// A text file's thumbnail is the start of its text, kept nowhere: it is
/// cheaper to read than a picture. A thumbnail that can't be kept is
/// still shown.
pub fn render_thumb(
    root: &std::path::Path,
    sha: &str,
    mime: &str,
    dir: Option<&std::path::Path>,
    stop: &crate::jobs::Stop,
) -> Result<Rendered, String> {
    let bytes = BlobStore::open_read_only(root)
        .get(sha)
        .map_err(|e| e.to_string())?;
    if let Some(markdown) = text_kind(mime)
        && !bytes.starts_with(b"%PDF")
    {
        let mut text = text_of(bytes)?;
        if text.len() > THUMB_TEXT_BYTES {
            let mut cut = THUMB_TEXT_BYTES;
            while !text.is_char_boundary(cut) {
                cut -= 1;
            }
            text.truncate(cut);
        }
        return Ok(Rendered::Text { text, markdown });
    }
    // A blob's hash names the file; anything else never names a path.
    let named = sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit());
    let kept = dir
        .filter(|_| named)
        .map(|d| d.join(format!("{}.png", sha)));
    if let Some(path) = &kept
        && let Ok(png) = std::fs::read(path)
        && let Ok(img) = image::load_from_memory(&png)
    {
        return Ok(Rendered::Pages(vec![img.to_rgba8()]));
    }
    let img = if mime == "application/pdf" || bytes.starts_with(b"%PDF") {
        // A page rendered twice the tile's width, then cut down here: the
        // same pixels a picture is, and one extractor for every reader
        // (plan P6).
        let png = ledger_import::extract::page_png(&bytes, 0, (THUMB_PX * 2.0) as u32)
            .map_err(|e| e.to_string())?;
        image::load_from_memory(&png).map_err(|e| e.to_string())?
    } else if mime.starts_with("image/") {
        image::load_from_memory(&bytes).map_err(|e| e.to_string())?
    } else {
        return Err(format!("{} can't be previewed", mime));
    };
    let img = if img.width() as f32 > THUMB_PX {
        let h = (img.height() as f32 * THUMB_PX / img.width() as f32).max(1.0);
        img.resize_exact(
            THUMB_PX as u32,
            h as u32,
            image::imageops::FilterType::Triangle,
        )
    } else {
        img
    };
    let img = img.crop_imm(0, 0, img.width(), img.height().min(THUMB_MAX_H));
    // A thumbnail for a tab that has closed is not written: the cache is
    // shared by every tab and every viewer, and nobody asked for this one.
    if let Some(path) = kept.as_ref().filter(|_| !stop.requested()) {
        let mut png = Vec::new();
        if img
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .is_ok()
        {
            keep(path, &png);
        }
    }
    Ok(Rendered::Pages(vec![img.to_rgba8()]))
}

/// Write a thumbnail into the cache: its directory made private to the
/// user (it pictures receipts), the bytes written to a temporary name
/// and renamed into place. A failure only means it is drawn again.
fn keep(path: &std::path::Path, png: &[u8]) {
    let Some(dir) = path.parent() else {
        return;
    };
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    if builder.create(dir).is_err() {
        return;
    }
    // Made before, it may be looser: the thumbnails are private all the same.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    }
    // Windows: this account's alone (an owner-only DACL, inherited by the
    // thumbnails written inside).
    #[cfg(windows)]
    let _ = ledger_store::winsec::set_owner_only(dir);
    // One name per write, across viewers (the pid) and this one's workers.
    static WRITES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let tmp = dir.join(format!(
        ".{}.{}.{}.tmp",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("thumb"),
        std::process::id(),
        WRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    if std::fs::write(&tmp, png).is_ok() && std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

/// A blob rendered in full, read through the verifying store (a
/// corrupt or missing file is an error, never a picture).
pub fn render(root: &std::path::Path, sha: &str, mime: &str) -> Result<Rendered, String> {
    let bytes = BlobStore::open_read_only(root)
        .get(sha)
        .map_err(|e| e.to_string())?;
    let is_pdf = mime == "application/pdf" || bytes.starts_with(b"%PDF");
    if is_pdf {
        render_pdf(&bytes).map(Rendered::Pages)
    } else if mime.starts_with("image/") {
        let img = image::load_from_memory(&bytes).map_err(|e| e.to_string())?;
        // Past a texture's side, scaled down to fit (aspect kept).
        let img = if img.width().max(img.height()) as f32 > MAX_SIDE {
            img.resize(
                MAX_SIDE as u32,
                MAX_SIDE as u32,
                image::imageops::FilterType::Triangle,
            )
        } else {
            img
        };
        Ok(Rendered::Pages(vec![img.to_rgba8()]))
    } else if let Some(markdown) = text_kind(mime) {
        let text = text_of(bytes)?;
        Ok(Rendered::Text { text, markdown })
    } else {
        Err(format!("{} can't be previewed", mime))
    }
}

/// Whether a media type is text the viewer shows as text: `Some(true)`
/// for Markdown (`text/markdown`, RFC 7763, and the older
/// `text/x-markdown`), `Some(false)` for other `text/*` types, `None`
/// otherwise. Parameters (`; charset=utf-8`) and case are ignored.
pub fn text_kind(mime: &str) -> Option<bool> {
    let essence = mime
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    match essence.as_str() {
        "text/markdown" | "text/x-markdown" => Some(true),
        t if t.starts_with("text/") => Some(false),
        _ => None,
    }
}

/// A text file's text: UTF-8 (a leading byte-order mark dropped), at most
/// [`MAX_TEXT_BYTES`]; anything else is refused with why, never shown
/// half-decoded.
pub fn text_of(bytes: Vec<u8>) -> Result<String, String> {
    if bytes.len() > MAX_TEXT_BYTES {
        return Err(format!(
            "the text is {} bytes, more than the {MAX_TEXT_BYTES} shown",
            bytes.len()
        ));
    }
    let mut text = String::from_utf8(bytes).map_err(|_| "the text isn't UTF-8".to_string())?;
    if text.starts_with('\u{feff}') {
        text.drain(..'\u{feff}'.len_utf8());
    }
    Ok(text)
}

/// A PDF's pages, in order, through the one extractor (`ledger-import`,
/// plan P6): each at most [`PAGE_PX`] pixels on its longest side, at most
/// [`ledger_import::extract::MAX_PAGES`] pages.
fn render_pdf(bytes: &[u8]) -> Result<Vec<image::RgbaImage>, String> {
    let pages = ledger_import::extract::page_count(bytes).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for page in 0..pages.min(ledger_import::extract::MAX_PAGES) {
        let png =
            ledger_import::extract::page_png(bytes, page, PAGE_PX).map_err(|e| e.to_string())?;
        let img = image::load_from_memory(&png).map_err(|e| e.to_string())?;
        out.push(img.to_rgba8());
    }
    if out.is_empty() {
        return Err("the PDF has no pages".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::Stop;

    /// A picture in a blob store, returning its hash.
    fn put_picture(blobs: &std::path::Path) -> String {
        let mut png = Vec::new();
        image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            40,
            30,
            image::Rgba([200, 30, 30, 255]),
        ))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
        let (sha, _) = BlobStore::open(blobs).unwrap().put(&png).unwrap();
        sha
    }

    /// A thumbnail is kept in the cache for a tab that is open, and not
    /// written for one that has closed (the cache is shared by every tab
    /// and every viewer).
    #[test]
    fn a_thumbnail_is_not_written_for_a_tab_that_has_closed() {
        let dir = tempfile::tempdir().unwrap();
        let blobs = dir.path().join("blobs");
        let cache = dir.path().join("cache");
        let sha = put_picture(&blobs);
        let named = cache.join(format!("{sha}.png"));

        // Closed: it is still drawn (the render is whole) but never kept.
        let gone = render_thumb(&blobs, &sha, "image/png", Some(&cache), &Stop::given());
        assert!(matches!(gone, Ok(Rendered::Pages(_))));
        assert!(!named.exists(), "a closed tab wrote into the shared cache");
        assert!(!cache.exists(), "a closed tab made the shared cache folder");

        // Open: kept, as before.
        let open = render_thumb(&blobs, &sha, "image/png", Some(&cache), &Stop::never());
        assert!(matches!(open, Ok(Rendered::Pages(_))));
        assert!(named.is_file(), "an open tab's thumbnail is kept");
    }
}
