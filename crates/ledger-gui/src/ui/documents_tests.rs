//! Headless tests of the GPUI Documents and Document pages over
//! synthetic books in a temp folder: never the live books. Filters,
//! tiles, links, mouse Back, thumbnails, an integrity error and "Save a
//! copy" (into an isolated folder) are exercised as a person would.

use super::app::WbApp;
use super::receipts::Shown;
use crate::books::Books;
use crate::nav::Route;
use crate::test_support::{Build, d};
use gpui::{
    Entity, Modifiers, MouseButton, NavigationDirection, TestAppContext, VisualTestContext, px,
    size,
};
use ledger_store::Subject;
use std::sync::Arc;

fn sel(s: &str) -> &'static str {
    Box::leak(s.to_string().into_boxed_str())
}

fn drawn(cx: &mut VisualTestContext, s: &str) -> bool {
    cx.run_until_parked();
    cx.debug_bounds(sel(s)).is_some()
}

fn click(cx: &mut VisualTestContext, s: &str) {
    cx.run_until_parked();
    let b = cx
        .debug_bounds(sel(s))
        .unwrap_or_else(|| panic!("nothing drawn as `{s}`"));
    cx.simulate_click(b.center(), Modifiers::none());
    cx.run_until_parked();
}

fn route(view: &Entity<WbApp>, cx: &mut VisualTestContext) -> Route {
    view.read_with(cx, |v, _| v.route().cloned().expect("a tab"))
}

fn go(view: &Entity<WbApp>, cx: &mut VisualTestContext, r: Route) {
    view.update(cx, |v, cx| v.go(r, cx));
    cx.run_until_parked();
}

/// Pump until the tab's renders are done (they run on real threads).
fn settle(view: &Entity<WbApp>, cx: &mut VisualTestContext) {
    for _ in 0..600 {
        view.update(cx, |v, cx| v.pump(cx));
        cx.run_until_parked();
        if !view.read_with(cx, |v, _| v.tab().unwrap().pages.receipts.busy()) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    panic!("renders never finished");
}

fn png() -> Vec<u8> {
    let mut out = Vec::new();
    image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        40,
        30,
        image::Rgba([200, 30, 30, 255]),
    ))
    .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
    .unwrap();
    out
}

struct Fixture {
    _dir: crate::test_support::TempDir,
    books: Arc<Books>,
    picture: u64,
    notes: u64,
    broken: u64,
    entry: u64,
}

fn books() -> Fixture {
    let mut b = Build::new("gpui-documents");
    let (cash, capital) = (b.cash, b.capital);
    let entry = b.post(d(2026, 1, 2), cash, capital, 100_000);
    let (picture, _, _) =
        b.s.file_document("accounting", "ledger.png", "image/png", &png(), None)
            .unwrap();
    b.s.link_attachment(picture, Subject::Entry(entry)).unwrap();
    b.s.link_attachment(picture, Subject::Company).unwrap();
    let (notes, _, _) =
        b.s.file_document(
            "notices",
            "notes.md",
            "text/markdown",
            b"# Board notes\n\nThe **plan** is set.\n\n- first item\n",
            None,
        )
        .unwrap();
    let (broken, sha, _) =
        b.s.file_document(
            "notices",
            "broken.pdf",
            "application/pdf",
            b"%PDF tampered",
            None,
        )
        .unwrap();
    let (dir, books) = b.books();
    // Tamper with the stored bytes: the verifying store must refuse them.
    let blob = walk(&books.blob_root(), &sha).expect("the blob on disk");
    std::fs::write(&blob, b"not what was filed").unwrap();
    Fixture {
        _dir: dir,
        books: Arc::new(books),
        picture,
        notes,
        broken,
        entry,
    }
}

fn walk(root: &std::path::Path, sha: &str) -> Option<std::path::PathBuf> {
    for e in std::fs::read_dir(root).ok()?.flatten() {
        let p = e.path();
        if p.is_dir() {
            if let Some(f) = walk(&p, sha) {
                return Some(f);
            }
        } else if p
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with(sha))
        {
            return Some(p);
        }
    }
    None
}

fn open(
    cx: &mut TestAppContext,
    books: Arc<Books>,
    w: f32,
    h: f32,
) -> (Entity<WbApp>, &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(move |_, cx| WbApp::with_books(vec![books], cx));
    cx.simulate_resize(size(px(w), px(h)));
    cx.run_until_parked();
    (view, cx)
}

#[gpui::test]
fn the_list_filters_opens_and_goes_back(cx: &mut TestAppContext) {
    let f = books();
    let (view, cx) = open(cx, f.books.clone(), 1440.0, 920.0);
    go(&view, cx, Route::Documents);
    assert!(!drawn(cx, "unported"));
    settle(&view, cx);
    for id in [f.picture, f.notes, f.broken] {
        assert!(drawn(cx, &format!("doc-tile-{id}")), "tile {id}");
    }
    // The broken file's thumbnail is an error, never a picture.
    assert!(drawn(cx, &format!("doc-thumb-failed-{}", f.broken)));
    // A category narrows the list.
    click(cx, "documents-cat-notices");
    assert!(!drawn(cx, &format!("doc-tile-{}", f.picture)));
    assert!(drawn(cx, &format!("doc-tile-{}", f.notes)));
    click(cx, "documents-cat-all");
    // A subject narrows it to that subject's files.
    click(cx, "documents-subject");
    let subjects = crate::pages::documents::subjects(&f.books);
    let k = subjects
        .iter()
        .position(|s| *s == Subject::Entry(f.entry))
        .unwrap();
    click(cx, &format!("documents-subject-{k}"));
    assert!(drawn(cx, &format!("doc-tile-{}", f.picture)));
    assert!(!drawn(cx, &format!("doc-tile-{}", f.notes)));
    click(cx, "documents-subject");
    click(cx, "documents-subject-any");
    // Search by name.
    let field = view
        .read_with(cx, |v, _| v.tab().unwrap().pages.documents.search.clone())
        .expect("the search field");
    field.update(cx, |t, cx| t.set_text("notes", cx));
    cx.run_until_parked();
    assert!(drawn(cx, &format!("doc-tile-{}", f.notes)));
    assert!(!drawn(cx, &format!("doc-tile-{}", f.broken)));
    // A tile opens its document; mouse Back returns.
    click(cx, &format!("doc-tile-{}", f.notes));
    assert_eq!(route(&view, cx), Route::Document(f.notes));
    let at = cx.debug_bounds("crumb").expect("top bar").center();
    let b = MouseButton::Navigate(NavigationDirection::Back);
    cx.simulate_mouse_down(at, b, Modifiers::none());
    cx.simulate_mouse_up(at, b, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(route(&view, cx), Route::Documents);
}

#[gpui::test]
fn a_document_previews_links_and_saves(cx: &mut TestAppContext) {
    let f = books();
    let downloads = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, f.books.clone(), 1440.0, 920.0);
    view.update(cx, |v, _| {
        v.tab_mut().unwrap().pages.documents.downloads = Some(downloads.path().to_path_buf())
    });
    // A picture: its page drawn; its links open their subjects.
    go(&view, cx, Route::Document(f.picture));
    settle(&view, cx);
    assert!(drawn(cx, "document-pages"));
    assert!(drawn(cx, "document-link-0"));
    // Save a copy: the bytes land in the isolated folder, as filed.
    click(cx, "document-save");
    assert!(drawn(cx, "document-said"));
    let saved: Vec<_> = std::fs::read_dir(downloads.path())
        .unwrap()
        .flatten()
        .collect();
    assert_eq!(saved.len(), 1);
    assert_eq!(std::fs::read(saved[0].path()).unwrap(), png());
    // The link to the entry opens it.
    click(cx, "document-link-0");
    assert!(matches!(route(&view, cx), Route::Entry(_) | Route::Company));
    // Markdown is laid out as text.
    go(&view, cx, Route::Document(f.notes));
    settle(&view, cx);
    assert!(drawn(cx, "document-text"));
    let shown = view.read_with(cx, |v, _| {
        let t = v.tab().unwrap();
        let b = t.books.clone().unwrap();
        let a = b
            .attachments
            .iter()
            .find(|a| a.id == f.notes)
            .unwrap()
            .clone();
        t.pages
            .receipts
            .full(&a.blob_sha, &a.mime_type, b.blob_root())
    });
    assert!(matches!(shown, Shown::Text { markdown: true, .. }));
    // A tampered file says why and draws nothing; saving it fails.
    go(&view, cx, Route::Document(f.broken));
    settle(&view, cx);
    assert!(drawn(cx, "document-error"));
    assert!(!drawn(cx, "document-pages"));
    click(cx, "document-save");
    let said = view.read_with(cx, |v, _| v.tab().unwrap().pages.documents.said.clone());
    assert!(matches!(said, Some((_, Err(_)))), "{said:?}");
    // Back on the list.
    click(cx, "document-back");
    assert_eq!(route(&view, cx), Route::Documents);
}

#[gpui::test]
fn thumbnail_jobs_stop_when_the_tab_closes(cx: &mut TestAppContext) {
    let f = books();
    let (view, cx) = open(cx, f.books.clone(), 1440.0, 920.0);
    go(&view, cx, Route::Documents);
    let jobs = view.read_with(cx, |v, _| v.tab().unwrap().jobs().watch());
    assert!(
        jobs.running().iter().any(|n| n.starts_with("thumb-render")),
        "thumbnail workers run in the tab's registry"
    );
    view.update(cx, |v, cx| v.close(0, cx));
    cx.run_until_parked();
    assert!(
        jobs.wait_ended(std::time::Duration::from_secs(20)),
        "still running: {:?}",
        jobs.running()
    );
}

#[gpui::test]
fn documents_fit_phone_and_desktop(cx: &mut TestAppContext) {
    let f = books();
    let (view, cx) = open(cx, f.books.clone(), 360.0, 400.0);
    for (w, h) in [(360.0, 400.0), (1440.0, 920.0)] {
        cx.simulate_resize(size(px(w), px(h)));
        for (r, s) in [
            (Route::Documents, "documents"),
            (Route::Document(f.picture), "document"),
        ] {
            go(&view, cx, r);
            let page = cx
                .debug_bounds(sel(s))
                .unwrap_or_else(|| panic!("{s} at {w}"));
            assert!(
                page.origin.x + page.size.width <= px(w) + px(0.5),
                "{s} fits {w} px"
            );
        }
    }
    settle(&view, cx);
}

#[gpui::test]
fn reload_rechecks_the_file_even_with_a_cached_preview(cx: &mut TestAppContext) {
    let f = books();
    let cache = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, f.books.clone(), 1440., 920.);
    view.read_with(cx, |v, _| {
        let t = v.tab().unwrap();
        t.pages
            .receipts
            .attach(t.jobs().spawner(), None, Some(cache.path().into()));
    });
    let sha = &f
        .books
        .attachments
        .iter()
        .find(|a| a.id == f.picture)
        .unwrap()
        .blob_sha;
    go(&view, cx, Route::Documents);
    settle(&view, cx);
    assert!(cache.path().join(format!("{sha}.png")).exists());
    go(&view, cx, Route::Document(f.picture));
    settle(&view, cx);
    assert!(drawn(cx, "document-pages"));
    let blob = walk(&f.books.blob_root(), sha).unwrap();
    std::fs::write(blob, b"damaged after preview").unwrap();
    view.update(cx, |app, _| app.tab_mut().unwrap().reload(Arc::new(|| {})));
    for _ in 0..500 {
        view.update(cx, |v, cx| v.pump(cx));
        cx.run_until_parked();
        if view.read_with(cx, |v, _| v.tab().unwrap().updates > 0) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(view.read_with(cx, |v, _| {
        v.tab()
            .unwrap()
            .books
            .as_ref()
            .unwrap()
            .integrity
            .file_failures
            .iter()
            .any(|(id, _)| *id == f.picture)
    }));
    settle(&view, cx);
    assert!(!drawn(cx, "document-pages"));
    assert!(drawn(cx, "document-error"));
    go(&view, cx, Route::Documents);
    settle(&view, cx);
    assert!(drawn(cx, &format!("doc-thumb-failed-{}", f.picture)));
}

#[gpui::test]
fn verified_pdf_draws_its_page(cx: &mut TestAppContext) {
    let mut build = Build::new("gpui-pdf");
    let bytes = crate::demo::receipt_pdf("Test receipt", &["Amount paid".into()]);
    let (id, sha, _) = build
        .s
        .file_document("accounting", "receipt.pdf", "application/pdf", &bytes, None)
        .unwrap();
    let (_dir, books) = build.books();
    let root = books.blob_root();
    let (view, cx) = open(cx, Arc::new(books), 360., 400.);
    go(&view, cx, Route::Document(id));
    settle(&view, cx);
    assert!(drawn(cx, "document-pages"));
    let result = view.read_with(cx, |v, _| {
        v.tab()
            .unwrap()
            .pages
            .receipts
            .full(&sha, "application/pdf", root)
    });
    assert!(matches!(result, Shown::Pages(pages) if pages.len() == 1));
}

/// A render still under way when its file changes answers too late: its
/// picture is of bytes the books no longer hold.
#[gpui::test]
fn a_late_render_of_a_changed_file_is_dropped(_: &mut TestAppContext) {
    let f = books();
    let mut receipts = super::receipts::Receipts::default();
    let (done, answered) = std::sync::mpsc::channel();
    let jobs = crate::jobs::Jobs::new();
    let wake = Arc::new(move || {
        let _ = done.send(());
    });
    receipts.attach(jobs.spawner(), Some(wake), None);
    let a = f.books.attachments.iter().find(|a| a.id == f.picture);
    let a = a.expect("the picture");
    let ask =
        |r: &super::receipts::Receipts| r.full(&a.blob_sha, &a.mime_type, f.books.blob_root());
    assert!(matches!(ask(&receipts), Shown::Loading));
    answered
        .recv_timeout(std::time::Duration::from_secs(20))
        .expect("the render answers");
    let blob = walk(&f.books.blob_root(), &a.blob_sha).unwrap();
    // Large, so reading it again takes longer than the lines below.
    std::fs::write(blob, vec![0; 64 << 20]).unwrap();
    receipts.refresh();
    // Asked again with the old answer still waiting to be taken.
    assert!(matches!(ask(&receipts), Shown::Loading));
    receipts.pump();
    assert!(
        matches!(ask(&receipts), Shown::Loading),
        "the old picture came back"
    );
    answered
        .recv_timeout(std::time::Duration::from_secs(20))
        .expect("the file is read again");
    receipts.pump();
    assert!(matches!(ask(&receipts), Shown::Failed(_)));
}
