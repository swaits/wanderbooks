//! The viewer's update notice and its "Check for updates" menu item
//! (owner.rs, P11a step 4): a staged update the owner reports shows a
//! standing notice with an "Update now" button; the menu can look for one;
//! accepting hands the work to the owner, off the UI thread.

use chrono::NaiveDate;
use ledger_core::Currency;
use ledger_gui::data::{self, Source};
use ledger_gui::owner::{NewerVersion, Owner, RestorePlan, UpdateWaiting, book_id_of_dir};
use ledger_store::Store;
use std::path::PathBuf;
#[cfg(feature = "gpui-tests")]
use std::sync::Arc;
use std::sync::Mutex;

/// An owner with an update that waits once it has been "found".
#[derive(Default)]
struct Fake {
    asked: Mutex<Vec<String>>,
    staged: Mutex<bool>,
    newer: Mutex<bool>,
}

impl Fake {
    fn said(&self, what: &str) {
        self.asked
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(what.into());
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl Owner for Fake {
    fn new_books(&self, _: &str, _: &str) -> Result<String, String> {
        Err("not in these tests".into())
    }
    fn back_up_now(&self, _: &str) -> Result<Vec<String>, String> {
        Err("not in these tests".into())
    }
    fn plan_restore(
        &self,
        _: &str,
        _: Option<String>,
        _: bool,
        _: Option<ledger_gui::owner::Secret>,
    ) -> Result<RestorePlan, String> {
        Err("not in these tests".into())
    }
    fn restore(&self, _: &RestorePlan) -> Result<Vec<String>, String> {
        Err("not in these tests".into())
    }
    fn connect(&self, _: ledger_gui::owner::Agent, _: &str) -> Result<Vec<String>, String> {
        Err("not in these tests".into())
    }
    fn upgrade_format(&self, _: &str, _: &str) -> Result<Vec<String>, String> {
        Err("not in these tests".into())
    }
    fn update_waiting(&self) -> Option<UpdateWaiting> {
        (*self.staged.lock().unwrap()).then(|| UpdateWaiting {
            version: "9.1.0".into(),
            staged_at: "2026-10-30T08:00:00Z".into(),
        })
    }
    fn newer_version(&self) -> Option<NewerVersion> {
        (*self.newer.lock().unwrap()).then(|| NewerVersion {
            version: "9.2.0".into(),
            page: "https://example.test/releases/latest".into(),
        })
    }
    fn check_for_updates(&self) -> Result<Vec<String>, String> {
        self.said("check");
        *self.staged.lock().unwrap() = true;
        Ok(vec!["Version 9.1.0 is downloaded and checked.".into()])
    }
    fn apply_update(&self) -> Result<Vec<String>, String> {
        self.said("apply");
        *self.staged.lock().unwrap() = false;
        Ok(vec!["Version 9.1.0 is installed.".into()])
    }
}

fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 10, 15).unwrap()
}

/// Books in a data root (`root`: a folder holding the root's marker), or
/// outside one (as the demo's are).
fn books(root: bool) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::Builder::new()
        .prefix("wb-gui-owner-")
        .tempdir()
        .unwrap();
    let book = if root {
        std::fs::write(dir.path().join(ledger_store::root::MARKER_FILE), b"").unwrap();
        dir.path().join("books").join("acme")
    } else {
        dir.path().join("books-data")
    };
    std::fs::create_dir_all(&book).unwrap();
    drop(Store::create(&book, Currency::USD).unwrap());
    let loaded = data::load_once(&Source {
        data_dir: book.clone(),
        today: Some(today()),
    })
    .unwrap();
    assert_eq!(loaded.today, today());
    (dir, book)
}

#[test]
fn fake_owner_stages_and_clears_updates_and_distinguishes_data_root() {
    let (_in_root_dir, in_root) = books(true);
    let (_outside_dir, outside) = books(false);
    assert_eq!(book_id_of_dir(&in_root).as_deref(), Some("acme"));
    assert_eq!(book_id_of_dir(&outside), None);

    let f = Fake::default();
    assert!(f.update_waiting().is_none());
    assert!(f.newer_version().is_none());
    let checked = f.check_for_updates().unwrap();
    assert!(checked[0].contains("downloaded and checked"));
    assert_eq!(f.update_waiting().unwrap().version, "9.1.0");
    let applied = f.apply_update().unwrap();
    assert!(applied[0].contains("installed"));
    assert!(f.update_waiting().is_none());
    assert_eq!(f.asked(), ["check", "apply"]);
}

#[cfg(feature = "gpui-tests")]
#[path = "support/gpui_owner.rs"]
mod gpui_owner;
#[cfg(feature = "gpui-tests")]
#[path = "support/gpui.rs"]
mod gpui_support;

#[cfg(feature = "gpui-tests")]
fn open_books(
    cx: &mut gpui::TestAppContext,
    book: PathBuf,
    fake: Arc<Fake>,
) -> (
    gpui::Entity<ledger_gui::ui::WbApp>,
    &mut gpui::VisualTestContext,
) {
    use gpui::{px, size};
    use ledger_gui::ui::Launch;
    let owner: Arc<dyn Owner> = fake;
    let (view, cx) = gpui_owner::open_launch(
        cx,
        Launch::Start(ledger_gui::Start::Only(Source {
            data_dir: book,
            today: Some(today()),
        })),
        Some(owner),
        size(px(1200.0), px(900.0)),
    );
    gpui_owner::wait_books(&view, cx);
    (view, cx)
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn the_menu_checks_for_updates_and_a_waiting_update_shows_a_notice_that_accepts(
    cx: &mut gpui::TestAppContext,
) {
    let f = Arc::new(Fake::default());
    let (_dir, book) = books(true);
    let (view, cx) = open_books(cx, book, f.clone());

    // Nothing waits: no notice.
    assert!(gpui_support::bounds(cx, "notice-update").is_none());
    assert!(!gpui_support::a11y_tree(cx).has_label_containing("is ready."));

    // "Check for updates" asks the owner to look; what it finds shows.
    gpui_support::click(cx, "books-menu");
    gpui_support::click(cx, "owner-check-updates");
    gpui_owner::pump_until(&view, cx, "check for updates finished", |app| {
        f.asked().len() == 1 && app.holding().is_empty() && app.tab().unwrap().owner.done.is_some()
    });
    assert_eq!(f.asked(), ["check"]);
    gpui_support::require_bounds(cx, "owner-said-0");
    gpui_support::require_bounds(cx, "notice-update");
    gpui_support::require_bounds(cx, "notice-update-now");
    let tree = gpui_support::a11y_tree(cx);
    assert!(tree.has_label_containing("downloaded and checked"));
    assert!(tree.has_label_containing("Version 9.1.0 of Wanderbooks is ready"));

    // Accepting hands it to the owner, and the notice goes once it is installed.
    gpui_support::click(cx, "notice-update-now");
    gpui_owner::pump_until(&view, cx, "update applied", |app| {
        f.asked().len() == 2 && app.holding().is_empty() && app.tab().unwrap().owner.done.is_some()
    });
    assert_eq!(f.asked(), ["check", "apply"]);
    assert!(gpui_support::bounds(cx, "notice-update").is_none());
    assert!(!gpui_support::a11y_tree(cx).has_label_containing("is ready."));
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn books_outside_a_data_root_have_no_update_notice(cx: &mut gpui::TestAppContext) {
    let f = Arc::new(Fake::default());
    *f.staged.lock().unwrap() = true;
    let (_dir, book) = books(false);
    let (_view, cx) = open_books(cx, book, f);
    assert!(gpui_support::bounds(cx, "notice-update").is_none());
    assert!(gpui_support::bounds(cx, "books-menu").is_none());
    assert!(!gpui_support::a11y_tree(cx).has_label_containing("is ready."));
}

/// WB-pkg-3: with no update of the program's own waiting, a newer version
/// the daily look found is told in a standing notice that says where to
/// get it and that books, keys and connections stay; an update that is
/// waiting is the only notice shown (one at a time).
#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn a_newer_version_is_told_with_where_to_get_it(cx: &mut gpui::TestAppContext) {
    let f = Arc::new(Fake::default());
    *f.newer.lock().unwrap() = true;
    let (_dir, book) = books(true);
    let (view, cx) = open_books(cx, book, f.clone());
    gpui_support::require_bounds(cx, "notice-newer");
    gpui_support::require_bounds(cx, "notice-download");
    let tree = gpui_support::a11y_tree(cx);
    assert!(tree.has_label_containing("Version 9.2.0 of Wanderbooks is available"));
    assert!(tree.has_label("Open the download page"));

    // One notice at a time: a staged update wins over a newer-version notice.
    gpui_support::click(cx, "books-menu");
    gpui_support::click(cx, "owner-check-updates");
    gpui_owner::pump_until(&view, cx, "staged update wins", |app| {
        f.asked().len() == 1 && app.holding().is_empty() && app.tab().unwrap().owner.done.is_some()
    });
    gpui_support::require_bounds(cx, "notice-update");
    assert!(gpui_support::bounds(cx, "notice-newer").is_none());
    let tree = gpui_support::a11y_tree(cx);
    assert!(tree.has_label_containing("is ready."));
    assert!(!tree.has_label_containing("Version 9.2.0 of Wanderbooks is available"));
}
