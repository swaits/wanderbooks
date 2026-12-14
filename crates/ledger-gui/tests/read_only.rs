//! The viewer is read-only: it never writes into the books.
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
//! ```
//!
//! Pure loader/filesystem checks run by default; GPUI viewer rendering over
//! read-only and writable books runs under `gpui-tests` (`tests/gpui_read_only.rs`
//! also covers AR/AP/reconciliation/connect routes and live receipt tampering).

#[cfg(feature = "gpui-tests")]
#[path = "support/gpui.rs"]
mod gpui_support;

use ledger_gui::Source;
use ledger_gui::data::{self, Loader, Update};
use ledger_gui::nav::{ReportKind, Route};
use std::collections::BTreeMap;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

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

/// Folders left read-only by a killed run (no destructor ran): made
/// writable and removed once their process is gone.
fn sweep_leftovers() {
    let Ok(entries) = std::fs::read_dir(std::env::temp_dir()) else {
        return;
    };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let Some(rest) = name.strip_prefix("ledger-gui-ro-") else {
            continue;
        };
        let pid = rest.strip_prefix("pure-").unwrap_or(rest);
        if pid.chars().all(|c| c.is_ascii_digit()) && Path::new("/proc").join(pid).exists() {
            continue; // still running (or the pid was reused): leave it
        }
        set_read_only(&e.path(), false);
        let _ = std::fs::remove_dir_all(e.path());
    }
}

fn demo_routes(books: &ledger_gui::books::Books) -> Vec<Route> {
    let entry = books.entries.last().map(|e| e.id).unwrap();
    let cash = books.cash_accounts[0];
    let doc = books.attachments.last().map(|a| a.id).unwrap();
    let event = books.seq();
    let asset = books
        .ledger
        .registered_assets()
        .next()
        .map(|a| a.id)
        .unwrap();
    let party = books.ledger.parties().next().map(|p| p.id).unwrap();
    let projects: Vec<u32> = books.ledger.list_classes().iter().map(|c| c.id).collect();
    assert!(!projects.is_empty(), "the demo has projects");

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
    routes.extend(projects.into_iter().map(Route::Project));
    routes
}

#[test]
fn read_only_and_writable_books_never_change_on_load_or_live_follow() {
    sweep_leftovers();
    let dir = std::env::temp_dir().join(format!("ledger-gui-ro-pure-{}", std::process::id()));
    if dir.exists() {
        set_read_only(&dir, false);
        std::fs::remove_dir_all(&dir).unwrap();
    }
    let _restore = Writable(dir.clone());
    let today = chrono::NaiveDate::from_ymd_opt(2026, 10, 12).unwrap();
    ledger_gui::demo::build(&dir, today).unwrap();
    let source = Source {
        data_dir: dir.join("books-data"),
        today: Some(today),
    };
    set_read_only(&dir, true);
    let before = tree(&dir);

    let books = data::load_once(&source).expect("loads from read-only books");
    assert!(
        matches!(books.integrity.disk, ledger_store::DiskCheck::Matches),
        "read-only books reported as {:?}",
        books.integrity.disk
    );
    assert!(books.integrity.file_failures.is_empty());
    let _routes = demo_routes(&books);
    drop(books);

    let loader = Loader::spawn(source.clone(), std::sync::Arc::new(|| {}));
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    let mut live = false;
    while std::time::Instant::now() < deadline {
        match loader.wait(Duration::from_millis(200)) {
            Some(Update::Books(_)) => {
                live = true;
                break;
            }
            Some(Update::Error(e)) => panic!("live loader on read-only books: {e}"),
            _ => {}
        }
    }
    assert!(live, "the live loader never delivered the books");
    drop(loader);

    let after = tree(&dir);
    set_read_only(&dir, false);
    let changed: Vec<_> = before
        .keys()
        .chain(after.keys())
        .filter(|k| before.get(*k) != after.get(*k))
        .collect();
    assert!(changed.is_empty(), "the loader changed {changed:?}");

    // On writable books too: loading and checking creates nothing (no
    // SQLite -wal or -shm beside the database).
    let before = tree(&dir);
    let books = data::load_once(&source).unwrap();
    assert!(matches!(
        books.integrity.disk,
        ledger_store::DiskCheck::Matches
    ));
    drop(books);
    let after = tree(&dir);
    assert_eq!(
        before.keys().collect::<Vec<_>>(),
        after.keys().collect::<Vec<_>>(),
        "the viewer created or removed files in writable books"
    );
    assert!(before == after, "the viewer changed writable books");
}

#[cfg(feature = "gpui-tests")]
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

#[cfg(feature = "gpui-tests")]
fn pump_until(
    view: &gpui::Entity<ledger_gui::ui::WbApp>,
    cx: &mut gpui::VisualTestContext,
    what: &str,
    done: impl Fn(&ledger_gui::ui::WbApp) -> bool,
) {
    let deadline = std::time::Instant::now() + Duration::from_secs(120);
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
        assert!(
            std::time::Instant::now() < deadline,
            "{what}: never happened"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn the_viewer_never_writes_into_the_books(cx: &mut gpui::TestAppContext) {
    use ledger_gui::ui::{Launch, WbApp};

    sweep_leftovers();
    let dir = std::env::temp_dir().join(format!("ledger-gui-ro-{}", std::process::id()));
    if dir.exists() {
        set_read_only(&dir, false);
        std::fs::remove_dir_all(&dir).unwrap();
    }
    let _restore = Writable(dir.clone());
    let cache = tempfile::tempdir().unwrap();
    let today = chrono::NaiveDate::from_ymd_opt(2026, 10, 12).unwrap();
    ledger_gui::demo::build(&dir, today).unwrap();
    let source = Source {
        data_dir: dir.join("books-data"),
        today: Some(today),
    };
    set_read_only(&dir, true);
    let before = tree(&dir);

    let books = data::load_once(&source).expect("loads from read-only books");
    assert!(
        matches!(books.integrity.disk, ledger_store::DiskCheck::Matches),
        "read-only books reported as {:?}",
        books.integrity.disk
    );
    assert!(books.integrity.file_failures.is_empty());
    let routes = demo_routes(&books);
    drop(books);

    let run_routes = |cx: &mut gpui::TestAppContext, label: &str| {
        let launch = Launch::Start(ledger_gui::Start::Only(source.clone()));
        let (view, vcx) = cx
            .add_window_view(|_, cx| WbApp::new_with(launch, None, std::sync::Arc::new(|| {}), cx));
        view.read_with(vcx, |app, _| {
            let tab = app.tab().unwrap();
            tab.pages
                .receipts
                .attach(tab.jobs().spawner(), None, Some(cache.path().to_path_buf()));
        });
        vcx.simulate_resize(gpui::size(gpui::px(1280.0), gpui::px(800.0)));
        pump_until(&view, vcx, label, |app| app.tab().unwrap().books.is_some());
        for route in &routes {
            view.update(vcx, |app, cx| app.go(route.clone(), cx));
            vcx.run_until_parked();
            pump_until(&view, vcx, "receipt renders", |app| {
                !app.tab().unwrap().pages.receipts.busy()
            });
            assert_eq!(gpui_support::route(&view, vcx), *route);
            gpui_support::require_bounds(vcx, page_of(route));
            assert!(
                gpui_support::bounds(vcx, "unported").is_none(),
                "{label}: {route:?} rendered unported"
            );
        }
        let jobs = view.read_with(vcx, |app, _| app.tab().unwrap().jobs().watch());
        view.update(vcx, |app, cx| app.close(0, cx));
        vcx.run_until_parked();
        assert!(
            jobs.wait_ended(Duration::from_secs(60)),
            "still running: {:?}",
            jobs.running()
        );
        vcx.update(|w, _| w.remove_window());
        cx.run_until_parked();
    };

    run_routes(cx, "read-only live loader");
    let after = tree(&dir);
    set_read_only(&dir, false);
    let changed: Vec<_> = before
        .keys()
        .chain(after.keys())
        .filter(|k| before.get(*k) != after.get(*k))
        .collect();
    assert!(changed.is_empty(), "the viewer changed {changed:?}");

    // On writable books too: loading and rendering every route creates nothing
    // (no SQLite -wal or -shm beside the database).
    let before = tree(&dir);
    let books = data::load_once(&source).unwrap();
    assert!(matches!(
        books.integrity.disk,
        ledger_store::DiskCheck::Matches
    ));
    drop(books);
    run_routes(cx, "writable live loader");
    let after = tree(&dir);
    assert_eq!(
        before.keys().collect::<Vec<_>>(),
        after.keys().collect::<Vec<_>>(),
        "the viewer created or removed files in writable books"
    );
    assert!(before == after, "the viewer changed writable books");
}
