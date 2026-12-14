//! The first-run page (welcome.rs, plan P11b): with no books yet, the viewer
//! sets up the private folder, asks for the owner passphrase, makes the first
//! books, connects an agent and opens the books, each through the owner and
//! none needing a terminal.

use ledger_core::Currency;
use ledger_gui::owner::{Agent, FirstRun, Owner, RestorePlan};
use ledger_gui::welcome::current_step;
use ledger_store::root::{BookId, Root};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// An owner over a real data root in a scratch folder, that records what it
/// was asked (the first run's steps), and refuses what it should.
struct Fake {
    home: PathBuf,
    root: PathBuf,
    asked: Mutex<Vec<String>>,
}

impl Fake {
    fn new(home: PathBuf, root: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            home,
            root,
            asked: Mutex::new(Vec::new()),
        })
    }

    fn said(&self, what: String) {
        self.asked.lock().unwrap().push(what);
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

impl Owner for Fake {
    fn new_books(&self, id: &str, currency: &str) -> Result<String, String> {
        self.said(format!("new {id} {currency}"));
        let root = Root::find(Some(&self.root)).map_err(|e| e.to_string())?;
        let id = BookId::parse(id).map_err(|e| e.to_string())?;
        root.create_book(&id, Currency::new(currency).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        Ok(format!("Made new books \"{id}\" ({currency})."))
    }
    fn back_up_now(&self, _: &str) -> Result<Vec<String>, String> {
        Err("not here".into())
    }
    fn plan_restore(
        &self,
        _: &str,
        _: Option<String>,
        _: bool,
        _: Option<ledger_gui::owner::Secret>,
    ) -> Result<RestorePlan, String> {
        Err("not here".into())
    }
    fn restore(&self, _: &RestorePlan) -> Result<Vec<String>, String> {
        Err("not here".into())
    }
    fn connect(&self, agent: Agent, book: &str) -> Result<Vec<String>, String> {
        self.said(format!("connect {agent:?} {book}"));
        match agent {
            Agent::Claude => Ok(vec!["Claude Code reaches the books.".into()]),
            Agent::Codex => Err("Codex isn't installed here".into()),
        }
    }
    fn upgrade_format(&self, _: &str, _: &str) -> Result<Vec<String>, String> {
        Err("not here".into())
    }
    fn first_run(&self) -> FirstRun {
        let Ok(found) = Root::find(Some(&self.root)) else {
            return FirstRun::default();
        };
        FirstRun {
            root: true,
            books: found
                .list_books()
                .unwrap()
                .iter()
                .map(|b| b.as_str().to_string())
                .collect(),
            passphrase_set: ledger_store::passphrase::is_set(&found.auth_dir().unwrap()).unwrap(),
        }
    }
    fn set_up(&self) -> Result<Vec<String>, String> {
        self.said("set up".into());
        Root::setup(&self.home, Some(&self.root), None).map_err(|e| e.to_string())?;
        Ok(vec!["Made the books' private folder.".into()])
    }
    fn set_passphrase(&self, new: &str) -> Result<(), String> {
        self.said(format!("passphrase of {} characters", new.chars().count()));
        let found = Root::find(Some(&self.root)).map_err(|e| e.to_string())?;
        ledger_store::passphrase::set(&found.auth_dir().unwrap(), new, None)
            .map_err(|e| e.to_string())
    }
    fn hold(&self, book: &str) {
        self.said(format!("hold {book}"));
    }
}

fn scratch() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::Builder::new()
        .prefix("wb-gui-welcome-")
        .tempdir()
        .unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let root = dir.path().join("data");
    (dir, home, root)
}

#[test]
fn fake_owner_advances_first_run_state_and_steps() {
    let (_dir, home, root) = scratch();
    let f = Fake::new(home, root);
    assert_eq!(current_step(&f.first_run(), false, false, false), 1);
    f.set_up().unwrap();
    assert_eq!(current_step(&f.first_run(), false, false, false), 2);
    assert_eq!(current_step(&f.first_run(), true, false, false), 3);
    f.set_passphrase("a long enough phrase").unwrap();
    assert_eq!(current_step(&f.first_run(), false, false, false), 3);
    f.new_books("acme", "USD").unwrap();
    assert_eq!(current_step(&f.first_run(), false, false, false), 4);
    assert!(f.connect(Agent::Codex, "acme").is_err());
    assert!(f.connect(Agent::Claude, "acme").is_ok());
    assert_eq!(current_step(&f.first_run(), false, true, false), 5);
    assert_eq!(
        f.asked(),
        [
            "set up",
            "passphrase of 20 characters",
            "new acme USD",
            "connect Codex acme",
            "connect Claude acme",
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
fn open_welcome(
    cx: &mut gpui::TestAppContext,
    root: PathBuf,
    state: FirstRun,
    fake: Arc<Fake>,
) -> (
    gpui::Entity<ledger_gui::ui::WbApp>,
    &mut gpui::VisualTestContext,
) {
    use gpui::{px, size};
    use ledger_gui::ui::Launch;
    let owner: Arc<dyn Owner> = fake;
    gpui_owner::open_launch(
        cx,
        Launch::FirstRun {
            root: Some(root),
            today: chrono::NaiveDate::from_ymd_opt(2026, 10, 15),
            state,
        },
        Some(owner),
        size(px(1000.0), px(1100.0)),
    )
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn first_run_onboards_with_no_terminal(cx: &mut gpui::TestAppContext) {
    let (_dir, home, root) = scratch();
    let f = Fake::new(home, root.clone());
    let (view, cx) = open_welcome(cx, root, FirstRun::default(), f.clone());
    gpui_support::require_bounds(cx, "welcome");

    // 1. The private folder: set up from the page.
    gpui_support::click(cx, "welcome-set-up");
    gpui_owner::pump_until(&view, cx, "the folder is made", |app| {
        app.welcome().is_some_and(|w| !w.busy() && w.state.root)
    });
    assert_eq!(
        gpui_support::a11y_tree(cx)
            .by_element_id("welcome-step-1")
            .and_then(|n| n.label.as_deref()),
        Some("Step 1: A private place for your books (done)")
    );
    gpui_support::require_bounds(cx, "welcome-said");

    // 2. The passphrase: two masked fields, handed to the owner, gone from the page.
    let (pass, again) = view.read_with(cx, |app, _| {
        let w = app.welcome().unwrap();
        (w.pass.clone(), w.again.clone())
    });
    assert!(pass.read_with(cx, |p, _| p.is_masked()));
    assert!(again.read_with(cx, |p, _| p.is_masked()));
    pass.update(cx, |p, cx| p.set_text("a long enough phrase", cx));
    again.update(cx, |p, cx| p.set_text("a long enough phrase", cx));
    gpui_support::click(cx, "welcome-set-passphrase");
    gpui_owner::pump_until(&view, cx, "the passphrase is set", |app| {
        app.welcome()
            .is_some_and(|w| !w.busy() && w.state.passphrase_set)
    });
    assert!(pass.read_with(cx, |p, _| p.is_empty()));
    assert!(again.read_with(cx, |p, _| p.is_empty()));

    // 3. The first books.
    let id = view.read_with(cx, |app, _| app.welcome().unwrap().id.clone());
    id.update(cx, |p, cx| p.set_text("acme", cx));
    gpui_support::click(cx, "welcome-make-books");
    gpui_owner::pump_until(&view, cx, "the books are made", |app| {
        app.welcome()
            .is_some_and(|w| !w.busy() && w.state.books == ["acme"])
    });

    // 4. An agent: Claude Code connects; Codex isn't installed, and says so.
    gpui_support::click(cx, "welcome-connect-codex");
    gpui_owner::pump_until(&view, cx, "Codex is refused", |app| {
        app.welcome().is_some_and(|w| !w.busy())
    });
    view.read_with(cx, |app, _| {
        let w = app.welcome().unwrap();
        assert_eq!(
            w.said.as_ref(),
            Some(&Err("Codex isn't installed here".to_string()))
        );
    });
    assert_eq!(
        gpui_support::a11y_tree(cx)
            .by_element_id("welcome-step-4")
            .and_then(|n| n.label.as_deref()),
        Some("Step 4: An assistant to keep them")
    );

    gpui_support::click(cx, "welcome-connect-claude");
    gpui_owner::pump_until(&view, cx, "Claude Code is connected", |app| {
        app.welcome().is_some_and(|w| !w.busy())
    });
    view.read_with(cx, |app, _| {
        let w = app.welcome().unwrap();
        assert_eq!(
            w.said.as_ref(),
            Some(&Ok(vec!["Claude Code reaches the books.".to_string()]))
        );
    });
    assert_eq!(
        gpui_support::a11y_tree(cx)
            .by_element_id("welcome-step-4")
            .and_then(|n| n.label.as_deref()),
        Some("Step 4: An assistant to keep them (done)")
    );

    // 5. Open the books: the viewer shows them.
    gpui_support::click(cx, "welcome-open");
    gpui_owner::pump_until(&view, cx, "the books are shown", |app| {
        app.welcome().is_none() && app.tab().is_some_and(|t| t.books.is_some())
    });
    assert!(gpui_support::a11y_tree(cx).has_label_containing("Needs attention"));

    // What the owner was asked, in order, and nothing else.
    assert_eq!(
        f.asked(),
        [
            "set up",
            "passphrase of 20 characters",
            "new acme USD",
            "hold acme",
            "connect Codex acme",
            "connect Claude acme",
        ]
    );
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn first_run_starts_at_the_first_step_missing_and_asks_nothing_done_again(
    cx: &mut gpui::TestAppContext,
) {
    let (_dir, home, root) = scratch();
    let f = Fake::new(home, root.clone());
    // Done at a terminal already: the folder and the passphrase.
    f.set_up().unwrap();
    f.set_passphrase("a long enough phrase").unwrap();
    f.asked.lock().unwrap().clear();
    let state = f.first_run();
    assert_eq!(
        state,
        FirstRun {
            root: true,
            books: vec![],
            passphrase_set: true
        }
    );
    let (view, cx) = open_welcome(cx, root, state, f.clone());
    // No folder or passphrase to ask for; the books are.
    assert!(gpui_support::bounds(cx, "welcome-set-up").is_none());
    assert!(gpui_support::bounds(cx, "welcome-set-passphrase").is_none());
    gpui_support::require_bounds(cx, "welcome-make-books");
    assert_eq!(view.read_with(cx, |app, _| app.welcome().unwrap().now()), 3);
    assert!(f.asked().is_empty());
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn a_passphrase_too_short_or_not_repeated_is_not_sent_and_can_wait(cx: &mut gpui::TestAppContext) {
    let (_dir, home, root) = scratch();
    let f = Fake::new(home, root.clone());
    f.set_up().unwrap();
    f.asked.lock().unwrap().clear();
    let (view, cx) = open_welcome(cx, root, f.first_run(), f.clone());
    let (pass, again) = view.read_with(cx, |app, _| {
        let w = app.welcome().unwrap();
        (w.pass.clone(), w.again.clone())
    });
    pass.update(cx, |p, cx| p.set_text("short", cx));
    cx.run_until_parked();
    gpui_support::require_bounds(cx, "welcome-pass-short");
    assert!(gpui_support::bounds(cx, "welcome-pass-differ").is_none());
    assert_eq!(
        gpui_support::a11y_tree(cx)
            .by_element_id("welcome-set-passphrase")
            .and_then(|n| n.label.as_deref()),
        Some("Set passphrase (not available)")
    );
    // Too short: the button does nothing.
    gpui_support::click(cx, "welcome-set-passphrase");
    assert!(f.asked().is_empty());

    // Mismatched repeat: also not sent.
    pass.update(cx, |p, cx| p.set_text("a long enough phrase", cx));
    again.update(cx, |p, cx| p.set_text("different phrase", cx));
    cx.run_until_parked();
    gpui_support::require_bounds(cx, "welcome-pass-differ");
    gpui_support::click(cx, "welcome-set-passphrase");
    assert!(f.asked().is_empty());

    // Not now: the books are asked for next, and nothing was sent.
    gpui_support::click(cx, "welcome-passphrase-later");
    gpui_support::require_bounds(cx, "welcome-make-books");
    assert_eq!(view.read_with(cx, |app, _| app.welcome().unwrap().now()), 3);
    assert!(f.asked().is_empty());
    assert!(!f.first_run().passphrase_set);
}
