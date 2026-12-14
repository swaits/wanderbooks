//! The GPUI viewer is read-only: it never writes into the books.
//!
//! ```text
//! GOAL: Tobin, Mo, and the CPA can open the books in the viewer
//!       without any chance of changing them.
//! SOURCE: DECISION (AGENTS.md: "read-only and live ... It never writes;
//!         changes go through you").
//! INVARIANTS:
//!   1. With every file and folder of the books made read-only on disk,
//!      the viewer still loads, follows live, and renders every page
//!      (receipts included), and reports the books whole.
//!   2. Afterwards every file holds the same bytes, size, and
//!      modification time, and no file has appeared or gone; on writable
//!      books too (no SQLite -wal or -shm created beside the database).
//!   3. A receipt tampered with after it was shown is refused once the
//!      books have followed a change; unchanged ones are not rendered
//!      again.
//! SCENARIOS: one demo company, as two fixtures in turn: read-only on
//!      disk, then writable. Each is one window over a live loader that
//!      goes through every route.
//! ```

#[path = "support/gpui.rs"]
mod gpui_support;

use gpui::{Entity, TestAppContext, VisualTestContext, px, size};
use ledger_gui::data::{self, Source};
use ledger_gui::nav::{ReportKind, Route};
use ledger_gui::ui::receipts::Shown;
use ledger_gui::ui::{Launch, WbApp};
use ledger_store::Store;
use std::collections::BTreeMap;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

type Tree = BTreeMap<PathBuf, (Vec<u8>, u64, SystemTime)>;

fn tree(root: &Path) -> Tree {
    fn walk(root: &Path, d: &Path, out: &mut Tree) {
        for e in std::fs::read_dir(d).unwrap() {
            let p = e.unwrap().path();
            let m = std::fs::symlink_metadata(&p).unwrap();
            if m.is_dir() {
                walk(root, &p, out);
            } else {
                out.insert(
                    p.strip_prefix(root).unwrap().to_path_buf(),
                    (std::fs::read(&p).unwrap(), m.len(), m.modified().unwrap()),
                );
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

fn unchanged(before: &Tree, dir: &Path, what: &str) {
    let after = tree(dir);
    let changed: Vec<_> = before
        .keys()
        .chain(after.keys())
        .filter(|k| before.get(*k) != after.get(*k))
        .collect();
    assert!(changed.is_empty(), "the viewer changed {what}: {changed:?}");
}

/// Every file 0444 and folder 0555 (`read_only`), or back to 0644/0755.
/// On Windows a file gets its read-only attribute (which stops a write
/// to it) and a folder is left as it is: a folder can't be made
/// read-only there.
fn set_read_only(root: &Path, read_only: bool) {
    fn walk(p: &Path, ro: bool) {
        let m = std::fs::symlink_metadata(p).unwrap();
        if m.is_dir() {
            #[cfg(unix)]
            if !ro {
                std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            for e in std::fs::read_dir(p).unwrap() {
                walk(&e.unwrap().path(), ro);
            }
            #[cfg(unix)]
            if ro {
                std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o555)).unwrap();
            }
        } else {
            #[cfg(unix)]
            {
                let mode = if ro { 0o444 } else { 0o644 };
                std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode)).unwrap();
            }
            #[cfg(windows)]
            {
                let mut permissions = m.permissions();
                permissions.set_readonly(ro);
                std::fs::set_permissions(p, permissions).unwrap();
            }
        }
    }
    walk(root, read_only);
}

/// Makes the books writable again and removes them when dropped, so a
/// run that passes or fails never leaves a folder behind, let alone one no
/// one can delete.
struct Writable(PathBuf);
impl Drop for Writable {
    fn drop(&mut self) {
        if self.0.exists() {
            set_read_only(&self.0, false);
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

/// The element a route's page draws itself as.
fn page_of(route: &Route) -> &'static str {
    match route {
        Route::Overview => "overview",
        Route::Transactions => "transactions",
        Route::Entry(_) => "entry",
        Route::Cash => "cash",
        Route::Profit => "profit",
        Route::Reports(_) => "report",
        Route::Accounts => "accounts",
        Route::Account(_) => "account",
        Route::Assets => "assets",
        Route::Asset(_) => "asset",
        Route::Parties => "parties",
        Route::Party(_) => "party",
        Route::Projects => "projects",
        Route::Project(_) => "project",
        Route::Document(_) => "document",
        Route::Documents => "documents",
        Route::JournalEvent(_) => "journal-event",
        Route::Journal => "journal",
        Route::Company => "company",
        Route::Invoice(_) | Route::Bill(_) => "invoice",
        Route::Receivables | Route::Payables => "invoices",
        Route::Reconciliation(_) => "reconciliation",
        Route::Connect => "connect",
    }
}

/// Take what the threads have sent until `done` holds (they are real
/// threads; GPUI's test scheduler takes no wake from them).
fn pump_until(
    view: &Entity<WbApp>,
    cx: &mut VisualTestContext,
    what: &str,
    done: impl Fn(&WbApp) -> bool,
) {
    // A hang guard only: a debug build takes a minute over every
    // thumbnail on a loaded machine.
    let deadline = Instant::now() + Duration::from_secs(300);
    loop {
        view.update(cx, |app, cx| app.pump(cx));
        cx.run_until_parked();
        let (ok, error) = view.read_with(cx, |app, _| {
            (done(app), app.tab().and_then(|t| t.error.clone()))
        });
        assert_eq!(error, None, "{what}");
        if ok {
            return;
        }
        assert!(Instant::now() < deadline, "{what}: never happened");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Every render asked for has been answered.
fn settle(view: &Entity<WbApp>, cx: &mut VisualTestContext) {
    pump_until(view, cx, "renders", |app| {
        !app.tab().unwrap().pages.receipts.busy()
    });
}

fn go(view: &Entity<WbApp>, cx: &mut VisualTestContext, route: Route) {
    view.update(cx, |app, cx| app.go(route.clone(), cx));
    cx.run_until_parked();
    settle(view, cx);
    assert_eq!(gpui_support::route(view, cx), route);
    gpui_support::require_bounds(cx, page_of(&route));
    if matches!(route, Route::Document(_)) {
        gpui_support::require_bounds(cx, "document-pages");
    }
}

/// One window following `source` live, its thumbnails kept in `cache`
/// (never the user's cache).
fn open_live<'a>(
    cx: &'a mut TestAppContext,
    source: &Source,
    cache: &Path,
) -> (Entity<WbApp>, &'a mut VisualTestContext) {
    let launch = Launch::Start(ledger_gui::Start::Only(source.clone()));
    let (view, cx) = cx.add_window_view(|_, cx| WbApp::new_with(launch, None, Arc::new(|| {}), cx));
    view.read_with(cx, |app, _| {
        let tab = app.tab().unwrap();
        let running = tab.jobs().watch().running();
        assert!(
            !running.iter().any(|n| n.contains("render")),
            "renderers started before the cache was set: {running:?}"
        );
        tab.pages
            .receipts
            .attach(tab.jobs().spawner(), None, Some(cache.to_path_buf()));
    });
    cx.simulate_resize(size(px(1280.0), px(800.0)));
    pump_until(&view, cx, "the live loader's books", |app| {
        app.tab().unwrap().books.is_some()
    });
    view.read_with(cx, |app, _| {
        let books = app.tab().unwrap().books.as_ref().unwrap();
        assert!(
            matches!(books.integrity.disk, ledger_store::DiskCheck::Matches),
            "books reported as {:?}",
            books.integrity.disk
        );
        assert!(books.integrity.file_failures.is_empty());
    });
    (view, cx)
}

/// Close the tab and wait until its loader and renderers have ended.
fn close(view: &Entity<WbApp>, cx: &mut VisualTestContext) {
    let jobs = view.read_with(cx, |app, _| app.tab().unwrap().jobs().watch());
    view.update(cx, |app, cx| app.close(0, cx));
    cx.run_until_parked();
    assert!(
        jobs.wait_ended(Duration::from_secs(60)),
        "still running: {:?}",
        jobs.running()
    );
}

/// Where the blob store keeps `sha` (docs/receipt-store.md).
fn blob(source: &Source, sha: &str) -> PathBuf {
    source
        .data_dir
        .join("blobs")
        .join(&sha[0..2])
        .join(&sha[2..4])
        .join(sha)
}

#[gpui::test]
fn the_viewer_never_writes_into_the_books(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let dir = fixture.path().join("root");
    let _restore = Writable(dir.clone());
    let cache = tempfile::tempdir().unwrap();
    let today = chrono::NaiveDate::from_ymd_opt(2026, 10, 12).unwrap();
    ledger_gui::demo::build(&dir, today).unwrap();
    {
        // A root marker enables Connect. Seed a bill before taking either
        // snapshot, since the demo already contains invoices but no bills.
        let mut store = Store::open(&dir.join("books-data")).unwrap();
        let vendor = store.add_vendor("Test supplies").unwrap();
        store
            .create_bill(
                vendor,
                today,
                today,
                vec![ledger_core::DocumentLine {
                    description: "Paper".into(),
                    amount: rust_decimal::Decimal::ONE,
                    class_id: None,
                    account: None,
                    quantity: None,
                    unit_price: None,
                }],
            )
            .unwrap();
    }
    std::fs::write(dir.join(ledger_store::root::MARKER_FILE), "").unwrap();
    let source = Source {
        data_dir: dir.join("books-data"),
        today: Some(today),
    };
    set_read_only(&dir, true);
    let before = tree(&dir);

    // Load once; the books are whole (the database matches the journal).
    let books = data::load_once(&source).expect("loads from read-only books");
    assert!(
        matches!(books.integrity.disk, ledger_store::DiskCheck::Matches),
        "read-only books reported as {:?}",
        books.integrity.disk
    );
    assert!(books.integrity.file_failures.is_empty());
    let entry = books.entries.last().map(|e| e.id).unwrap();
    let cash = books.cash_accounts[0];
    let invoice = books.ledger.invoices()[0].id;
    let bill = books.ledger.bills()[0].id;
    let reconciliation = books
        .cash_accounts
        .iter()
        .flat_map(|a| books.reconciliations_for(*a))
        .next()
        .unwrap()
        .id;
    let attached = books.attachments.last().unwrap();
    let (doc, doc_sha, doc_mime) = (
        attached.id,
        attached.blob_sha.clone(),
        attached.mime_type.clone(),
    );
    // Another file, one that stays as it is.
    let other = books
        .attachments
        .iter()
        .find(|a| a.blob_sha != doc_sha && a.mime_type == "application/pdf")
        .unwrap();
    let (other_sha, other_mime) = (other.blob_sha.clone(), other.mime_type.clone());
    let event = books.seq();
    let asset = books
        .ledger
        .registered_assets()
        .next()
        .map(|a| a.id)
        .unwrap();
    let party = books.ledger.parties().next().map(|p| p.id).unwrap();
    // Every project's page too (visiting_project_pages_changes_nothing).
    let projects: Vec<u32> = books.ledger.list_classes().iter().map(|c| c.id).collect();
    assert!(!projects.is_empty(), "the demo has projects");
    drop(books);

    let mut routes = vec![
        Route::Overview,
        Route::Transactions,
        Route::Entry(entry),
        Route::Cash,
        Route::Profit,
        Route::Reports(ReportKind::ProfitAndLoss),
        Route::Reports(ReportKind::BalanceSheet),
        Route::Reports(ReportKind::CashFlow),
        Route::Reports(ReportKind::TrialBalance),
        Route::Reports(ReportKind::GeneralLedger),
        Route::Reports(ReportKind::TaxSummary),
        Route::Reports(ReportKind::Vendor1099),
        Route::Reports(ReportKind::ArAging),
        Route::Reports(ReportKind::ApAging),
        Route::Reports(ReportKind::MembersEquity),
        Route::Reports(ReportKind::FixedAssetRegister),
        Route::Accounts,
        Route::Account(cash),
        Route::Reconciliation(reconciliation),
        Route::Receivables,
        Route::Invoice(invoice),
        Route::Payables,
        Route::Bill(bill),
        Route::Connect,
        Route::Assets,
        Route::Asset(asset),
        Route::Parties,
        Route::Party(party),
        Route::Projects,
        Route::Document(doc),
        Route::JournalEvent(event),
        Route::Documents,
        Route::Company,
        Route::Journal,
    ];
    routes.extend(projects.iter().map(|&c| Route::Project(c)));
    assert!(routes.len() >= 37, "{} routes", routes.len());

    // Read-only: followed live, every page rendered, receipts included.
    {
        let (view, cx) = open_live(cx, &source, cache.path());
        for route in &routes {
            go(&view, cx, route.clone());
        }
        close(&view, cx);
    }
    unchanged(&before, &dir, "read-only books");
    set_read_only(&dir, false);
    assert!(
        std::fs::read_dir(cache.path()).unwrap().next().is_some(),
        "no thumbnail was rendered"
    );

    // Writable: loading and checking creates nothing (no SQLite -wal or
    // -shm beside the database), and neither does any page.
    let before = tree(&dir);
    let books = data::load_once(&source).unwrap();
    assert!(matches!(
        books.integrity.disk,
        ledger_store::DiskCheck::Matches
    ));
    drop(books);
    unchanged(&before, &dir, "writable books on a load");
    let (view, cx) = open_live(cx, &source, cache.path());
    for route in &routes {
        go(&view, cx, route.clone());
    }
    unchanged(&before, &dir, "writable books");

    // Keep what was drawn: another file's thumbnail, and the document.
    let thumb = |view: &Entity<WbApp>, cx: &mut VisualTestContext, sha: &str, mime: &str| {
        view.read_with(cx, |app, _| {
            let tab = app.tab().unwrap();
            let root = tab.books.as_ref().unwrap().blob_root();
            tab.pages.receipts.thumb(sha, mime, root)
        })
    };
    go(&view, cx, Route::Documents);
    let Shown::Pages(kept) = thumb(&view, cx, &other_sha, &other_mime) else {
        panic!("the other file has no thumbnail");
    };
    go(&view, cx, Route::Document(doc));

    // The receipt is tampered with, then the books change: live follow.
    std::fs::write(blob(&source, &doc_sha), b"not what was filed").unwrap();
    let (updates, files) = view.read_with(cx, |app, _| {
        let tab = app.tab().unwrap();
        (tab.updates, tab.books.as_ref().unwrap().attachments.len())
    });
    let mut store = Store::open(&source.data_dir).unwrap();
    store
        .file_document("accounting", "note.txt", "text/plain", b"a new note", None)
        .unwrap();
    drop(store);
    pump_until(&view, cx, "the change followed live", |app| {
        let tab = app.tab().unwrap();
        tab.updates > updates && tab.books.as_ref().unwrap().attachments.len() == files + 1
    });
    view.read_with(cx, |app, _| {
        let books = app.tab().unwrap().books.as_ref().unwrap();
        assert!(
            books
                .integrity
                .file_failures
                .iter()
                .any(|(id, _)| *id == doc),
            "the integrity summary must flag the same file as the preview"
        );
    });
    // Nothing that is unchanged is rendered again.
    let Shown::Pages(still) = thumb(&view, cx, &other_sha, &other_mime) else {
        panic!("an unchanged thumbnail was dropped");
    };
    assert!(Arc::ptr_eq(&kept[0], &still[0]), "rendered again");
    settle(&view, cx);
    assert!(
        gpui_support::bounds(cx, "document-pages").is_none(),
        "the tampered receipt is still shown"
    );
    gpui_support::require_bounds(cx, "document-error");
    assert!(matches!(
        thumb(&view, cx, &doc_sha, &doc_mime),
        Shown::Loading | Shown::Failed(_)
    ));
    go(&view, cx, Route::Documents);
    gpui_support::require_bounds(cx, &format!("doc-thumb-failed-{doc}"));
    close(&view, cx);
}
