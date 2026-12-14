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

#[gpui::test]
fn wide_shows_list_and_document_side_by_side_and_narrow_shows_detail(cx: &mut TestAppContext) {
    let f = books();
    let (view, cx) = open(cx, f.books.clone(), 1440.0, 920.0);
    go(&view, cx, Route::Documents);
    go(&view, cx, Route::Document(f.picture));
    settle(&view, cx);
    // Wide: list and document detail sit side by side.
    assert!(drawn(cx, "documents-split"));
    let list = cx.debug_bounds("documents").expect("list beside detail");
    let detail = cx.debug_bounds("document").expect("detail beside list");
    assert!(
        list.origin.x + list.size.width <= detail.origin.x + px(0.5),
        "list {list:?} should sit to the left of detail {detail:?}"
    );
    assert!(drawn(cx, &format!("doc-tile-{}", f.notes)));
    assert!(drawn(cx, "document-pages"));

    // Clicking another tile in the split list updates the detail pane.
    click(cx, &format!("doc-tile-{}", f.notes));
    settle(&view, cx);
    assert_eq!(route(&view, cx), Route::Document(f.notes));
    assert!(drawn(cx, "documents-split"));
    assert!(drawn(cx, "document-text"));

    // Mouse Back returns to the previous document, then to the list.
    let at = cx.debug_bounds("crumb").expect("top bar").center();
    let back_btn = MouseButton::Navigate(NavigationDirection::Back);
    cx.simulate_mouse_down(at, back_btn, Modifiers::none());
    cx.simulate_mouse_up(at, back_btn, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(route(&view, cx), Route::Document(f.picture));

    cx.simulate_mouse_down(at, back_btn, Modifiers::none());
    cx.simulate_mouse_up(at, back_btn, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(route(&view, cx), Route::Documents);
    assert!(!drawn(cx, "documents-split"));

    // Narrow: detail only (no list beside it), fits 360x400, back returns.
    cx.simulate_resize(size(px(360.0), px(400.0)));
    go(&view, cx, Route::Document(f.picture));
    settle(&view, cx);
    assert!(!drawn(cx, "documents-split"));
    assert!(!drawn(cx, "documents"));
    let page = cx.debug_bounds("document").expect("narrow document");
    assert!(page.origin.x + page.size.width <= px(360.5));
    click(cx, "document-back");
    assert_eq!(route(&view, cx), Route::Documents);
}

#[gpui::test]
fn filename_and_sha_copy_to_clipboard_and_fit_narrow(cx: &mut TestAppContext) {
    let mut b = Build::new("gpui-doc-copy");
    let long_name = "very-long-operating-agreement-and-amendments-2026-final-signed.pdf";
    let (id, sha, _) =
        b.s.file_document(
            "legal",
            long_name,
            "application/pdf",
            &crate::demo::receipt_pdf("Agreement", &["Signed".into()]),
            None,
        )
        .unwrap();
    let (_dir, books) = b.books();
    let books = Arc::new(books);
    for (w, h) in [(360.0, 400.0), (1440.0, 920.0)] {
        let (view, cx) = open(cx, books.clone(), w, h);
        go(&view, cx, Route::Document(id));
        settle(&view, cx);

        cx.write_to_clipboard(gpui::ClipboardItem::new_string(String::new()));
        let name_bounds = cx.debug_bounds("document-name").expect("document-name");
        assert!(
            name_bounds.origin.x + name_bounds.size.width <= px(w) + px(0.5),
            "name fits {w} px: {name_bounds:?}"
        );
        click(cx, "document-name");
        assert_eq!(
            cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
            Some(long_name)
        );

        let sha_bounds = cx.debug_bounds("document-sha").expect("document-sha");
        assert!(
            sha_bounds.origin.x + sha_bounds.size.width <= px(w) + px(0.5),
            "sha fits {w} px: {sha_bounds:?}"
        );
        if sha_bounds.origin.y + sha_bounds.size.height > px(h) {
            let delta = sha_bounds.origin.y + sha_bounds.size.height - px(h) + px(24.0);
            let page = cx.debug_bounds("page-scroll").expect("page-scroll");
            cx.simulate_event(gpui::ScrollEvent {
                position: page.center(),
                delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.0), -delta)),
                modifiers: Modifiers::none(),
                touch_phase: gpui::TouchPhase::Moved,
                source: gpui::ScrollSource::Pointer,
            });
            cx.run_until_parked();
        }
        click(cx, "document-sha");
        assert_eq!(
            cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
            Some(sha.as_str())
        );
    }
}

#[gpui::test]
fn markdown_renders_inline_styles_tables_and_safe_links(cx: &mut TestAppContext) {
    let src = "\u{feff}# Studio plan\n\n\
        The **goal** is *ten* ~~zero~~ `apps` and [a link](https://example.com/nope).\n\n\
        ![Remote pic](https://example.com/pixel.png)\n\n\
        > Quoted principle\n\n\
        1. First step\n\
        2. Second step\n\n\
        - [x] Done task\n\
        - [ ] Open task\n\n\
        ---\n\n\
        ```rust\nlet x = 42;\n```\n\n\
        | Account | Amount |\n\
        | :--- | ---: |\n\
        | Cash | $1,000.00 |\n\
        | **Total** | `$1,000.00` |\n";
    let mut b = Build::new("gpui-md");
    let (md, _, _) =
        b.s.file_document("plans", "plan.md", "text/markdown", src.as_bytes(), None)
            .unwrap();
    let (txt, _, _) =
        b.s.file_document(
            "notes",
            "notes.txt",
            "text/plain; charset=utf-8",
            b"Meeting notes\nall agreed",
            None,
        )
        .unwrap();
    let (bad, _, _) =
        b.s.file_document("notes", "bad.md", "text/markdown", b"caf\xe9", None)
            .unwrap();
    let (xmd, _, _) =
        b.s.file_document(
            "notes",
            "legacy.md",
            "text/x-markdown",
            b"Legacy *md*",
            None,
        )
        .unwrap();
    let oversized = vec![b'a'; crate::receipts::MAX_TEXT_BYTES + 1];
    let (big_txt, _, _) =
        b.s.file_document("notes", "huge.txt", "text/plain", &oversized, None)
            .unwrap();
    let (_dir, books) = b.books();

    let (view, cx) = open(cx, Arc::new(books), 360.0, 400.0);
    go(&view, cx, Route::Document(md));
    settle(&view, cx);
    assert!(drawn(cx, "document-text"));
    assert!(!drawn(cx, "document-error"));
    assert!(!drawn(cx, "document-pages"));
    let table_bounds = cx
        .debug_bounds("document-md-table-0")
        .expect("markdown table rendered");
    assert!(
        table_bounds.origin.x + table_bounds.size.width <= px(360.5),
        "table fits phone width: {table_bounds:?}"
    );
    // Clicking the rendered paragraph does not navigate away or open external links.
    click(cx, "document-md-1");
    assert_eq!(route(&view, cx), Route::Document(md));

    // Text tiles appear on the Documents list.
    go(&view, cx, Route::Documents);
    settle(&view, cx);
    assert!(drawn(cx, &format!("doc-thumb-text-{md}")));
    assert!(drawn(cx, &format!("doc-thumb-text-{txt}")));
    assert!(drawn(cx, &format!("doc-thumb-failed-{bad}")));

    // Plain text renders, invalid UTF-8 says why.
    go(&view, cx, Route::Document(txt));
    settle(&view, cx);
    assert!(drawn(cx, "document-plain-text"));
    assert!(!drawn(cx, "document-error"));

    go(&view, cx, Route::Document(bad));
    settle(&view, cx);
    assert!(drawn(cx, "document-error"));
    assert!(!drawn(cx, "document-text"));

    go(&view, cx, Route::Document(xmd));
    settle(&view, cx);
    assert!(drawn(cx, "document-text"));
    assert!(!drawn(cx, "document-error"));

    go(&view, cx, Route::Document(big_txt));
    settle(&view, cx);
    assert!(drawn(cx, "document-error"));
    assert!(!drawn(cx, "document-text"));

    // Verify parsed Markdown inline styles and table structure directly.
    let blocks = super::documents::parse_markdown(src);
    assert!(matches!(
        &blocks[0],
        super::documents::MdBlock::Heading { level: 1, content, .. }
            if content.text == "Studio plan"
    ));
    let para = blocks
        .iter()
        .find_map(|b| match b {
            super::documents::MdBlock::Paragraph { content, .. }
                if content.text.contains("goal") =>
            {
                Some(content)
            }
            _ => None,
        })
        .expect("styled paragraph");
    let has = |needle: &str, pred: fn(&super::documents::InlineStyle) -> bool| {
        para.spans
            .iter()
            .any(|s| &para.text[s.range.clone()] == needle && pred(&s.style))
    };
    assert!(has("goal", |s| s.bold), "{:?}", para.spans);
    assert!(has("ten", |s| s.italic), "{:?}", para.spans);
    assert!(has("zero", |s| s.strike), "{:?}", para.spans);
    assert!(has("apps", |s| s.code), "{:?}", para.spans);
    assert!(has("a link", |s| s.link), "{:?}", para.spans);

    let table = blocks
        .iter()
        .find_map(|b| match b {
            super::documents::MdBlock::Table {
                alignments,
                headers,
                rows,
                ..
            } => Some((alignments, headers, rows)),
            _ => None,
        })
        .expect("parsed table");
    assert_eq!(table.0.len(), 2);
    assert_eq!(
        table.1.iter().map(|h| h.text.as_str()).collect::<Vec<_>>(),
        vec!["Account", "Amount"]
    );
    assert_eq!(table.2.len(), 2);
    assert!(table.2[1][0].spans.iter().any(|s| s.style.bold));
    assert!(table.2[1][1].spans.iter().any(|s| s.style.code));
}

#[gpui::test]
fn preview_text_is_selectable_and_copies_selection(cx: &mut TestAppContext) {
    let mut b = Build::new("gpui-doc-select");
    let (txt, _, _) =
        b.s.file_document(
            "notes",
            "notes.txt",
            "text/plain",
            b"Alpha Bravo Charlie Delta",
            None,
        )
        .unwrap();
    let (_dir, books) = b.books();
    let (view, cx) = open(cx, Arc::new(books), 1440.0, 920.0);
    go(&view, cx, Route::Document(txt));
    settle(&view, cx);

    let bounds = cx
        .debug_bounds("document-plain-text")
        .expect("selectable plain text");
    let start = gpui::point(bounds.origin.x + px(4.0), bounds.origin.y + px(8.0));
    let end = gpui::point(bounds.origin.x + px(80.0), bounds.origin.y + px(8.0));
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(String::new()));
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    cx.simulate_keystrokes("secondary-c");
    cx.run_until_parked();
    let copied = cx
        .read_from_clipboard()
        .and_then(|c| c.text())
        .unwrap_or_default();
    assert!(
        !copied.is_empty() && "Alpha Bravo Charlie Delta".contains(&copied),
        "expected selected substring, got {copied:?}"
    );

    // Select-all + copy copies the full text.
    cx.simulate_keystrokes("secondary-a secondary-c");
    cx.run_until_parked();
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
        Some("Alpha Bravo Charlie Delta")
    );

    // Mouse Back still navigates after selecting text.
    let at = cx.debug_bounds("crumb").expect("top bar").center();
    let back_btn = MouseButton::Navigate(NavigationDirection::Back);
    cx.simulate_mouse_down(at, back_btn, Modifiers::none());
    cx.simulate_mouse_up(at, back_btn, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(route(&view, cx), Route::Overview);
}

#[gpui::test]
fn markdown_blocks_are_selectable_and_copy_text(cx: &mut TestAppContext) {
    let mut b = Build::new("gpui-md-select");
    let (md, _, _) =
        b.s.file_document(
            "plans",
            "notes.md",
            "text/markdown",
            b"# Plan\n\nSecond **paragraph** line.\n",
            None,
        )
        .unwrap();
    let (_dir, books) = b.books();
    let (view, cx) = open(cx, Arc::new(books), 1440.0, 920.0);
    go(&view, cx, Route::Document(md));
    settle(&view, cx);

    let bounds = cx
        .debug_bounds("document-md-1")
        .expect("markdown paragraph");
    let click_pt = gpui::point(bounds.origin.x + px(8.0), bounds.origin.y + px(8.0));
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(String::new()));
    cx.simulate_mouse_down(click_pt, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(click_pt, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    cx.simulate_keystrokes("secondary-a secondary-c");
    cx.run_until_parked();
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
        Some("Second paragraph line.")
    );
}

fn two_page_pdf() -> Vec<u8> {
    let p1 = b"BT /F1 18 Tf 56 740 Td (Page One) Tj ET\n";
    let p2 = b"BT /F1 18 Tf 56 740 Td (Page Two) Tj ET\n";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R >> >> /Contents 6 0 R >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R >> >> /Contents 7 0 R >>".to_string(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        format!(
            "<< /Length {} >>\nstream\n{}endstream",
            p1.len(),
            std::str::from_utf8(p1).unwrap()
        ),
        format!(
            "<< /Length {} >>\nstream\n{}endstream",
            p2.len(),
            std::str::from_utf8(p2).unwrap()
        ),
    ];
    let mut pdf = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let xref = pdf.len();
    pdf.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for off in offsets {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    pdf
}

#[gpui::test]
fn multipage_pdf_statement_and_reconciliation_links_render(cx: &mut TestAppContext) {
    let mut b = Build::new("gpui-doc-stmt");
    let (cash, capital) = (b.cash, b.capital);
    let e = b.post(d(2026, 1, 2), cash, capital, 100_000);
    b.s.mark_cleared(e, 0, true).unwrap();
    let (stmt, _, _) =
        b.s.file_document(
            "statement",
            "jan-2026.pdf",
            "application/pdf",
            &two_page_pdf(),
            Some("January statement"),
        )
        .unwrap();
    b.s.record_statement(ledger_store::Statement {
        attachment_id: stmt,
        account_id: cash,
        period_start: d(2026, 1, 1),
        period_end: d(2026, 1, 31),
        opening_balance: rust_decimal::Decimal::ZERO,
        closing_balance: rust_decimal::Decimal::new(100_000, 2),
    })
    .unwrap();
    let rec = b.s.complete_reconciliation(stmt).unwrap();
    b.s.void_reconciliation(rec.id, "Duplicate import").unwrap();
    let (_dir, books) = b.books();
    let books = Arc::new(books);
    let (view, cx) = open(cx, books.clone(), 1440.0, 920.0);
    go(&view, cx, Route::Document(stmt));
    settle(&view, cx);
    assert!(drawn(cx, "document-pages"));
    let full = view.read_with(cx, |v, _| {
        let t = v.tab().unwrap();
        let a = books.attachments.iter().find(|a| a.id == stmt).unwrap();
        t.pages
            .receipts
            .full(&a.blob_sha, &a.mime_type, books.blob_root())
    });
    assert!(matches!(full, Shown::Pages(pages) if pages.len() == 2));
    // Statement is linked to both Account and Reconciliation; clicking Reconciliation opens it.
    assert!(drawn(cx, "document-link-0"));
    assert!(drawn(cx, "document-link-1"));
    click(cx, "document-link-1");
    assert!(matches!(
        route(&view, cx),
        Route::Account(_) | Route::Reconciliation(_)
    ));
}

#[gpui::test]
fn legacy_thumbnails_scaling_missing_blob_and_links(cx: &mut TestAppContext) {
    fn png_sized(w: u32, h: u32) -> Vec<u8> {
        let mut out = Vec::new();
        image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            w,
            h,
            image::Rgba([40, 90, 160, 255]),
        ))
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
        out
    }

    let mut b = Build::new("gpui-legacy-parity");
    let (cash, capital) = (b.cash, b.capital);
    let _e = b.post(d(2026, 1, 2), cash, capital, 100_000);
    let (wide, wide_sha, _) =
        b.s.file_document(
            "photo",
            "wide.png",
            "image/png",
            &png_sized(1200, 600),
            None,
        )
        .unwrap();
    let (_small, small_sha, _) =
        b.s.file_document(
            "photo",
            "small.png",
            "image/png",
            &png_sized(300, 200),
            None,
        )
        .unwrap();
    let (long, long_sha, _) =
        b.s.file_document(
            "photo",
            "long.png",
            "image/png",
            &png_sized(400, 9000),
            None,
        )
        .unwrap();
    let (huge, huge_sha, _) =
        b.s.file_document(
            "photo",
            "huge.png",
            "image/png",
            &png_sized(9000, 300),
            None,
        )
        .unwrap();
    let (bin, _, _) =
        b.s.file_document(
            "other",
            "raw.bin",
            "application/octet-stream",
            b"\x00\x01\x02",
            None,
        )
        .unwrap();
    let (withdrawn_id, _, _) =
        b.s.file_document("other", "old.png", "image/png", &png_sized(20, 20), None)
            .unwrap();
    b.s.withdraw_attachment(withdrawn_id, "Superseded").unwrap();
    let (_dir, books) = b.books();
    let books = Arc::new(books);
    let cache = tempfile::tempdir().unwrap();

    let (view, cx) = open(cx, books.clone(), 1440.0, 920.0);
    view.read_with(cx, |v, _| {
        let t = v.tab().unwrap();
        t.pages
            .receipts
            .attach(t.jobs().spawner(), None, Some(cache.path().into()));
    });
    go(&view, cx, Route::Documents);
    settle(&view, cx);

    // Withdrawn file hidden by default, shown when toggled.
    assert!(!drawn(cx, &format!("doc-tile-{withdrawn_id}")));
    click(cx, "documents-withdrawn");
    settle(&view, cx);
    assert!(drawn(cx, &format!("doc-tile-{withdrawn_id}")));
    click(cx, "documents-withdrawn");

    // Unsupported MIME type shows thumbnail failure and error in detail.
    assert!(drawn(cx, &format!("doc-thumb-failed-{bin}")));
    go(&view, cx, Route::Document(bin));
    settle(&view, cx);
    assert!(drawn(cx, "document-error"));

    // Thumbnails follow legacy dimensions and are cached on disk by hash.
    let wide_img = image::open(cache.path().join(format!("{wide_sha}.png"))).unwrap();
    assert_eq!((wide_img.width(), wide_img.height()), (560, 280));
    let small_img = image::open(cache.path().join(format!("{small_sha}.png"))).unwrap();
    assert_eq!((small_img.width(), small_img.height()), (300, 200));
    let long_img = image::open(cache.path().join(format!("{long_sha}.png"))).unwrap();
    assert_eq!((long_img.width(), long_img.height()), (400, 420));
    let huge_img = image::open(cache.path().join(format!("{huge_sha}.png"))).unwrap();
    assert_eq!((huge_img.width(), huge_img.height()), (560, 18));

    // Huge image (> MAX_SIDE) scales down and renders without crashing.
    go(&view, cx, Route::Document(huge));
    settle(&view, cx);
    assert!(drawn(cx, "document-pages"));
    assert!(!drawn(cx, "document-error"));
    let huge_full = view.read_with(cx, |v, _| {
        v.tab()
            .unwrap()
            .pages
            .receipts
            .full(&huge_sha, "image/png", books.blob_root())
    });
    assert!(
        matches!(huge_full, Shown::Pages(pages) if pages[0].size(0).width.0 <= 8192),
        "huge image must scale to MAX_SIDE"
    );
    let _ = (wide, long);

    // Cached thumbnail is used on next launch while blob exists, but refused if blob is deleted.
    std::fs::write(
        cache.path().join(format!("{wide_sha}.png")),
        png_sized(7, 5),
    )
    .unwrap();
    let (view2, cx2) = open(cx, books.clone(), 1440.0, 920.0);
    view2.read_with(cx2, |v, _| {
        let t = v.tab().unwrap();
        t.pages
            .receipts
            .attach(t.jobs().spawner(), None, Some(cache.path().into()));
    });
    go(&view2, cx2, Route::Documents);
    settle(&view2, cx2);
    let cached = view2.read_with(cx2, |v, _| {
        v.tab()
            .unwrap()
            .pages
            .receipts
            .thumb(&wide_sha, "image/png", books.blob_root())
    });
    assert!(
        matches!(cached, Shown::Pages(pages) if pages[0].size(0).width.0 == 7 && pages[0].size(0).height.0 == 5)
    );

    // Delete long.png's blob from disk: even with its cached thumbnail, it must fail verification.
    let long_blob = walk(&books.blob_root(), &long_sha).unwrap();
    std::fs::remove_file(long_blob).unwrap();
    let (view3, cx3) = open(cx, books, 1440.0, 920.0);
    view3.read_with(cx3, |v, _| {
        let t = v.tab().unwrap();
        t.pages
            .receipts
            .attach(t.jobs().spawner(), None, Some(cache.path().into()));
    });
    go(&view3, cx3, Route::Documents);
    settle(&view3, cx3);
    assert!(drawn(cx3, &format!("doc-thumb-failed-{long}")));
}
