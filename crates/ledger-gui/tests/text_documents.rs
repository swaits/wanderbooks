//! Text documents in the viewer: a Markdown file is drawn as formatted
//! text, a plain-text file as its text, both on the document's page and
//! on its tile; a text file that isn't UTF-8 says so rather than show
//! half of it.

#![cfg(feature = "gpui-tests")]

use gpui::{Entity, TestAppContext, VisualTestContext};
use ledger_core::Currency;
use ledger_gui::nav::Route;
use ledger_gui::ui::WbApp;
use ledger_gui::ui::receipts::Shown;
use ledger_gui::{Source, data};
use ledger_store::Store;
use std::path::PathBuf;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let d = std::env::temp_dir().join(format!("ledger-gui-text-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        TempDir(d)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const PLAN: &str = "\u{feff}# Studio plan\n\nThe studio's goal is **ten apps** that earn.\n\n\
- Chess openings\n- Route planner\n";

#[path = "support/gpui.rs"]
mod gpui_support;

#[path = "support/gpui_pages.rs"]
mod gpui_pages;

/// The window on `route`, its thumbnails kept in the test's own folder
/// (never the user's cache), everything asked for rendered.
fn open<'a>(
    cx: &'a mut TestAppContext,
    dir: &TempDir,
    route: Route,
) -> (Entity<WbApp>, &'a mut VisualTestContext) {
    let books = data::load_once(&Source {
        data_dir: dir.0.join("books-data"),
        today: Some(chrono::NaiveDate::from_ymd_opt(2026, 10, 23).unwrap()),
    })
    .unwrap();
    let (view, cx) = gpui_pages::open(cx, books, Route::Overview, 1100.0, 900.0);
    let thumbs = dir.0.join("thumbs");
    view.read_with(cx, |app, _| {
        let tab = app.tab().unwrap();
        tab.pages
            .receipts
            .attach(tab.jobs().spawner(), None, Some(thumbs));
    });
    gpui_pages::go(&view, cx, route);
    gpui_pages::settle(&view, cx);
    (view, cx)
}

/// What document `id`'s page draws: (text, as Markdown).
fn drawn_text(view: &Entity<WbApp>, cx: &mut VisualTestContext, id: u64) -> (String, bool) {
    view.read_with(cx, |app, _| {
        let tab = app.tab().unwrap();
        let books = tab.books.as_ref().unwrap();
        let a = books.attachments.iter().find(|a| a.id == id).unwrap();
        match tab
            .pages
            .receipts
            .full(&a.blob_sha, &a.mime_type, books.blob_root())
        {
            Shown::Text { text, markdown } => (text, markdown),
            _ => panic!("document {id} is not drawn as text"),
        }
    })
}

/// The size of the thumbnail the Documents page asked for.
fn thumb_size(view: &Entity<WbApp>, cx: &mut VisualTestContext, sha: &str) -> Option<[i32; 2]> {
    view.read_with(cx, |app, _| {
        let tab = app.tab().unwrap();
        let books = tab.books.as_ref().unwrap();
        let a = books.attachments.iter().find(|a| a.blob_sha == sha)?;
        match tab
            .pages
            .receipts
            .thumb(sha, &a.mime_type, books.blob_root())
        {
            Shown::Pages(pages) => {
                let s = pages.first()?.size(0);
                Some([s.width.0, s.height.0])
            }
            _ => None,
        }
    })
}

#[gpui::test]
fn a_markdown_document_is_drawn_as_formatted_text(cx: &mut TestAppContext) {
    let dir = TempDir::new("md");
    let mut s = Store::create(&dir.0.join("books-data"), Currency::USD).unwrap();
    let (md, _, _) = s
        .file_document(
            "other",
            "plan.md",
            "text/markdown",
            PLAN.as_bytes(),
            Some("Plan for the studio"),
        )
        .unwrap();
    drop(s);
    let (view, cx) = open(cx, &dir, Route::Document(md));
    gpui_support::require_bounds(cx, "document-text");
    gpui_support::require_bounds(cx, "document-description");
    let tree = gpui_support::a11y_tree(cx);
    // The heading is its own text as a Heading, without the "#" or the
    // byte-order mark; the list items are ListItems; the description
    // shows; nothing says it can't be shown.
    assert!(tree.has_label("Studio plan"), "{:?}", tree.all_labels());
    assert!(
        tree.nodes_with_role("Heading")
            .iter()
            .any(|n| n.label.as_deref() == Some("Studio plan") && n.level == Some(1)),
        "{:?}",
        tree.nodes_with_role("Heading")
    );
    assert!(!tree.has_label_containing("# Studio"));
    assert!(!gpui_pages::shows(cx, "# Studio"));
    assert!(!gpui_pages::shows(cx, "\u{feff}"));
    let all_items = tree.nodes_with_role("ListItem");
    let items: Vec<_> = all_items
        .into_iter()
        .filter(|n| {
            n.element_id
                .as_deref()
                .is_some_and(|id| id.starts_with("document-md-"))
        })
        .collect();
    assert_eq!(items.len(), 2, "{items:?}");
    assert!(tree.has_label("Chess openings"), "{:?}", tree.all_labels());
    assert!(tree.has_label("Route planner"), "{:?}", tree.all_labels());
    gpui_pages::assert_shows(cx, "Plan for the studio");
    gpui_pages::assert_hides(cx, "can't be previewed");
    gpui_pages::assert_hides(cx, "Can't show");
    let (text, markdown) = drawn_text(&view, cx, md);
    assert!(markdown);
    assert!(text.starts_with("# Studio plan"), "{text:?}");
    assert!(gpui_support::bounds(cx, "document-error").is_none());
}

#[gpui::test]
fn a_plain_text_document_is_its_text_and_bad_text_says_so(cx: &mut TestAppContext) {
    let dir = TempDir::new("txt");
    let mut s = Store::create(&dir.0.join("books-data"), Currency::USD).unwrap();
    let (txt, _, _) = s
        .file_document(
            "other",
            "notes.txt",
            "text/plain; charset=utf-8",
            b"Meeting notes\nall agreed",
            None,
        )
        .unwrap();
    let (bad, _, _) = s
        .file_document("other", "bad.md", "text/markdown", b"caf\xe9", None)
        .unwrap();
    drop(s);
    let (view, cx) = open(cx, &dir, Route::Document(txt));
    gpui_support::require_bounds(cx, "document-text");
    gpui_pages::assert_shows(cx, "Meeting notes");
    gpui_pages::assert_shows(cx, "all agreed");
    gpui_pages::assert_hides(cx, "Can't show");
    let (text, markdown) = drawn_text(&view, cx, txt);
    assert_eq!(
        (text.as_str(), markdown),
        ("Meeting notes\nall agreed", false)
    );
    assert!(gpui_support::bounds(cx, "document-error").is_none());
    gpui_pages::go(&view, cx, Route::Document(bad));
    gpui_pages::settle(&view, cx);
    gpui_support::require_bounds(cx, "document-error");
    gpui_pages::assert_shows(cx, "the text isn't UTF-8");
}

#[gpui::test]
fn the_documents_page_draws_text_tiles(cx: &mut TestAppContext) {
    let dir = TempDir::new("tiles");
    let mut s = Store::create(&dir.0.join("books-data"), Currency::USD).unwrap();
    let (md, _, _) = s
        .file_document("other", "plan.md", "text/markdown", PLAN.as_bytes(), None)
        .unwrap();
    drop(s);
    let (view, cx) = open(cx, &dir, Route::Documents);
    gpui_support::require_bounds(cx, &format!("doc-tile-{md}"));
    gpui_support::require_bounds(cx, &format!("doc-thumb-text-{md}"));
    assert!(gpui_support::bounds(cx, &format!("doc-thumb-failed-{md}")).is_none());
    assert_eq!(gpui_support::route(&view, cx), Route::Documents);
}

/// A PNG `w` by `h` pixels.
fn png(w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(w, h, image::Rgba([40, 90, 160, 255]));
    let mut out = Vec::new();
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

/// receipts.rs: a thumbnail is kept on disk as `<sha>.png`, at most
/// 560 pixels wide (a smaller picture is never scaled up), and the next
/// launch draws what was kept instead of the file.
#[gpui::test]
fn thumbnails_are_drawn_and_kept_by_hash(cx: &mut TestAppContext) {
    let dir = TempDir::new("thumbs");
    let mut s = Store::create(&dir.0.join("books-data"), Currency::USD).unwrap();
    // The second of what filing gives is the file's SHA-256.
    let (_, big_sha, _) = s
        .file_document("photo", "wide.png", "image/png", &png(1200, 600), None)
        .unwrap();
    let (_, small_sha, _) = s
        .file_document("photo", "small.png", "image/png", &png(300, 200), None)
        .unwrap();
    drop(s);
    let thumbs = dir.0.join("thumbs");
    let mut next = cx.clone();
    let (view, cx) = open(cx, &dir, Route::Documents);
    assert_eq!(thumb_size(&view, cx, &big_sha), Some([560, 280]));
    assert_eq!(thumb_size(&view, cx, &small_sha), Some([300, 200]));
    let kept = thumbs.join(format!("{big_sha}.png"));
    let img = image::open(&kept).unwrap();
    assert_eq!((img.width(), img.height()), (560, 280));
    assert!(thumbs.join(format!("{small_sha}.png")).exists());
    // What was kept is what the next launch draws.
    std::fs::write(&kept, png(7, 5)).unwrap();
    let (view, cx) = open(&mut next, &dir, Route::Documents);
    assert_eq!(thumb_size(&view, cx, &big_sha), Some([7, 5]));
}

/// receipts.rs: a long picture's thumbnail is its top, at most 420
/// pixels tall; a picture past a texture's side opens scaled to fit
/// rather than crash the viewer; a file whose blob is gone shows as an
/// error even with its thumbnail kept.
#[gpui::test]
fn long_and_huge_pictures_are_cut_or_scaled_and_a_lost_file_is_an_error(cx: &mut TestAppContext) {
    let dir = TempDir::new("long");
    let mut s = Store::create(&dir.0.join("books-data"), Currency::USD).unwrap();
    let (_, long_sha, _) = s
        .file_document("photo", "long.png", "image/png", &png(400, 9000), None)
        .unwrap();
    let (huge, huge_sha, _) = s
        .file_document("photo", "huge.png", "image/png", &png(9000, 300), None)
        .unwrap();
    drop(s);
    let mut next = cx.clone();
    let (view, cx) = open(cx, &dir, Route::Documents);
    assert_eq!(thumb_size(&view, cx, &long_sha), Some([400, 420]));
    assert_eq!(thumb_size(&view, cx, &huge_sha), Some([560, 18]));
    gpui_pages::go(&view, cx, Route::Document(huge));
    gpui_pages::settle(&view, cx);
    gpui_support::require_bounds(cx, "document-pages");
    assert!(gpui_support::bounds(cx, "document-error").is_none());
    // The blob gone: the kept thumbnail is not shown in its place.
    let blob = walk(&dir.0.join("books-data"), &long_sha).expect("the blob's file");
    std::fs::remove_file(blob).unwrap();
    let (view, cx) = open(&mut next, &dir, Route::Documents);
    assert_eq!(thumb_size(&view, cx, &long_sha), None);
}

/// The file under `dir` named `name`.
fn walk(dir: &std::path::Path, name: &str) -> Option<PathBuf> {
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let p = e.path();
        if p.is_dir() {
            if let Some(f) = walk(&p, name) {
                return Some(f);
            }
        } else if p.file_name().and_then(|n| n.to_str()) == Some(name) {
            return Some(p);
        }
    }
    None
}
