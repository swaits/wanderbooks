//! The viewer and the format upgrade (owner.rs INVARIANT 5, plan 3.9,
//! D-39): books waiting for one show a standing notice above every page,
//! and the go-ahead is asked as the viewer opens them, with the owner
//! passphrase, handed to the owner the program gives the viewer (the
//! server checks it). "Not now" changes nothing; a refusal is said in the
//! dialog, which stays; books this version made, and books outside a
//! data root (the demo's), are never asked; the viewer writes nothing of the books.
//!
//! Full-lifecycle GPUI coverage lives in
//! `crates/ledger-gui/src/ui/owner_parity_tests.rs`
//! (`format_upgrade_asked_at_every_open_with_standing_notice`,
//! `format_upgrade_passphrase_refusal_enter_and_success`,
//! `format_upgrade_interrupted_job_never_holds_the_window`,
//! `format_upgrade_never_asked_when_current_or_outside_root`, and
//! `format_upgrade_holds_tab_and_window_and_ignores_back`); the GPUI test
//! here verifies the remaining UI copy, working/refusal labels, and
//! disabled tab-close accessibility state.

use chrono::NaiveDate;
use ledger_core::Currency;
use ledger_gui::books::Books;
use ledger_gui::data::{self, Source};
use ledger_gui::owner::{Agent, Owner, RestorePlan};
use ledger_store::{JournalFormat, Store};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// The owner passphrase the fake owner takes.
const PASS: &str = "correct horse battery";
/// The passphrase on which the fake owner's upgrade waits for the test to
/// let it go.
const HOLDS: &str = "the upgrade waits on this one";

/// A latch: opened once, it stays open.
struct Latch {
    open: Mutex<bool>,
    changed: std::sync::Condvar,
}

impl Latch {
    fn new() -> Latch {
        Latch {
            open: Mutex::new(false),
            changed: std::sync::Condvar::new(),
        }
    }

    fn open(&self) {
        *self.open.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.changed.notify_all();
    }

    #[cfg(feature = "gpui-tests")]
    fn is_open(&self) -> bool {
        *self.open.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Wait for it to open (the limit is a failure guard).
    fn wait(&self) -> bool {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
        let mut open = self.open.lock().unwrap_or_else(|e| e.into_inner());
        while !*open {
            let Some(left) = end.checked_duration_since(std::time::Instant::now()) else {
                return false;
            };
            open = self
                .changed
                .wait_timeout(open, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        true
    }
}

/// An owner that says what it was asked, and takes only PASS.
struct Fake {
    asked: Mutex<Vec<String>>,
    held_begun: Arc<Latch>,
    held_let_go: Arc<Latch>,
}

impl Default for Fake {
    fn default() -> Self {
        Self {
            asked: Mutex::new(Vec::new()),
            held_begun: Arc::new(Latch::new()),
            held_let_go: Arc::new(Latch::new()),
        }
    }
}

impl Fake {
    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

impl Owner for Fake {
    fn new_books(&self, _id: &str, _currency: &str) -> Result<String, String> {
        Err("not in these tests".into())
    }
    fn back_up_now(&self, _book: &str) -> Result<Vec<String>, String> {
        Err("not in these tests".into())
    }
    fn plan_restore(
        &self,
        _source: &str,
        _id: Option<String>,
        _replace: bool,
        _passphrase: Option<ledger_gui::owner::Secret>,
    ) -> Result<RestorePlan, String> {
        Err("not in these tests".into())
    }
    fn restore(&self, _plan: &RestorePlan) -> Result<Vec<String>, String> {
        Err("not in these tests".into())
    }
    fn connect(&self, _agent: Agent, _book: &str) -> Result<Vec<String>, String> {
        Err("not in these tests".into())
    }
    fn upgrade_format(&self, book: &str, passphrase: &str) -> Result<Vec<String>, String> {
        if passphrase == HOLDS {
            self.held_begun.open();
            assert!(self.held_let_go.wait(), "the test never let the upgrade go");
            return Ok(vec![format!("Upgraded the books \"{book}\".")]);
        }
        std::thread::sleep(std::time::Duration::from_millis(80));
        self.asked
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(format!("upgrade {book} {passphrase}"));
        if passphrase == PASS {
            Ok(vec![
                "Backed up first, and proven whole with the vault and keys: the books as they were, through event 7 (backup 0123456789ab).".into(),
                format!("Upgraded the books \"{book}\" to this version's journal format (journal format 2): now at event 8 (c4d3e2f1a0b9)."),
            ])
        } else {
            Err("that isn't the owner passphrase: nothing was changed".into())
        }
    }
}

/// Books `acme`: in a data root (`root`) or outside one, in journal
/// format 1 (as an older version wrote them) or this version's (`old`).
fn books(root: bool, old: bool) -> (tempfile::TempDir, PathBuf, Books) {
    let dir = tempfile::Builder::new()
        .prefix("wb-gui-upgrade-")
        .tempdir()
        .unwrap();
    let book = if root {
        std::fs::write(dir.path().join(ledger_store::root::MARKER_FILE), b"").unwrap();
        dir.path().join("books").join("acme")
    } else {
        dir.path().join("books-data")
    };
    std::fs::create_dir_all(&book).unwrap();
    let format = if old {
        JournalFormat::default()
    } else {
        ledger_store::format::current()
    };
    drop(Store::create_in_format(&book, Currency::USD, &format).unwrap());
    let b = load(&book);
    assert_eq!(b.format_upgrade.is_some(), old);
    (dir, book, b)
}

/// The books in `book`, as the viewer loads them.
fn load(book: &Path) -> Books {
    data::load_once(&Source {
        data_dir: book.to_path_buf(),
        today: Some(NaiveDate::from_ymd_opt(2026, 10, 20).unwrap()),
    })
    .unwrap()
}

#[test]
fn format_upgrade_is_detected_only_for_older_format_and_fake_enforces_passphrase() {
    let (_d_old, _b_old, old_books) = books(true, true);
    let upgrade = old_books.format_upgrade.expect("format 1 needs upgrade");
    assert_eq!(upgrade.from.format, 1);
    assert!(!upgrade.adds().is_empty());

    let (_d_cur, _b_cur, cur_books) = books(true, false);
    assert!(cur_books.format_upgrade.is_none());

    let fake = Fake::default();
    assert!(fake.upgrade_format("acme", "wrong").is_err());
    let ok = fake.upgrade_format("acme", PASS).unwrap();
    assert!(ok[1].contains("journal format 2"));
    assert_eq!(
        fake.asked(),
        ["upgrade acme wrong", &format!("upgrade acme {PASS}")]
    );
}

#[cfg(feature = "gpui-tests")]
#[path = "support/gpui_owner.rs"]
mod gpui_owner;
#[cfg(feature = "gpui-tests")]
#[path = "support/gpui.rs"]
mod gpui_support;

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn format_upgrade_dialog_copy_working_refusal_and_disabled_tab_close_match_spec(
    cx: &mut gpui::TestAppContext,
) {
    use gpui::{px, size};
    use ledger_gui::ui::Launch;
    use ledger_gui::ui::owner_dialogs::OwnerDialog;

    let (_dir, book, _) = books(true, true);
    let fake = Arc::new(Fake::default());
    let owner: Arc<dyn Owner> = fake.clone();
    let (view, cx) = gpui_owner::open_launch(
        cx,
        Launch::Start(ledger_gui::Start::Only(Source {
            data_dir: book,
            today: Some(NaiveDate::from_ymd_opt(2026, 10, 20).unwrap()),
        })),
        Some(owner),
        size(px(1200.0), px(900.0)),
    );
    gpui_owner::wait_books(&view, cx);

    // Standing notice and upgrade dialog copy match format-upgrade spec.
    gpui_support::require_bounds(cx, "owner-dialog");
    gpui_support::require_bounds(cx, "notice-upgrade");
    let tree = gpui_support::a11y_tree(cx);
    assert!(tree.has_label_containing("Upgrade these books' format?"));
    assert!(tree.has_label_containing("These books wait for a format upgrade."));
    let upgrade = view.read_with(cx, |app, _| match &app.tab().unwrap().owner.dialog {
        OwnerDialog::Upgrade(form) => form.upgrade.clone(),
        _ => unreachable!(),
    });
    assert_eq!(upgrade.from.format, 1);
    assert_eq!(
        upgrade.adds().first().map(String::as_str),
        Some("journal format 2")
    );
    assert_eq!(
        tree.by_element_id("upgrade-go")
            .and_then(|n| n.label.as_deref()),
        Some("Upgrade (not available)")
    );

    // Wrong passphrase hides action buttons while working, then reports refusal.
    let pass_field = view.read_with(cx, |app, _| match &app.tab().unwrap().owner.dialog {
        OwnerDialog::Upgrade(form) => form.passphrase.clone(),
        _ => unreachable!(),
    });
    pass_field.update(cx, |f, cx| f.set_text("not the passphrase at all", cx));
    assert_eq!(
        gpui_support::a11y_tree(cx)
            .by_element_id("upgrade-go")
            .and_then(|n| n.label.as_deref()),
        Some("Upgrade")
    );
    gpui_support::click(cx, "upgrade-go");
    assert!(gpui_support::bounds(cx, "upgrade-go").is_none());
    assert!(gpui_support::bounds(cx, "upgrade-not-now").is_none());
    assert!(view.read_with(cx, |app, _| matches!(
        &app.tab().unwrap().owner.dialog,
        OwnerDialog::Upgrade(form) if form.working()
    )));
    gpui_owner::pump_until(&view, cx, "refusal rendered", |app| {
        matches!(
            &app.tab().unwrap().owner.dialog,
            OwnerDialog::Upgrade(form) if !form.working() && form.problem.is_some()
        )
    });
    gpui_support::require_bounds(cx, "upgrade-go");
    assert_eq!(
        view.read_with(cx, |app, _| match &app.tab().unwrap().owner.dialog {
            OwnerDialog::Upgrade(form) => form.problem.clone(),
            _ => None,
        })
        .as_deref(),
        Some("that isn't the owner passphrase: nothing was changed")
    );

    // While an upgrade holds the books, tab-close-0 reports the hold in its
    // accessibility label and cannot close the tab.
    pass_field.update(cx, |f, cx| f.set_text(HOLDS, cx));
    gpui_support::click(cx, "upgrade-go");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !fake.held_begun.is_open() {
        assert!(
            std::time::Instant::now() < deadline,
            "held upgrade never started"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let close_label = gpui_support::a11y_tree(cx)
        .by_element_id("tab-close-0")
        .and_then(|n| n.label.clone());
    assert_eq!(
        close_label.as_deref(),
        Some("Close Unnamed company: Upgrading these books' format: wait for it to finish")
    );

    // Releasing the upgrade finishes cleanly so the window can close.
    fake.held_let_go.open();
    gpui_owner::pump_until(&view, cx, "held upgrade finished", |app| {
        app.holding().is_empty() && app.tab().unwrap().owner.dialog.name() == "none"
    });
    assert!(gpui_support::a11y_tree(cx).has_label_containing("Format upgrade: Upgraded the books"));
}
