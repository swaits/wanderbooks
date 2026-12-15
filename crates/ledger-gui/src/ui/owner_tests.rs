//! Headless tests of the GPUI Books menu, its dialogs and the first run,
//! over a fake Owner and synthetic books in a temp data root: never the
//! live books.

use super::app::{Launch, WbApp};
use super::owner_dialogs::OwnerDialog;
use crate::data::Source;
use crate::owner::{Agent, BackupState, FirstRun, Owner, RestorePlan, Secret};
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, px, size};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Default)]
struct Fake {
    asked: Mutex<Vec<String>>,
    state: Mutex<FirstRun>,
    allow_new_books: Mutex<()>,
}

impl Fake {
    fn said(&self, w: String) {
        self.asked.lock().unwrap().push(w);
    }
    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

impl Owner for Fake {
    fn new_books(&self, id: &str, cur: &str) -> Result<String, String> {
        let _guard = self.allow_new_books.lock().unwrap();
        self.said(format!("new {id} {cur}"));
        self.state.lock().unwrap().books.push(id.into());
        Ok(format!("Made \"{id}\"."))
    }
    fn back_up_now(&self, book: &str) -> Result<Vec<String>, String> {
        self.said(format!("back up {book}"));
        Err("the backup folder isn't there".into())
    }
    fn backup_state(&self, book: &str) -> Result<BackupState, String> {
        self.said(format!("state {book}"));
        Ok(BackupState {
            lines: vec!["Not backed up yet.".into()],
            folder: None,
            sealed: false,
            ahead: false,
        })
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
        Ok(vec!["Chosen.".into()])
    }
    fn plan_restore(
        &self,
        source: &str,
        id: Option<String>,
        replace: bool,
        pass: Option<Secret>,
    ) -> Result<RestorePlan, String> {
        self.said(format!("plan {source} {id:?} {replace} {}", pass.is_some()));
        Ok(RestorePlan {
            source: source.into(),
            passphrase: pass,
            id: id.unwrap_or_else(|| "acme".into()),
            replace,
            head: (7, "ab".into()),
            lines: vec!["NOT THE NEWEST BACKUP: older.".into()],
        })
    }
    fn restore(&self, plan: &RestorePlan) -> Result<Vec<String>, String> {
        self.said(format!(
            "restore {} {} {} {}",
            plan.source,
            plan.id,
            plan.head.0,
            plan.passphrase.is_some()
        ));
        Ok(vec!["Restored.".into()])
    }
    fn connect(&self, agent: Agent, book: &str) -> Result<Vec<String>, String> {
        self.said(format!("connect {agent:?} {book}"));
        Ok(vec!["Connected.".into()])
    }
    fn upgrade_format(&self, book: &str, pass: &str) -> Result<Vec<String>, String> {
        self.said(format!("upgrade {book} {}", pass.len()));
        Err("wrong passphrase".into())
    }
    fn check_for_updates(&self) -> Result<Vec<String>, String> {
        self.said("check updates".into());
        Ok(vec!["Up to date.".into()])
    }
    fn first_run(&self) -> FirstRun {
        self.state.lock().unwrap().clone()
    }
    fn set_up(&self) -> Result<Vec<String>, String> {
        self.said("set up root".into());
        self.state.lock().unwrap().root = true;
        Ok(vec!["Made.".into()])
    }
    fn set_passphrase(&self, new: &str) -> Result<(), String> {
        self.said(format!("passphrase {}", new.len()));
        self.state.lock().unwrap().passphrase_set = true;
        Ok(())
    }
}

/// A data root in a temp folder with the books `acme` (and `beta`).
fn root() -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::Builder::new()
        .prefix("wb-gpui-owner-")
        .tempdir()
        .unwrap();
    std::fs::write(dir.path().join(ledger_store::root::MARKER_FILE), b"").unwrap();
    for id in ["acme", "beta"] {
        let b = dir.path().join("books").join(id);
        std::fs::create_dir_all(&b).unwrap();
        drop(ledger_store::Store::create(&b, ledger_core::Currency::USD).unwrap());
    }
    // The root is private, as `wanderbooks setup` makes it.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for d in [dir.path().to_path_buf(), dir.path().join("books")] {
            std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
    }
    let p = dir.path().to_path_buf();
    (dir, p)
}

// The worker can release the window between pumps. Books stays disabled
// until the UI also consumes its answer.
pub(super) fn owner_job_finished(app: &WbApp) -> bool {
    app.holding().is_empty() && app.tab().is_some_and(|t| t.owner.done.is_some())
}

fn settle(view: &Entity<WbApp>, cx: &mut VisualTestContext, until: impl Fn(&WbApp) -> bool) {
    for _ in 0..200 {
        cx.run_until_parked();
        view.update(cx, |a, cx| a.pump(cx));
        cx.run_until_parked();
        if view.read_with(cx, |a, _| until(a)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("never settled");
}

fn click(cx: &mut VisualTestContext, sel: &'static str) {
    cx.run_until_parked();
    let b = cx
        .debug_bounds(sel)
        .unwrap_or_else(|| panic!("nothing drawn as `{sel}`"));
    cx.simulate_click(b.center(), Modifiers::none());
    cx.run_until_parked();
}

fn dialog_name(view: &Entity<WbApp>, cx: &mut VisualTestContext) -> &'static str {
    view.read_with(cx, |a, _| a.tab().map_or("none", |t| t.owner.dialog.name()))
}

#[gpui::test]
fn the_books_menu_hands_each_action_to_the_owner(cx: &mut TestAppContext) {
    let (_dir, root) = root();
    let fake = Arc::new(Fake::default());
    let owner: Arc<dyn Owner> = fake.clone();
    let src = Source {
        data_dir: root.join("books").join("acme"),
        today: None,
    };
    let (view, cx) = cx.add_window_view(move |_, cx| {
        WbApp::new_with(
            Launch::Start(crate::app::Start::Only(src)),
            Some(owner),
            Arc::new(|| {}),
            cx,
        )
    });
    cx.simulate_resize(size(px(1440.0), px(920.0)));
    settle(&view, cx, |a| a.tab().is_some_and(|t| t.books.is_some()));

    // Closing a layer with the side button must leave history intact.
    use crate::nav::Route;
    view.update(cx, |v, cx| v.go(Route::Cash, cx));
    let back = |cx: &mut VisualTestContext, selector: &'static str| {
        let at = cx.debug_bounds(selector).unwrap().center();
        let button = gpui::MouseButton::Navigate(gpui::NavigationDirection::Back);
        cx.simulate_mouse_down(at, button, Modifiers::none());
        cx.simulate_mouse_up(at, button, Modifiers::none());
        cx.run_until_parked();
        assert!(
            cx.debug_bounds(selector).is_none(),
            "{selector} stayed open"
        );
        assert_eq!(
            view.read_with(cx, |v, _| v.route().cloned()),
            Some(Route::Cash)
        );
    };
    click(cx, "books-menu");
    back(cx, "menu-popover");
    for action in ["owner-new-books", "owner-restore", "owner-backups"] {
        click(cx, "books-menu");
        click(cx, action);
        back(cx, "owner-dialog");
        assert_eq!(dialog_name(&view, cx), "none");
    }
    view.update(cx, |v, cx| v.back(cx));
    assert_eq!(
        view.read_with(cx, |v, _| v.route().cloned()),
        Some(Route::Overview)
    );

    // Back up now: a read, its refusal said in words.
    click(cx, "books-menu");
    assert!(cx.debug_bounds("menu-popover").is_some());
    click(cx, "owner-back-up-now");
    settle(&view, cx, owner_job_finished);
    assert!(fake.asked().contains(&"back up acme".to_string()));
    assert!(cx.debug_bounds("owner-said-0").is_some());

    // New books: typed, made as a job that holds the tab and the window.
    click(cx, "books-menu");
    click(cx, "owner-new-books");
    assert_eq!(dialog_name(&view, cx), "new-books");
    let id = view.read_with(cx, |a, _| match &a.tab().unwrap().owner.dialog {
        OwnerDialog::NewBooks(f) => f.id.clone(),
        _ => unreachable!(),
    });
    id.update(cx, |f, cx| f.set_text("gamma", cx));
    // Keep the worker alive until the disabled menu has been exercised.
    let making = fake.allow_new_books.lock().unwrap();
    click(cx, "new-books-make");
    assert_eq!(dialog_name(&view, cx), "none");
    assert!(
        !view.read_with(cx, |a, _| a.holding()).is_empty(),
        "a change holds the window"
    );
    // The menu is off while it runs: a click starts nothing.
    click(cx, "books-menu");
    assert!(cx.debug_bounds("menu-popover").is_none());
    drop(making);
    settle(&view, cx, owner_job_finished);
    assert!(fake.asked().contains(&"new gamma USD".to_string()));

    // Restore: checked, then done only as checked; an edit drops the plan.
    click(cx, "books-menu");
    click(cx, "owner-restore");
    let (source, pass) = view.read_with(cx, |a, _| match &a.tab().unwrap().owner.dialog {
        OwnerDialog::Restore(f) => (f.source.clone(), f.passphrase.clone()),
        _ => unreachable!(),
    });
    source.update(cx, |f, cx| f.set_text("/media/backup", cx));
    pass.update(cx, |f, cx| f.set_text("sealed passphrase", cx));
    click(cx, "restore-check");
    settle(
        &view,
        cx,
        |a| matches!(&a.tab().unwrap().owner.dialog, OwnerDialog::Restore(f) if f.plan.is_some()),
    );
    assert!(
        pass.read_with(cx, |f, _| f.is_empty()),
        "the passphrase left the field for the check"
    );
    source.update(cx, |f, cx| f.set_text("/media/other", cx));
    cx.run_until_parked();
    assert!(matches!(
        view.read_with(cx, |a, _| a.tab().unwrap().owner.dialog.name()),
        "restore"
    ));
    assert!(
        cx.debug_bounds("restore-do").is_none(),
        "an edit drops the plan"
    );
    click(cx, "restore-check");
    settle(
        &view,
        cx,
        |a| matches!(&a.tab().unwrap().owner.dialog, OwnerDialog::Restore(f) if f.plan.is_some()),
    );
    click(cx, "restore-do");
    settle(&view, cx, owner_job_finished);
    assert!(
        fake.asked()
            .contains(&"restore /media/other acme 7 false".to_string()),
        "{:?}",
        fake.asked()
    );

    // Backups: a passphrase is sent only at 12+ characters, typed twice.
    click(cx, "books-menu");
    click(cx, "owner-backups");
    settle(
        &view,
        cx,
        |a| matches!(&a.tab().unwrap().owner.dialog, OwnerDialog::Backups(f) if f.state.is_some()),
    );
    click(cx, "backups-protect");
    let (p1, p2) = view.read_with(cx, |a, _| match &a.tab().unwrap().owner.dialog {
        OwnerDialog::Backups(f) => (f.pass.clone(), f.again.clone()),
        _ => unreachable!(),
    });
    p1.update(cx, |f, cx| f.set_text("short", cx));
    p2.update(cx, |f, cx| f.set_text("short", cx));
    click(cx, "backups-save");
    assert_eq!(dialog_name(&view, cx), "backups", "too short: not sent");
    p1.update(cx, |f, cx| f.set_text("twelve chars!", cx));
    p2.update(cx, |f, cx| f.set_text("twelve chars?", cx));
    click(cx, "backups-save");
    assert_eq!(dialog_name(&view, cx), "backups", "not the same: not sent");
    p2.update(cx, |f, cx| f.set_text("twelve chars!", cx));
    click(cx, "backups-save");
    settle(&view, cx, owner_job_finished);
    assert!(
        fake.asked()
            .contains(&"set up acme None 13 false".to_string()),
        "{:?}",
        fake.asked()
    );
    assert!(p1.read_with(cx, |f, _| f.is_empty()) && p2.read_with(cx, |f, _| f.is_empty()));

    // Check for updates.
    click(cx, "books-menu");
    click(cx, "owner-check-updates");
    settle(&view, cx, owner_job_finished);
    assert!(fake.asked().contains(&"check updates".to_string()));

    // The "+" lists the root's company not open, and opens it.
    click(cx, "open-company");
    assert_eq!(
        view.read_with(cx, |a, _| a.menu_open().clone()),
        super::menu::Open::Companies(vec!["beta".into()])
    );
    click(cx, "open-company-0");
    assert_eq!(view.read_with(cx, |a, _| a.tabs().len()), 2);

    // Mobile width: the rail still offers the Books menu.
    cx.simulate_resize(size(px(360.0), px(400.0)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("books-menu").is_some());
}

#[gpui::test]
fn first_run_onboards_with_no_terminal(cx: &mut TestAppContext) {
    let (_dir, root) = root();
    let fake = Arc::new(Fake::default());
    let owner: Arc<dyn Owner> = fake.clone();
    let r = root.clone();
    let (view, cx) = cx.add_window_view(move |_, cx| {
        WbApp::new_with(
            Launch::FirstRun {
                root: Some(r),
                today: None,
                state: FirstRun::default(),
            },
            Some(owner),
            Arc::new(|| {}),
            cx,
        )
    });
    cx.simulate_resize(size(px(1440.0), px(920.0)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("welcome").is_some());
    let now = |view: &Entity<WbApp>, cx: &mut VisualTestContext| {
        view.read_with(cx, |a, _| a.welcome().unwrap().now())
    };
    assert_eq!(now(&view, cx), 1);
    click(cx, "welcome-set-up");
    settle(&view, cx, |a| !a.welcome().unwrap().busy());
    assert_eq!(now(&view, cx), 2);

    let (p1, p2) = view.read_with(cx, |a, _| {
        (
            a.welcome().unwrap().pass.clone(),
            a.welcome().unwrap().again.clone(),
        )
    });
    p1.update(cx, |f, cx| f.set_text("short", cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("welcome-pass-short").is_some());
    click(cx, "welcome-set-passphrase");
    assert!(
        !fake.asked().iter().any(|a| a.starts_with("passphrase")),
        "a short one is not sent"
    );
    p1.update(cx, |f, cx| f.set_text("a good long passphrase", cx));
    p2.update(cx, |f, cx| f.set_text("a good long passphrase!", cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("welcome-pass-differ").is_some());
    p2.update(cx, |f, cx| f.set_text("a good long passphrase", cx));
    click(cx, "welcome-set-passphrase");
    settle(&view, cx, |a| !a.welcome().unwrap().busy());
    assert!(fake.asked().contains(&"passphrase 22".to_string()));
    assert!(p1.read_with(cx, |f, _| f.is_empty()) && p2.read_with(cx, |f, _| f.is_empty()));
    assert_eq!(now(&view, cx), 3);

    let id = view.read_with(cx, |a, _| a.welcome().unwrap().id.clone());
    id.update(cx, |f, cx| f.set_text("acme", cx));
    click(cx, "welcome-make-books");
    settle(&view, cx, |a| !a.welcome().unwrap().busy());
    assert_eq!(now(&view, cx), 4);
    click(cx, "welcome-connect-claude");
    settle(&view, cx, |a| !a.welcome().unwrap().busy());
    assert!(fake.asked().contains(&"connect Claude acme".to_string()));
    assert_eq!(now(&view, cx), 5);
    click(cx, "welcome-open");
    assert_eq!(
        view.read_with(cx, |a, _| a.tabs().len()),
        1,
        "{:?}",
        view.read_with(cx, |a, _| a.welcome().map(|w| w.said.clone()))
    );
    assert!(view.read_with(cx, |a, _| a.welcome().is_none()));
}
