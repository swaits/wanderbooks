//! The viewer's Books menu (owner.rs, plan P2 "Viewer menu", D-32): each
//! item hands its work to the owner the program gives the viewer, off the
//! UI thread, and says what came of it; a restore is previewed first; the
//! viewer itself writes nothing of the books; without an owner, or for
//! books outside a data root (the demo's), the menu isn't there.

use chrono::NaiveDate;
use ledger_core::Currency;
use ledger_gui::data::{self, Source};
use ledger_gui::owner::{Agent, BackupState, Owner, RestorePlan, Secret, book_id_of_dir};
use ledger_store::Store;
use std::path::{Path, PathBuf};
#[cfg(feature = "gpui-tests")]
use std::sync::Arc;
use std::sync::Mutex;

/// An owner that does nothing but say what it was asked.
#[derive(Default)]
struct Fake {
    asked: Mutex<Vec<String>>,
}

impl Fake {
    fn said(&self, what: String) {
        self.asked
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(what);
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl Owner for Fake {
    fn new_books(&self, id: &str, currency: &str) -> Result<String, String> {
        self.said(format!("new {id} {currency}"));
        Ok(format!("Made new books \"{id}\" ({currency})."))
    }
    fn back_up_now(&self, book: &str) -> Result<Vec<String>, String> {
        // Slow enough to be seen at work.
        std::thread::sleep(std::time::Duration::from_millis(300));
        self.said(format!("back up {book}"));
        Err("Not backed up to the backup folder: the backup folder isn't there (is its disk connected?)".into())
    }
    fn plan_restore(
        &self,
        source: &str,
        id: Option<String>,
        replace: bool,
        passphrase: Option<Secret>,
    ) -> Result<RestorePlan, String> {
        std::thread::sleep(std::time::Duration::from_millis(300));
        self.said(format!("plan {source} {id:?} {replace}"));
        Ok(RestorePlan {
            source: source.to_string(),
            passphrase,
            id: id.unwrap_or_else(|| "acme".into()),
            replace,
            head: (7, "ab".repeat(32)),
            lines: vec!["The backup at the disk is whole: through event 7.".into()],
        })
    }
    fn restore(&self, plan: &RestorePlan) -> Result<Vec<String>, String> {
        self.said(format!(
            "restore {} {} {}",
            plan.source, plan.id, plan.head.0
        ));
        Ok(vec![format!("Restored as \"{}\".", plan.id)])
    }
    fn backup_state(&self, book: &str) -> Result<BackupState, String> {
        self.said(format!("state {book}"));
        Ok(BackupState {
            lines: vec![
                "Not backed up: no backup folder is chosen yet.".into(),
                "Not protected by a passphrase.".into(),
            ],
            folder: None,
            sealed: false,
            ahead: false,
        })
    }
    fn set_up_backups(
        &self,
        book: &str,
        folder: Option<String>,
        passphrase: Option<Secret>,
        remove: bool,
    ) -> Result<Vec<String>, String> {
        self.said(format!(
            "set up {book} {folder:?} {} {remove}",
            if passphrase.is_some() {
                "sealed"
            } else {
                "plain"
            }
        ));
        Ok(vec!["The backup folder is chosen.".into()])
    }
    fn connect(&self, agent: Agent, book: &str) -> Result<Vec<String>, String> {
        self.said(format!("connect {agent:?} {book}"));
        Ok(vec!["Claude Code reaches the books.".into()])
    }
    fn upgrade_format(&self, book: &str, _passphrase: &str) -> Result<Vec<String>, String> {
        self.said(format!("upgrade {book}"));
        Err("not in these tests".into())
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

/// Every file under `dir`, with its bytes.
fn files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            out.extend(files(&p));
        } else {
            out.push((p.clone(), std::fs::read(&p).unwrap()));
        }
    }
    out.sort();
    out
}

#[test]
fn fake_owner_records_restore_and_backup_calls_and_root_detection() {
    let (_in_root_dir, in_root) = books(true);
    let (_outside_dir, outside) = books(false);
    assert_eq!(book_id_of_dir(&in_root).as_deref(), Some("acme"));
    assert_eq!(book_id_of_dir(&outside), None);
    assert!(!files(&in_root).is_empty());

    let f = Fake::default();
    assert!(f.back_up_now("acme").is_err());
    let plan = f
        .plan_restore("/media/disk/backups", None, false, None)
        .unwrap();
    f.restore(&plan).unwrap();
    assert_eq!(
        f.asked(),
        [
            "back up acme",
            "plan /media/disk/backups None false",
            "restore /media/disk/backups acme 7",
        ]
    );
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
fn the_books_menu_hands_each_action_to_the_owner_and_writes_nothing(cx: &mut gpui::TestAppContext) {
    use ledger_gui::nav::Route;
    use ledger_gui::ui::owner_dialogs::OwnerDialog;

    let f = Arc::new(Fake::default());
    let (_dir, book) = books(true);
    let before = files(&book);
    let (view, cx) = open_books(cx, book.clone(), f.clone());

    // Back up now: done by the owner; its trouble said, in its words.
    gpui_support::click(cx, "books-menu");
    gpui_support::click(cx, "owner-back-up-now");
    gpui_owner::pump_until(&view, cx, "back up finished", |app| {
        f.asked().len() == 1 && app.tab().unwrap().owner.done.is_some()
    });
    assert_eq!(f.asked()[0], "back up acme");
    gpui_support::require_bounds(cx, "owner-said-0");
    assert!(gpui_support::a11y_tree(cx).has_label_containing("is its disk connected"));

    // Connect an assistant…: asks the owner nothing; Connect page lists both tools.
    gpui_support::click(cx, "books-menu");
    gpui_support::click(cx, "owner-connect");
    assert_eq!(f.asked().len(), 1);
    assert_eq!(gpui_support::route(&view, cx), Route::Connect);
    gpui_support::require_bounds(cx, "connect-claude");
    gpui_support::require_bounds(cx, "connect-codex");
    assert_eq!(f.asked().len(), 1);

    view.read_with(cx, |app, cx| {
        if let Some(dock) = &app.tab().unwrap().dock {
            assert!(
                !dock.read(cx).is_open(),
                "Connect must leave the dock closed"
            );
        }
    });
    gpui_support::mouse_back(cx, "page-scroll");
    assert_eq!(gpui_support::route(&view, cx), Route::Overview);

    // New books: asked for, then made.
    gpui_support::click(cx, "books-menu");
    gpui_support::click(cx, "owner-new-books");
    let id = view.read_with(cx, |app, _| match &app.tab().unwrap().owner.dialog {
        OwnerDialog::NewBooks(form) => form.id.clone(),
        _ => unreachable!(),
    });
    id.update(cx, |field, cx| field.set_text("beta", cx));
    gpui_support::click(cx, "new-books-make");
    gpui_owner::pump_until(&view, cx, "new books made", |app| {
        f.asked().len() == 2 && app.holding().is_empty() && app.tab().unwrap().owner.done.is_some()
    });
    assert_eq!(f.asked()[1], "new beta USD");

    // Restore: previewed (the backup checked), then done for that plan.
    gpui_support::click(cx, "books-menu");
    gpui_support::click(cx, "owner-restore");
    let source = view.read_with(cx, |app, _| match &app.tab().unwrap().owner.dialog {
        OwnerDialog::Restore(form) => form.source.clone(),
        _ => unreachable!(),
    });
    source.update(cx, |field, cx| field.set_text("/media/disk/backups", cx));
    cx.run_until_parked();
    assert!(
        gpui_support::bounds(cx, "restore-do").is_none(),
        "not before it is checked"
    );
    gpui_support::click(cx, "restore-check");
    gpui_owner::pump_until(&view, cx, "restore plan checked", |app| {
        f.asked().len() == 3
            && matches!(
                &app.tab().unwrap().owner.dialog,
                OwnerDialog::Restore(form) if form.plan.is_some()
            )
    });
    assert_eq!(f.asked()[2], "plan /media/disk/backups None false");
    view.read_with(cx, |app, _| match &app.tab().unwrap().owner.dialog {
        OwnerDialog::Restore(form) => {
            let plan = form.plan.as_ref().expect("restore plan");
            assert!(
                plan.lines
                    .iter()
                    .any(|l| l.contains("is whole: through event 7"))
            );
        }
        _ => unreachable!(),
    });
    gpui_support::require_bounds(cx, "restore-do");
    assert!(gpui_support::a11y_tree(cx).has_label("Restore it"));
    gpui_support::click(cx, "restore-do");
    gpui_owner::pump_until(&view, cx, "restore finished", |app| {
        f.asked().len() == 4 && app.holding().is_empty() && app.tab().unwrap().owner.done.is_some()
    });
    assert_eq!(f.asked()[3], "restore /media/disk/backups acme 7");

    // There is no "Close the books": a company's tab, or the window, closes
    // the books (WB-app-2, WB-app-4).
    gpui_support::click(cx, "books-menu");
    gpui_support::require_bounds(cx, "menu-popover");
    assert!(!gpui_support::a11y_tree(cx).has_label_containing("Close the books"));

    // The viewer wrote nothing of the books.
    let after: Vec<_> = files(&book)
        .into_iter()
        .filter(|(p, _)| !p.starts_with(book.join("ops")))
        .collect();
    let before: Vec<_> = before
        .into_iter()
        .filter(|(p, _)| !p.starts_with(book.join("ops")))
        .collect();
    assert_eq!(after, before);
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn nothing_is_changed_while_it_is_at_work(cx: &mut gpui::TestAppContext) {
    use ledger_gui::ui::owner_dialogs::OwnerDialog;

    let f = Arc::new(Fake::default());
    let (_dir, book) = books(true);
    let (view, cx) = open_books(cx, book, f.clone());

    // A backup under way: the menu waits for it.
    gpui_support::click(cx, "books-menu");
    gpui_support::click(cx, "owner-back-up-now");
    let busy_label = gpui_support::a11y_tree(cx)
        .by_element_id("books-menu")
        .and_then(|n| n.label.clone());
    assert_eq!(busy_label.as_deref(), Some("Books (busy)"));
    gpui_support::click(cx, "books-menu");
    assert!(
        gpui_support::bounds(cx, "menu-popover").is_none(),
        "the menu cannot open while busy"
    );
    gpui_owner::pump_until(&view, cx, "back up settled", |app| {
        f.asked().len() == 1 && !app.tab().unwrap().owner.busy()
    });
    let ready_label = gpui_support::a11y_tree(cx)
        .by_element_id("books-menu")
        .and_then(|n| n.label.clone());
    assert_eq!(ready_label.as_deref(), Some("Books"));

    // A restore being checked: check/replace controls stay locked while checking,
    // and any edit drops the plan so it must be checked again.
    gpui_support::click(cx, "books-menu");
    gpui_support::click(cx, "owner-restore");
    let source = view.read_with(cx, |app, _| match &app.tab().unwrap().owner.dialog {
        OwnerDialog::Restore(form) => form.source.clone(),
        _ => unreachable!(),
    });
    source.update(cx, |field, cx| field.set_text("/media/disk/backups", cx));
    gpui_support::click(cx, "restore-check");
    let checking_label = gpui_support::a11y_tree(cx)
        .by_element_id("restore-check")
        .and_then(|n| n.label.clone());
    assert_eq!(
        checking_label.as_deref(),
        Some("Checking the backup… (not available)")
    );
    gpui_support::click(cx, "restore-replace");
    assert!(
        view.read_with(cx, |app, _| match &app.tab().unwrap().owner.dialog {
            OwnerDialog::Restore(form) => !form.replace,
            _ => unreachable!(),
        }),
        "replace cannot toggle while checking"
    );
    gpui_owner::pump_until(&view, cx, "restore check settled", |app| {
        f.asked().len() == 2
            && matches!(
                &app.tab().unwrap().owner.dialog,
                OwnerDialog::Restore(form) if form.plan.is_some()
            )
    });
    gpui_support::require_bounds(cx, "restore-do");

    // Edited after the check: checked again before it can be restored.
    source.update(cx, |field, cx| field.set_text("/media/disk/backupsx", cx));
    cx.run_until_parked();
    assert!(gpui_support::bounds(cx, "restore-do").is_none());
    let check_label = gpui_support::a11y_tree(cx)
        .by_element_id("restore-check")
        .and_then(|n| n.label.clone());
    assert_eq!(check_label.as_deref(), Some("Check it"));
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn an_older_books_dir_has_no_books_menu(cx: &mut gpui::TestAppContext) {
    let f = Arc::new(Fake::default());
    let (_dir, book) = books(false);
    let (_view, cx) = open_books(cx, book, f);
    assert!(gpui_support::bounds(cx, "books-menu").is_none());
}

/// The Backups window (D-91, D-92): how they stand in words, the folder, a
/// passphrase offered and off unless asked for, with its warning that a
/// forgotten one cannot be recovered; the owner is asked to set up only for
/// a folder, or a passphrase of 12 characters typed twice the same.
#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn the_backups_window_says_how_they_stand_and_offers_a_passphrase_plainly(
    cx: &mut gpui::TestAppContext,
) {
    use ledger_gui::ui::owner_dialogs::OwnerDialog;

    let f = Arc::new(Fake::default());
    let (_dir, book) = books(true);
    let (view, cx) = open_books(cx, book, f.clone());
    gpui_support::click(cx, "books-menu");
    gpui_support::click(cx, "owner-backups");
    gpui_owner::pump_until(&view, cx, "backup state read", |app| {
        f.asked().len() == 1
            && matches!(
                &app.tab().unwrap().owner.dialog,
                OwnerDialog::Backups(form) if form.state.is_some()
            )
    });
    assert_eq!(f.asked()[0], "state acme");
    view.read_with(cx, |app, _| match &app.tab().unwrap().owner.dialog {
        OwnerDialog::Backups(form) => {
            let state = form.state.as_ref().unwrap().as_ref().unwrap();
            assert!(
                state
                    .lines
                    .iter()
                    .any(|l| l.contains("no backup folder is chosen yet"))
            );
            assert!(!form.protect);
        }
        _ => unreachable!(),
    });

    // The passphrase is off, and its offer appears only when asked for.
    let tree = gpui_support::a11y_tree(cx);
    assert!(!tree.has_label("Passphrase"));
    assert!(!tree.has_label("The same passphrase again"));
    gpui_support::click(cx, "backups-protect");
    let tree = gpui_support::a11y_tree(cx);
    assert!(tree.has_label("Passphrase"));
    assert!(tree.has_label("The same passphrase again"));
    assert!(!tree.has_label_containing("git"));
    assert!(ledger_gui::owner::PASSPHRASE_WARNING.contains("cannot be recovered"));

    // Folder + passphrase of 12+ characters typed twice the same.
    let (folder, pass, again) =
        view.read_with(cx, |app, _| match &app.tab().unwrap().owner.dialog {
            OwnerDialog::Backups(form) => {
                (form.folder.clone(), form.pass.clone(), form.again.clone())
            }
            _ => unreachable!(),
        });
    folder.update(cx, |field, cx| field.set_text("/media/disk", cx));
    pass.update(cx, |field, cx| field.set_text("correct horse battery", cx));
    again.update(cx, |field, cx| field.set_text("correct horse battery", cx));
    gpui_support::click(cx, "backups-save");
    gpui_owner::pump_until(&view, cx, "backups saved", |app| {
        f.asked().len() == 2 && app.holding().is_empty() && app.tab().unwrap().owner.done.is_some()
    });
    assert_eq!(
        f.asked()[1],
        "set up acme Some(\"/media/disk\") sealed false"
    );
}
