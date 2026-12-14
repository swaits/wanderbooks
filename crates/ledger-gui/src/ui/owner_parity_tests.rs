//! Parity tests for the GPUI owner flows (format upgrade, backups, restore,
//! welcome, updates) and centralized mouse-Back modal guards, over fake owners
//! and synthetic temp books only.

use super::app::{Launch, WbApp, guard_close};
use super::lifecycle::{Dialog, Kept};
use super::owner_dialogs::OwnerDialog;
use crate::data::Source;
use crate::nav::Route;
use crate::owner::{
    Agent, BackupState, FirstRun, NewerVersion, Owner, RestorePlan, Roster, Secret, UpdateWaiting,
    WebRequest,
};
use gpui::{
    Entity, Focusable, Modifiers, MouseButton, NavigationDirection, TestAppContext,
    VisualTestContext, px, size,
};
use ledger_core::Currency;
use ledger_store::{JournalFormat, Store};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const PASS: &str = "correct horse battery";
const DIES: &str = "the worker dies on this one";
const HOLDS: &str = "the upgrade waits on this one";

struct Latch {
    open: Mutex<bool>,
    changed: Condvar,
}

impl Latch {
    fn new() -> Self {
        Self {
            open: Mutex::new(false),
            changed: Condvar::new(),
        }
    }

    fn open(&self) {
        *self.open.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.changed.notify_all();
    }

    fn is_open(&self) -> bool {
        *self.open.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn wait(&self) -> bool {
        let end = Instant::now() + Duration::from_secs(30);
        let mut open = self.open.lock().unwrap_or_else(|e| e.into_inner());
        while !*open {
            let Some(left) = end.checked_duration_since(Instant::now()) else {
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

struct Fake {
    asked: Mutex<Vec<String>>,
    backup_state: Mutex<Result<BackupState, String>>,
    restore_plan_err: Mutex<Option<String>>,
    restore_latch: Mutex<Option<(Arc<Latch>, Arc<Latch>)>>,
    staged: Mutex<Option<UpdateWaiting>>,
    newer: Mutex<Option<NewerVersion>>,
    first_run: Mutex<FirstRun>,
    fail_setup: Mutex<bool>,
    held_begun: Arc<Latch>,
    held_let_go: Arc<Latch>,
    stop_latch: Mutex<Option<(Arc<Latch>, Arc<Latch>)>>,
    stop_report: Mutex<Option<String>>,
    roster: Mutex<Option<Roster>>,
}

impl Default for Fake {
    fn default() -> Self {
        Self {
            asked: Mutex::new(Vec::new()),
            backup_state: Mutex::new(Ok(BackupState {
                lines: vec!["Not backed up yet.".into()],
                folder: None,
                sealed: false,
                ahead: false,
            })),
            restore_plan_err: Mutex::new(None),
            restore_latch: Mutex::new(None),
            staged: Mutex::new(None),
            newer: Mutex::new(None),
            first_run: Mutex::new(FirstRun::default()),
            fail_setup: Mutex::new(false),
            held_begun: Arc::new(Latch::new()),
            held_let_go: Arc::new(Latch::new()),
            stop_latch: Mutex::new(None),
            stop_report: Mutex::new(None),
            roster: Mutex::new(None),
        }
    }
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
    fn serves(&self) -> bool {
        self.roster.lock().unwrap().is_some()
    }
    fn serve_stop(&self) -> Result<Option<String>, String> {
        if let Some((begun, let_go)) = self.stop_latch.lock().unwrap().clone() {
            begun.open();
            assert!(let_go.wait(), "stop latch never released");
        }
        Ok(self.stop_report.lock().unwrap().clone())
    }
    fn serve_roster(&self) -> Result<Roster, String> {
        self.roster
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| "no server".into())
    }
    fn web_decide(&self, id: &str, approve: bool, post: bool) -> Result<String, String> {
        self.said(format!("web_decide {id} {approve} {post}"));
        Ok("answered".into())
    }
    fn new_books(&self, id: &str, currency: &str) -> Result<String, String> {
        self.said(format!("new {id} {currency}"));
        self.first_run.lock().unwrap().books.push(id.into());
        Ok(format!("Made \"{id}\"."))
    }
    fn back_up_now(&self, book: &str) -> Result<Vec<String>, String> {
        self.said(format!("back up {book}"));
        Ok(vec!["Backed up.".into()])
    }
    fn start_new_backup_set(&self, book: &str) -> Result<Vec<String>, String> {
        self.said(format!("new backup set {book}"));
        Ok(vec!["Started a new backup set.".into()])
    }
    fn backup_state(&self, book: &str) -> Result<BackupState, String> {
        self.said(format!("state {book}"));
        self.backup_state.lock().unwrap().clone()
    }
    fn set_up_backups(
        &self,
        book: &str,
        folder: Option<String>,
        pass: Option<Secret>,
        remove: bool,
    ) -> Result<Vec<String>, String> {
        self.said(format!(
            "set up {book} {folder:?} {} {remove}",
            pass.as_ref().map_or(0, |p| p.0.len())
        ));
        Ok(vec!["Saved.".into()])
    }
    fn save_backup(&self, book: &str, file: &str) -> Result<Vec<String>, String> {
        self.said(format!("save backup {book} {file}"));
        Ok(vec![format!("Saved {file}.")])
    }
    fn plan_restore(
        &self,
        source: &str,
        id: Option<String>,
        replace: bool,
        pass: Option<Secret>,
    ) -> Result<RestorePlan, String> {
        if let Some((begun, let_go)) = self.restore_latch.lock().unwrap().clone() {
            begun.open();
            assert!(let_go.wait(), "restore plan latch never released");
        }
        self.said(format!("plan {source} {id:?} {replace} {}", pass.is_some()));
        if let Some(err) = self.restore_plan_err.lock().unwrap().clone() {
            return Err(err);
        }
        Ok(RestorePlan {
            source: source.into(),
            passphrase: pass,
            id: id.unwrap_or_else(|| "acme".into()),
            replace,
            head: (7, "ab".into()),
            lines: vec!["The backup is whole.".into()],
        })
    }
    fn restore(&self, plan: &RestorePlan) -> Result<Vec<String>, String> {
        self.said(format!(
            "restore {} {} {} {}",
            plan.source, plan.id, plan.replace, plan.head.0
        ));
        Ok(vec!["Restored.".into()])
    }
    fn connect(&self, agent: Agent, book: &str) -> Result<Vec<String>, String> {
        self.said(format!("connect {agent:?} {book}"));
        Ok(vec!["Connected.".into()])
    }
    fn upgrade_format(&self, book: &str, passphrase: &str) -> Result<Vec<String>, String> {
        if passphrase == HOLDS {
            self.held_begun.open();
            assert!(self.held_let_go.wait(), "the test never let the upgrade go");
            self.said(format!("upgrade {book} {passphrase}"));
            return Ok(vec![format!("Upgraded the books \"{book}\".")]);
        }
        std::thread::sleep(Duration::from_millis(50));
        assert_ne!(passphrase, DIES, "the owner's worker died");
        self.said(format!("upgrade {book} {passphrase}"));
        if passphrase == PASS {
            Ok(vec![
                "Backed up first, and proven whole with the vault and keys: the books as they were, through event 7 (backup 0123456789ab).".into(),
                format!("Upgraded the books \"{book}\" to this version's journal format (journal format 2): now at event 8 (c4d3e2f1a0b9)."),
            ])
        } else {
            Err("that isn't the owner passphrase: nothing was changed".into())
        }
    }
    fn update_waiting(&self) -> Option<UpdateWaiting> {
        self.staged.lock().unwrap().clone()
    }
    fn newer_version(&self) -> Option<NewerVersion> {
        self.newer.lock().unwrap().clone()
    }
    fn check_for_updates(&self) -> Result<Vec<String>, String> {
        self.said("check updates".into());
        *self.staged.lock().unwrap() = Some(UpdateWaiting {
            version: "9.1.0".into(),
            staged_at: "2026-10-30T08:00:00Z".into(),
        });
        Ok(vec!["Version 9.1.0 is downloaded and checked.".into()])
    }
    fn apply_update(&self) -> Result<Vec<String>, String> {
        self.said("apply update".into());
        *self.staged.lock().unwrap() = None;
        Ok(vec!["Version 9.1.0 is installed.".into()])
    }
    fn first_run(&self) -> FirstRun {
        self.first_run.lock().unwrap().clone()
    }
    fn set_up(&self) -> Result<Vec<String>, String> {
        if *self.fail_setup.lock().unwrap() {
            panic!("worker died on set_up");
        }
        self.said("set up".into());
        self.first_run.lock().unwrap().root = true;
        Ok(vec!["Made.".into()])
    }
}

fn books_dir(root: bool, old: bool) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::Builder::new()
        .prefix("wb-gpui-parity-")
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
    (dir, book)
}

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

fn open_window(
    app: &mut TestAppContext,
    launch: Launch,
    owner: Option<Arc<dyn Owner>>,
) -> (Entity<WbApp>, &mut VisualTestContext) {
    app.update(super::bind_keys);
    let (view, cx) = app.add_window_view(move |window, cx| {
        let v = WbApp::new_kept(launch, owner, Arc::new(|| {}), Kept::default(), cx);
        window.focus(v.focus_handle_ref(), cx);
        v
    });
    cx.update(|window, cx| guard_close(&view, window, cx));
    cx.simulate_resize(size(px(1440.0), px(920.0)));
    cx.run_until_parked();
    (view, cx)
}

fn settle(view: &Entity<WbApp>, cx: &mut VisualTestContext, until: impl Fn(&WbApp) -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        view.update(cx, |a, cx| a.pump(cx));
        cx.run_until_parked();
        if view.read_with(cx, |a, _| until(a)) {
            return;
        }
        assert!(Instant::now() < end, "never settled");
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn click(cx: &mut VisualTestContext, sel: &'static str) {
    cx.run_until_parked();
    let b = cx
        .debug_bounds(sel)
        .unwrap_or_else(|| panic!("nothing drawn as `{sel}`"));
    cx.simulate_click(b.center(), Modifiers::none());
    cx.run_until_parked();
}

fn mouse_back_at(cx: &mut VisualTestContext, at: gpui::Point<gpui::Pixels>) {
    let b = MouseButton::Navigate(NavigationDirection::Back);
    cx.simulate_mouse_down(at, b, Modifiers::none());
    cx.simulate_mouse_up(at, b, Modifiers::none());
    cx.run_until_parked();
}

fn mouse_back_sel(cx: &mut VisualTestContext, sel: &'static str) {
    cx.run_until_parked();
    let b = cx
        .debug_bounds(sel)
        .unwrap_or_else(|| panic!("nothing drawn as `{sel}`"));
    mouse_back_at(cx, b.center());
}

fn has_label_containing(cx: &mut VisualTestContext, needle: &str) -> bool {
    cx.simulate_accessibility_activation();
    cx.run_until_parked();
    let Some(json) = cx.update(|w, _| w.debug_a11y_tree_json()) else {
        return false;
    };
    json.contains(needle)
}

#[gpui::test]
fn format_upgrade_asked_at_every_open_with_standing_notice(app: &mut TestAppContext) {
    let (_dir, book) = books_dir(true, true);
    let before: Vec<_> = files(&book)
        .into_iter()
        .filter(|(p, _)| !p.starts_with(book.join("ops")))
        .collect();
    let fake = Arc::new(Fake::default());
    let owner: Arc<dyn Owner> = fake.clone();
    let src = Source {
        data_dir: book.clone(),
        today: None,
    };
    let (view, cx) = open_window(
        app,
        Launch::Start(crate::app::Start::Only(src.clone())),
        Some(owner.clone()),
    );
    settle(&view, cx, |a| a.tab().is_some_and(|t| t.books.is_some()));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();

    assert_eq!(
        view.read_with(cx, |a, _| a.tab().unwrap().owner.dialog.name()),
        "upgrade",
        "asked as they open"
    );
    assert!(cx.debug_bounds("owner-dialog").is_some());
    assert!(cx.debug_bounds("notice-upgrade").is_some());
    assert!(has_label_containing(cx, "Upgrade these books' format?"));
    assert!(has_label_containing(
        cx,
        "These books wait for a format upgrade."
    ));

    // "Not now" closes, leaving notice; asked once per open.
    click(cx, "upgrade-not-now");
    assert_eq!(
        view.read_with(cx, |a, _| a.tab().unwrap().owner.dialog.name()),
        "none"
    );
    assert!(cx.debug_bounds("notice-upgrade").is_some());
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    assert_eq!(
        view.read_with(cx, |a, _| a.tab().unwrap().owner.dialog.name()),
        "none",
        "asked once each open"
    );

    // Notice button and Books menu both reopen it.
    click(cx, "notice-upgrade-open");
    assert_eq!(
        view.read_with(cx, |a, _| a.tab().unwrap().owner.dialog.name()),
        "upgrade"
    );
    click(cx, "upgrade-not-now");
    click(cx, "books-menu");
    click(cx, "owner-upgrade");
    assert_eq!(
        view.read_with(cx, |a, _| a.tab().unwrap().owner.dialog.name()),
        "upgrade"
    );

    // Opened again in a new window: asked again.
    let (view2, cx2) = open_window(
        app,
        Launch::Start(crate::app::Start::Only(src)),
        Some(owner),
    );
    settle(&view2, cx2, |a| a.tab().is_some_and(|t| t.books.is_some()));
    cx2.update(|w, _| w.refresh());
    cx2.run_until_parked();
    assert_eq!(
        view2.read_with(cx2, |a, _| a.tab().unwrap().owner.dialog.name()),
        "upgrade",
        "asked at next open"
    );
    assert!(fake.asked().is_empty(), "declining asked the owner nothing");
    let after: Vec<_> = files(&book)
        .into_iter()
        .filter(|(p, _)| !p.starts_with(book.join("ops")))
        .collect();
    assert_eq!(after, before, "the viewer wrote nothing");
}

#[gpui::test]
fn format_upgrade_passphrase_refusal_enter_and_success(app: &mut TestAppContext) {
    let (_dir, book) = books_dir(true, true);
    let fake = Arc::new(Fake::default());
    let owner: Arc<dyn Owner> = fake.clone();
    let src = Source {
        data_dir: book,
        today: None,
    };
    let (view, cx) = open_window(
        app,
        Launch::Start(crate::app::Start::Only(src)),
        Some(owner),
    );
    settle(&view, cx, |a| a.tab().is_some_and(|t| t.books.is_some()));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();

    // Nothing typed, nothing sent.
    click(cx, "upgrade-go");
    assert!(fake.asked().is_empty());

    // Wrong passphrase: stays in dialog, clears field, shows refusal.
    let pass_field = view.read_with(cx, |a, _| match &a.tab().unwrap().owner.dialog {
        OwnerDialog::Upgrade(f) => f.passphrase.clone(),
        _ => unreachable!(),
    });
    pass_field.update(cx, |f, cx| f.set_text("not the passphrase", cx));
    click(cx, "upgrade-go");
    assert!(
        pass_field.read_with(cx, |f, _| f.is_empty()),
        "passphrase cleared when handed over"
    );
    assert!(
        view.read_with(cx, |a, _| matches!(
            &a.tab().unwrap().owner.dialog,
            OwnerDialog::Upgrade(f) if f.working()
        )),
        "working state shown"
    );
    settle(
        &view,
        cx,
        |a| matches!(&a.tab().unwrap().owner.dialog, OwnerDialog::Upgrade(f) if !f.working()),
    );
    assert_eq!(fake.asked(), vec!["upgrade acme not the passphrase"]);
    let problem = view.read_with(cx, |a, _| match &a.tab().unwrap().owner.dialog {
        OwnerDialog::Upgrade(f) => f.problem.clone(),
        _ => None,
    });
    assert_eq!(
        problem.as_deref(),
        Some("that isn't the owner passphrase: nothing was changed")
    );

    // Correct passphrase submitted via Enter closes dialog and reports result.
    pass_field.update(cx, |f, cx| f.set_text(PASS, cx));
    cx.update(|window, cx| window.focus(&pass_field.focus_handle(cx), cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    settle(&view, cx, |a| {
        a.tab().unwrap().owner.dialog.name() == "none"
    });
    assert_eq!(fake.asked()[1], format!("upgrade acme {PASS}"));
    assert!(cx.debug_bounds("owner-said-0").is_some());
    assert!(has_label_containing(cx, "Format upgrade: Backed up first"));
}

#[gpui::test]
fn format_upgrade_interrupted_job_never_holds_the_window(app: &mut TestAppContext) {
    let (_dir, book) = books_dir(true, true);
    let fake = Arc::new(Fake::default());
    let owner: Arc<dyn Owner> = fake.clone();
    let src = Source {
        data_dir: book,
        today: None,
    };
    let (view, cx) = open_window(
        app,
        Launch::Start(crate::app::Start::Only(src)),
        Some(owner),
    );
    settle(&view, cx, |a| a.tab().is_some_and(|t| t.books.is_some()));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();

    let pass_field = view.read_with(cx, |a, _| match &a.tab().unwrap().owner.dialog {
        OwnerDialog::Upgrade(f) => f.passphrase.clone(),
        _ => unreachable!(),
    });
    pass_field.update(cx, |f, cx| f.set_text(DIES, cx));
    click(cx, "upgrade-go");
    settle(&view, cx, |a| {
        a.holding().is_empty()
            && matches!(&a.tab().unwrap().owner.dialog, OwnerDialog::Upgrade(f) if !f.working())
    });
    let problem = view.read_with(cx, |a, _| match &a.tab().unwrap().owner.dialog {
        OwnerDialog::Upgrade(f) => f.problem.clone(),
        _ => None,
    });
    assert!(
        problem
            .as_deref()
            .is_some_and(|p| p.contains("ended without an answer")),
        "{problem:?}"
    );
    click(cx, "upgrade-not-now");
    assert_eq!(
        view.read_with(cx, |a, _| a.tab().unwrap().owner.dialog.name()),
        "none"
    );
}

#[gpui::test]
fn format_upgrade_never_asked_when_current_or_outside_root(app: &mut TestAppContext) {
    let fake = Arc::new(Fake::default());
    let owner: Arc<dyn Owner> = fake.clone();
    for (root, old) in [(true, false), (false, true), (false, false)] {
        let (_dir, book) = books_dir(root, old);
        let src = Source {
            data_dir: book,
            today: None,
        };
        let (view, cx) = open_window(
            app,
            Launch::Start(crate::app::Start::Only(src)),
            Some(owner.clone()),
        );
        settle(&view, cx, |a| a.tab().is_some_and(|t| t.books.is_some()));
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        assert_eq!(
            view.read_with(cx, |a, _| a.tab().unwrap().owner.dialog.name()),
            "none",
            "root={root} old={old}"
        );
        assert!(cx.debug_bounds("notice-upgrade").is_none());
        if root {
            click(cx, "books-menu");
            assert!(cx.debug_bounds("owner-upgrade").is_none());
        } else {
            assert!(cx.debug_bounds("books-menu").is_none());
        }
    }
}

#[gpui::test]
fn format_upgrade_holds_tab_and_window_and_ignores_back(app: &mut TestAppContext) {
    let (_dir, book) = books_dir(true, true);
    let fake = Arc::new(Fake::default());
    let owner: Arc<dyn Owner> = fake.clone();
    let src = Source {
        data_dir: book,
        today: None,
    };
    let (view, cx) = open_window(
        app,
        Launch::Start(crate::app::Start::Only(src)),
        Some(owner),
    );
    settle(&view, cx, |a| a.tab().is_some_and(|t| t.books.is_some()));
    view.update(cx, |v, cx| v.go(Route::Cash, cx));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();

    let pass_field = view.read_with(cx, |a, _| match &a.tab().unwrap().owner.dialog {
        OwnerDialog::Upgrade(f) => f.passphrase.clone(),
        _ => unreachable!(),
    });
    pass_field.update(cx, |f, cx| f.set_text(HOLDS, cx));
    click(cx, "upgrade-go");
    let end = Instant::now() + Duration::from_secs(20);
    while !fake.held_begun.is_open() {
        assert!(Instant::now() < end, "held upgrade never started");
        std::thread::sleep(Duration::from_millis(10));
    }
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();

    let words = "Upgrading these books' format: wait for it to finish";
    assert_eq!(
        view.read_with(cx, |a, _| a.holding()),
        vec![("Unnamed company".to_string(), words.to_string())]
    );
    // Tab close control is disabled and clicking it does not close the tab.
    assert!(has_label_containing(cx, words));
    click(cx, "tab-close-0");
    assert_eq!(view.read_with(cx, |a, _| a.tabs().len()), 1);
    view.update(cx, |v, cx| v.ask_close(0, cx));
    assert_eq!(view.read_with(cx, |a, _| a.tabs().len()), 1);

    // Mouse Back while in-flight upgrade is open ignores it and does not navigate.
    mouse_back_sel(cx, "owner-dialog");
    assert_eq!(
        view.read_with(cx, |a, _| a.tab().unwrap().owner.dialog.name()),
        "upgrade"
    );
    assert_eq!(
        view.read_with(cx, |a, _| a.route().cloned()),
        Some(Route::Cash)
    );

    // Window close is cancelled with Held dialog.
    assert!(!cx.simulate_close(), "window closed under upgrade");
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    assert!(matches!(
        view.read_with(cx, |a, _| a.dialog().clone()),
        Dialog::Held(_)
    ));
    assert!(has_label_containing(cx, "The books are being changed"));
    assert!(has_label_containing(cx, words));

    // Mouse Back on Held dismisses Held without closing window or navigating.
    mouse_back_sel(cx, "dialog");
    assert_eq!(view.read_with(cx, |a, _| a.dialog().clone()), Dialog::Off);
    assert_eq!(
        view.read_with(cx, |a, _| a.tab().unwrap().owner.dialog.name()),
        "upgrade"
    );
    assert_eq!(
        view.read_with(cx, |a, _| a.route().cloned()),
        Some(Route::Cash)
    );

    // Re-trigger Held, then release the upgrade: Held clears, dialog closes, result shows.
    assert!(!cx.simulate_close());
    fake.held_let_go.open();
    settle(&view, cx, |a| {
        a.holding().is_empty()
            && *a.dialog() == Dialog::Off
            && a.tab().unwrap().owner.dialog.name() == "none"
    });
    assert!(has_label_containing(
        cx,
        "Format upgrade: Upgraded the books"
    ));
    assert!(cx.simulate_close(), "window closes once upgrade finishes");
}

#[gpui::test]
fn mouse_back_never_navigates_behind_any_modal_across_widths(app: &mut TestAppContext) {
    let (_dir, book) = books_dir(true, true);
    let fake = Arc::new(Fake::default());
    *fake.roster.lock().unwrap() = Some(Roster {
        assistants: vec![crate::owner::Assistant {
            book: "acme".into(),
            token: "agent".into(),
            client_name: Some("claude-code".into()),
            client_version: None,
            model: None,
            connected_at: "2026-03-18T11:59:00Z".into(),
            running: 0,
            last: None,
        }],
        tokens: vec![crate::owner::TokenRow {
            id: "tok-acme".into(),
            book: "acme".into(),
            name: "agent".into(),
            scopes: vec!["books:read".into()],
            created: "2026-03-01T00:00:00Z".into(),
        }],
        web_pending: Vec::new(),
        web_approvals: Vec::new(),
    });
    let owner: Arc<dyn Owner> = fake.clone();
    let src = Source {
        data_dir: book.clone(),
        today: None,
    };
    let (view, cx) = open_window(
        app,
        Launch::Start(crate::app::Start::Only(src)),
        Some(owner),
    );
    settle(&view, cx, |a| a.tab().is_some_and(|t| t.books.is_some()));

    // Wait for roster so assistant warnings & web prompts are live.
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        cx.executor().advance_clock(Duration::from_millis(600));
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        view.update(cx, |v, cx| v.pump(cx));
        if view.read_with(cx, |v, _| v.assistant_word(0).is_some()) {
            break;
        }
        assert!(Instant::now() < end, "roster never settled");
        std::thread::sleep(Duration::from_millis(10));
    }

    // Dismiss initial upgrade dialog, navigate to Cash so Overview is in back history.
    click(cx, "upgrade-not-now");
    view.update(cx, |v, cx| v.go(Route::Cash, cx));
    cx.run_until_parked();
    assert_eq!(
        view.read_with(cx, |v, _| v.route().cloned()),
        Some(Route::Cash)
    );

    let assert_still_cash = |cx: &mut VisualTestContext, what: &str| {
        assert_eq!(
            view.read_with(cx, |v, _| v.route().cloned()),
            Some(Route::Cash),
            "mouse Back navigated behind {what}"
        );
    };

    // 1. Search palette (both card and scrim).
    cx.simulate_keystrokes("ctrl-k");
    cx.run_until_parked();
    assert!(cx.debug_bounds("palette").is_some());
    mouse_back_sel(cx, "palette");
    assert!(
        cx.debug_bounds("palette").is_none(),
        "palette did not close"
    );
    assert_still_cash(cx, "palette");

    cx.simulate_keystrokes("ctrl-k");
    cx.run_until_parked();
    let scrim = cx.debug_bounds("palette-scrim").unwrap();
    mouse_back_at(
        cx,
        gpui::point(scrim.left() + px(4.0), scrim.bottom() - px(4.0)),
    );
    assert!(cx.debug_bounds("palette").is_none());
    assert_still_cash(cx, "palette-scrim");

    // 2. Scheme picker (both card and scrim).
    click(cx, "scheme-picker");
    assert!(cx.debug_bounds("scheme-menu").is_some());
    mouse_back_sel(cx, "scheme-menu");
    assert!(
        cx.debug_bounds("scheme-menu").is_none(),
        "scheme-menu did not close"
    );
    assert_still_cash(cx, "scheme-menu");

    click(cx, "scheme-picker");
    let scrim = cx.debug_bounds("scheme-scrim").unwrap();
    mouse_back_at(
        cx,
        gpui::point(scrim.right() - px(4.0), scrim.top() + px(4.0)),
    );
    assert!(cx.debug_bounds("scheme-menu").is_none());
    assert_still_cash(cx, "scheme-scrim");

    // 3. Menus: Books, Export, "+" Companies.
    for (btn, name) in [
        ("books-menu", "books-menu"),
        ("export-menu", "export-menu"),
        ("open-company", "open-company"),
    ] {
        click(cx, btn);
        assert!(cx.debug_bounds("menu-popover").is_some(), "{name}");
        mouse_back_sel(cx, "menu-popover");
        assert!(cx.debug_bounds("menu-popover").is_none());
        assert_still_cash(cx, name);
    }

    // 4. Every owner dialog closes safely (including idle Upgrade).
    for (item, name) in [
        ("owner-new-books", "new-books"),
        ("owner-backups", "backups"),
        ("owner-restore", "restore"),
        ("owner-upgrade", "upgrade"),
    ] {
        click(cx, "books-menu");
        click(cx, item);
        assert_eq!(
            view.read_with(cx, |v, _| v.tab().unwrap().owner.dialog.name()),
            name
        );
        mouse_back_sel(cx, "owner-dialog");
        assert_eq!(
            view.read_with(cx, |v, _| v.tab().unwrap().owner.dialog.name()),
            "none"
        );
        assert_still_cash(cx, name);
    }

    // 5. Tab close warning cancels.
    view.update(cx, |v, cx| v.ask_close(0, cx));
    cx.run_until_parked();
    assert!(matches!(
        view.read_with(cx, |v, _| v.dialog().clone()),
        Dialog::WarnTab(..)
    ));
    mouse_back_sel(cx, "dialog");
    assert_eq!(view.read_with(cx, |v, _| v.dialog().clone()), Dialog::Off);
    assert_eq!(view.read_with(cx, |v, _| v.tabs().len()), 1);
    assert_still_cash(cx, "WarnTab");

    // 6. Window close warning cancels (at narrow 360x400 width too).
    cx.simulate_resize(size(px(360.0), px(400.0)));
    assert!(!cx.simulate_close());
    cx.run_until_parked();
    assert!(matches!(
        view.read_with(cx, |v, _| v.dialog().clone()),
        Dialog::WarnWindow(_)
    ));
    let d = cx.debug_bounds("dialog").unwrap();
    assert!(d.origin.x >= px(0.0) && d.right() <= px(360.0), "{d:?}");
    mouse_back_sel(cx, "dialog");
    assert_eq!(view.read_with(cx, |v, _| v.dialog().clone()), Dialog::Off);
    assert_still_cash(cx, "WarnWindow");
    cx.simulate_resize(size(px(1440.0), px(920.0)));
    cx.run_until_parked();

    // 7. Web prompt blocks without answering.
    fake.roster
        .lock()
        .unwrap()
        .as_mut()
        .unwrap()
        .web_pending
        .push(WebRequest {
            id: "req-1".into(),
            book: "acme".into(),
            client_name: "Claude".into(),
            known_host: true,
            code: "1234".into(),
            redirect: "https://claude.ai/cb".into(),
            redirect_host: "claude.ai".into(),
            from: "203.0.113.1".into(),
            wants_post: false,
            expires_in_secs: 60,
        });
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        cx.executor().advance_clock(Duration::from_millis(600));
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        view.update(cx, |v, cx| v.pump(cx));
        if cx.debug_bounds("web-prompt").is_some() {
            break;
        }
        assert!(Instant::now() < end, "web-prompt never appeared");
        std::thread::sleep(Duration::from_millis(10));
    }
    let calls_before = fake.asked().len();
    mouse_back_sel(cx, "web-prompt");
    assert!(
        cx.debug_bounds("web-prompt").is_some(),
        "web-prompt must stay up"
    );
    assert_eq!(
        fake.asked().len(),
        calls_before,
        "web-prompt must not answer"
    );
    assert_still_cash(cx, "web-prompt");

    let scrim = cx.debug_bounds("web-prompt-scrim").unwrap();
    mouse_back_at(
        cx,
        gpui::point(scrim.left() + px(4.0), scrim.top() + px(4.0)),
    );
    assert!(cx.debug_bounds("web-prompt").is_some());
    assert_eq!(fake.asked().len(), calls_before);
    assert_still_cash(cx, "web-prompt-scrim");

    // Keyboard Alt+Left also blocked behind modal.
    cx.simulate_keystrokes("alt-left");
    cx.run_until_parked();
    assert_still_cash(cx, "alt-left behind web-prompt");

    // Clear web prompt and confirm normal Back now works.
    fake.roster
        .lock()
        .unwrap()
        .as_mut()
        .unwrap()
        .web_pending
        .clear();
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        cx.executor().advance_clock(Duration::from_millis(600));
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        view.update(cx, |v, cx| v.pump(cx));
        if cx.debug_bounds("web-prompt").is_none() {
            break;
        }
        assert!(Instant::now() < end, "web-prompt never cleared");
        std::thread::sleep(Duration::from_millis(10));
    }
    mouse_back_sel(cx, "crumb");
    assert_eq!(
        view.read_with(cx, |v, _| v.route().cloned()),
        Some(Route::Overview)
    );

    // 8. Closing and Report dialogs block mouse Back without closing window or navigating.
    view.update(cx, |v, cx| v.go(Route::Cash, cx));
    cx.run_until_parked();
    let stop_begun = Arc::new(Latch::new());
    let stop_let_go = Arc::new(Latch::new());
    *fake.stop_latch.lock().unwrap() = Some((stop_begun.clone(), stop_let_go.clone()));
    *fake.stop_report.lock().unwrap() = Some("acme: incomplete backup".into());
    // First close warns of connected assistant; confirm close to enter Dialog::Closing.
    assert!(!cx.simulate_close());
    click(cx, "dialog-close");
    let end = Instant::now() + Duration::from_secs(20);
    while !stop_begun.is_open() {
        assert!(Instant::now() < end, "serve_stop never started");
        std::thread::sleep(Duration::from_millis(10));
    }
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    assert_eq!(
        view.read_with(cx, |v, _| v.dialog().clone()),
        Dialog::Closing
    );
    mouse_back_sel(cx, "dialog");
    assert_eq!(
        view.read_with(cx, |v, _| v.dialog().clone()),
        Dialog::Closing
    );
    assert_still_cash(cx, "Dialog::Closing");

    stop_let_go.open();
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        cx.executor().advance_clock(Duration::from_millis(150));
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        if matches!(
            view.read_with(cx, |v, _| v.dialog().clone()),
            Dialog::Report(_)
        ) {
            break;
        }
        assert!(Instant::now() < end, "Dialog::Report never appeared");
        std::thread::sleep(Duration::from_millis(10));
    }
    mouse_back_sel(cx, "dialog");
    assert!(matches!(
        view.read_with(cx, |v, _| v.dialog().clone()),
        Dialog::Report(_)
    ));
    assert_eq!(view.read_with(cx, |v, _| v.tabs().len()), 1);
    assert_still_cash(cx, "Dialog::Report");
}

#[gpui::test]
fn owner_backups_restore_updates_and_welcome_parity(app: &mut TestAppContext) {
    let (_dir, book) = books_dir(true, false);
    let fake = Arc::new(Fake::default());
    *fake.backup_state.lock().unwrap() = Ok(BackupState {
        lines: vec!["Backed up to /media/disk.".into()],
        folder: Some("/media/disk".into()),
        sealed: true,
        ahead: true,
    });
    *fake.newer.lock().unwrap() = Some(NewerVersion {
        version: "9.2.0".into(),
        page: "https://example.test/download".into(),
    });
    let owner: Arc<dyn Owner> = fake.clone();
    let src = Source {
        data_dir: book,
        today: None,
    };
    let (view, cx) = open_window(
        app,
        Launch::Start(crate::app::Start::Only(src)),
        Some(owner.clone()),
    );
    settle(&view, cx, |a| a.tab().is_some_and(|t| t.books.is_some()));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();

    // Newer version standing notice appears when no update is staged.
    assert!(cx.debug_bounds("notice-newer").is_some());
    assert!(cx.debug_bounds("notice-download").is_some());

    // Check for updates stages 9.1.0, which takes precedence over newer_version.
    click(cx, "books-menu");
    click(cx, "owner-check-updates");
    settle(&view, cx, |a| {
        a.holding().is_empty() && a.tab().unwrap().owner.done.is_some()
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    assert!(cx.debug_bounds("notice-update").is_some());
    assert!(cx.debug_bounds("notice-newer").is_none());
    click(cx, "notice-update-now");
    settle(&view, cx, |a| {
        a.holding().is_empty() && a.tab().unwrap().owner.done.is_some()
    });
    assert!(fake.asked().contains(&"apply update".to_string()));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    assert!(cx.debug_bounds("notice-update").is_none());

    // Backups: ahead -> new backup set; sealed -> passphrase off.
    click(cx, "books-menu");
    click(cx, "owner-backups");
    settle(
        &view,
        cx,
        |a| matches!(&a.tab().unwrap().owner.dialog, OwnerDialog::Backups(f) if f.state.is_some()),
    );
    click(cx, "backups-new-set");
    settle(&view, cx, |a| a.holding().is_empty());
    assert!(fake.asked().contains(&"new backup set acme".to_string()));

    click(cx, "books-menu");
    click(cx, "owner-backups");
    settle(
        &view,
        cx,
        |a| matches!(&a.tab().unwrap().owner.dialog, OwnerDialog::Backups(f) if f.state.is_some()),
    );
    click(cx, "backups-passphrase-off");
    settle(&view, cx, |a| a.holding().is_empty());
    assert!(
        fake.asked()
            .contains(&"set up acme None 0 true".to_string())
    );

    // Save backup file directly.
    view.update(cx, |v, cx| {
        super::owner_dialogs::save_backup_to(v, PathBuf::from("/tmp/acme.wbbackup"), cx);
    });
    settle(&view, cx, |a| !a.tab().unwrap().owner.busy());
    assert!(
        fake.asked()
            .contains(&"save backup acme /tmp/acme.wbbackup".to_string())
    );

    // Restore: edit while planning is in flight drops the stale plan; replace toggle works.
    let begun = Arc::new(Latch::new());
    let let_go = Arc::new(Latch::new());
    *fake.restore_latch.lock().unwrap() = Some((begun.clone(), let_go.clone()));
    click(cx, "books-menu");
    click(cx, "owner-restore");
    let source_field = view.read_with(cx, |a, _| match &a.tab().unwrap().owner.dialog {
        OwnerDialog::Restore(f) => f.source.clone(),
        _ => unreachable!(),
    });
    source_field.update(cx, |f, cx| f.set_text("/media/old", cx));
    click(cx, "restore-check");
    let end = Instant::now() + Duration::from_secs(20);
    while !begun.is_open() {
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(10));
    }
    // Editing while check is in flight drops planning so stale result never sticks.
    source_field.update(cx, |f, cx| f.set_text("/media/new", cx));
    cx.run_until_parked();
    let_go.open();
    *fake.restore_latch.lock().unwrap() = None;
    settle(
        &view,
        cx,
        |a| matches!(&a.tab().unwrap().owner.dialog, OwnerDialog::Restore(f) if f.plan.is_none()),
    );
    assert!(cx.debug_bounds("restore-do").is_none());

    click(cx, "restore-replace");
    click(cx, "restore-check");
    settle(
        &view,
        cx,
        |a| matches!(&a.tab().unwrap().owner.dialog, OwnerDialog::Restore(f) if f.plan.is_some()),
    );
    click(cx, "restore-do");
    settle(&view, cx, |a| a.holding().is_empty());
    assert!(
        fake.asked()
            .contains(&"restore /media/new acme true 7".to_string())
    );

    // Welcome: skipping completed steps, "Not now", worker disconnect recovery, 360x400 fit.
    *fake.first_run.lock().unwrap() = FirstRun {
        root: false,
        books: vec![],
        passphrase_set: false,
    };
    let (wview, wcx) = open_window(
        app,
        Launch::FirstRun {
            root: None,
            today: None,
            state: FirstRun {
                root: false,
                books: vec![],
                passphrase_set: false,
            },
        },
        Some(owner),
    );
    wcx.simulate_resize(size(px(360.0), px(400.0)));
    wcx.run_until_parked();
    let wb = wcx.debug_bounds("welcome").unwrap();
    assert!(wb.origin.x >= px(0.0) && wb.right() <= px(360.0), "{wb:?}");
    wcx.simulate_resize(size(px(1440.0), px(920.0)));
    wcx.run_until_parked();
    *fake.fail_setup.lock().unwrap() = true;
    click(wcx, "welcome-set-up");
    settle(&wview, wcx, |a| !a.welcome().unwrap().busy());
    assert!(
        wview.read_with(wcx, |a, _| matches!(
            &a.welcome().unwrap().said,
            Some(Err(e)) if e.contains("ended without an answer")
        )),
        "panicked welcome worker must wake and report"
    );
    *fake.fail_setup.lock().unwrap() = false;
    click(wcx, "welcome-set-up");
    settle(&wview, wcx, |a| !a.welcome().unwrap().busy());
    assert_eq!(wview.read_with(wcx, |a, _| a.welcome().unwrap().now()), 2);
    click(wcx, "welcome-passphrase-later");
    assert_eq!(wview.read_with(wcx, |a, _| a.welcome().unwrap().now()), 3);
}
