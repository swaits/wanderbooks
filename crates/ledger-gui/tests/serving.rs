//! The window and the books server it runs (serving.rs, app.rs;
//! plan/p15-app-and-relay.md 3.1; WB-app-2, WB-app-4): a tab is a company
//! open in the server, and closing the window closes the server in view.
//!
//! ```text
//! GOAL: the server is started with the companies the window restored;
//!       a tab opened or closed opens or closes that company in it; what
//!       fails is said in words; closing the window closes the server and
//!       says so while it waits, and the wait is the owner's bounded one.
//! SOURCE: plan/p15-app-and-relay.md 3.1 (a tab is a company open in the
//!         server; the app closes it by closing its input; the close
//!         dialog shows the wait), D-77, D-78, WB-app-2, WB-app-4.
//! INVARIANTS:
//!   1. The server starts once, with the restored companies, and none of
//!      them is asked to open again.
//!   2. A tab opened is `serve_open`, a tab closed is `serve_close`, for
//!      that company, in the order the tabs were opened and closed.
//!   3. A start that failed is a notice, and nothing is asked of the
//!      server after it.
//!   4. A close that wasn't whole, a company that wouldn't open, and a
//!      server that exited on its own are notices, in words.
//!   5. Asked to close, the window stays up saying it is closing the books
//!      until the owner's close has returned; the owner is asked to close
//!      once, however many times it is asked.
//!   6. A window with no owner that hosts a server asks nothing of any.
//!   7. A start that failed is tried again by the next tab that opens, or
//!      by the person (`retry`); one still going is said to be starting.
//!   8. A company wanted at the start that the server did not open is a
//!      notice, and its tab asks again when it opens.
//!   9. A close that says something was not whole keeps the window up,
//!      showing it, until the person closes anyway.
//! ```

#[cfg(feature = "gpui-tests")]
use ledger_core::Currency;
#[cfg(feature = "gpui-tests")]
use ledger_gui::data::Source;
use ledger_gui::owner::{Agent, Owner, RestorePlan};
use ledger_gui::serving::Serving;
#[cfg(feature = "gpui-tests")]
use ledger_store::root::{BookId, Root};
use std::collections::HashMap;
#[cfg(feature = "gpui-tests")]
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A data root of its own, with companies made in it.
#[cfg(feature = "gpui-tests")]
struct World {
    _dir: tempfile::TempDir,
    root: PathBuf,
}

#[cfg(feature = "gpui-tests")]
impl World {
    fn new(ids: &[&str]) -> World {
        let dir = tempfile::Builder::new()
            .prefix("wb-gui-serving-")
            .tempdir()
            .unwrap();
        let home = dir.path().join("home");
        std::fs::create_dir_all(&home).unwrap();
        let root = dir.path().join("root");
        Root::setup(&home, Some(&root), None).unwrap();
        let found = Root::find(Some(&root)).unwrap();
        for id in ids {
            drop(
                found
                    .create_book(&BookId::parse(id).unwrap(), Currency::USD)
                    .unwrap(),
            );
        }
        World { _dir: dir, root }
    }

    #[cfg(feature = "gpui-tests")]
    fn source(&self, id: &str) -> Source {
        Source {
            data_dir: self.root.join("books").join(id),
            today: None,
        }
    }

    /// The kept preferences that restore these companies as tabs.
    #[cfg(feature = "gpui-tests")]
    fn kept(&self, open: &[&str]) -> ledger_gui::ui::lifecycle::Kept {
        ledger_gui::ui::lifecycle::Kept::in_memory([(
            ledger_gui::app::open_key(&self.root),
            open.join(","),
        )])
    }

    #[cfg(feature = "gpui-tests")]
    fn start<'a>(
        &self,
        cx: &'a mut gpui::TestAppContext,
        open: &[&str],
        owner: &Arc<Fake>,
    ) -> (
        gpui::Entity<ledger_gui::ui::WbApp>,
        &'a mut gpui::VisualTestContext,
    ) {
        use gpui::{px, size};
        use ledger_gui::Start;
        use ledger_gui::ui::Launch;
        let kept = self.kept(open);
        let owner: Arc<dyn Owner> = owner.clone();
        gpui_owner::open_kept(
            cx,
            Launch::Start(Start::Restore {
                root: self.root.clone(),
                fallback: self.source(open.first().copied().unwrap_or("alpha")),
            }),
            Some(owner),
            kept,
            size(px(1000.0), px(700.0)),
        )
    }
}

/// An owner that hosts a server of its own, recording what it is asked.
#[derive(Default)]
struct Fake {
    /// What was asked, in order: "start alpha,beta", "open gamma", "close
    /// beta", "stop".
    log: Mutex<Vec<String>>,
    /// What starting says, if not well.
    start_says: Mutex<Option<String>>,
    /// What closing each company says, if not plainly well.
    close_says: Mutex<HashMap<String, Result<Option<String>, String>>>,
    /// What opening each company says, if not well.
    open_says: Mutex<HashMap<String, String>>,
    /// How long the close of the server takes, and what it says after.
    stop_takes: Mutex<Duration>,
    stop_says: Mutex<Option<String>>,
    /// Why the server is gone, once it is.
    exited: Mutex<Option<String>>,
    /// How long starting takes.
    start_takes: Mutex<Duration>,
    /// The wanted companies the server did not open, and why.
    not_open_says: Mutex<Vec<(String, String)>>,
}

impl Fake {
    fn new() -> Arc<Fake> {
        Arc::new(Fake::default())
    }

    fn said(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }

    fn note(&self, what: String) {
        self.log.lock().unwrap().push(what);
    }
}

impl Owner for Fake {
    fn serves(&self) -> bool {
        true
    }
    fn serve_start(&self, open: &[String]) -> Result<(), String> {
        self.note(format!("start {}", open.join(",")));
        std::thread::sleep(*self.start_takes.lock().unwrap());
        match self.start_says.lock().unwrap().clone() {
            Some(why) => Err(why),
            None => Ok(()),
        }
    }
    fn serve_not_open(&self, _wanted: &[String]) -> Vec<(String, String)> {
        std::mem::take(&mut *self.not_open_says.lock().unwrap())
    }
    fn serve_open(&self, book: &str) -> Result<Option<String>, String> {
        self.note(format!("open {book}"));
        match self.open_says.lock().unwrap().remove(book) {
            Some(why) => Err(why),
            None => Ok(None),
        }
    }
    fn serve_close(&self, book: &str) -> Result<Option<String>, String> {
        self.note(format!("close {book}"));
        self.close_says
            .lock()
            .unwrap()
            .remove(book)
            .unwrap_or(Ok(None))
    }
    fn serve_stop(&self) -> Result<Option<String>, String> {
        self.note("stop".into());
        std::thread::sleep(*self.stop_takes.lock().unwrap());
        Ok(self.stop_says.lock().unwrap().clone())
    }
    fn serve_exited(&self) -> Option<String> {
        self.exited.lock().unwrap().clone()
    }
    fn new_books(&self, _: &str, _: &str) -> Result<String, String> {
        Err("not here".into())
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
    fn connect(&self, _: Agent, _: &str) -> Result<Vec<String>, String> {
        Err("not here".into())
    }
    fn upgrade_format(&self, _: &str, _: &str) -> Result<Vec<String>, String> {
        Err("not here".into())
    }
}

/// Wait until `ok` holds (the requests run on threads of their own).
fn until(what: &str, mut ok: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(30);
    while !ok() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// How long to wait for something that must NOT happen.
#[cfg(feature = "gpui-tests")]
fn a_while() {
    std::thread::sleep(Duration::from_millis(300));
}

#[cfg(feature = "gpui-tests")]
#[path = "support/gpui_owner.rs"]
mod gpui_owner;
#[cfg(feature = "gpui-tests")]
#[path = "support/gpui.rs"]
mod gpui_support;

#[cfg(feature = "gpui-tests")]
fn tab_of(app: &ledger_gui::ui::WbApp, id: &str) -> usize {
    app.tabs()
        .iter()
        .position(|t| ledger_gui::owner::book_id_of_dir(&t.source.data_dir).as_deref() == Some(id))
        .unwrap_or_else(|| panic!("no tab for {id}"))
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn the_companies_the_window_restores_are_the_servers_to_open(cx: &mut gpui::TestAppContext) {
    let w = World::new(&["alpha", "beta", "gamma"]);
    let owner = Fake::new();
    let (view, cx) = w.start(cx, &["alpha", "beta"], &owner);
    until("the server started", || !owner.said().is_empty());
    a_while();
    // Started once, with exactly the restored companies open; neither is
    // asked to open again.
    assert_eq!(owner.said(), vec!["start alpha,beta".to_string()]);
    assert_eq!(view.read_with(cx, |app, _| app.tabs().len()), 2);
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn a_tab_opening_asks_the_server_to_open_that_company(cx: &mut gpui::TestAppContext) {
    let w = World::new(&["alpha", "gamma"]);
    let owner = Fake::new();
    let (view, cx) = w.start(cx, &["alpha"], &owner);
    view.update(cx, |app, cx| {
        app.open(w.source("gamma"), cx);
    });
    until("gamma asked", || {
        owner.said().contains(&"open gamma".to_string())
    });
    assert_eq!(owner.said()[0], "start alpha");
    assert!(view.read_with(cx, |app, _| app.serving().wants("gamma")));
    // A company already open shows its tab and asks nothing more.
    view.update(cx, |app, cx| {
        app.open(w.source("gamma"), cx);
    });
    a_while();
    assert_eq!(
        owner.said().iter().filter(|s| *s == "open gamma").count(),
        1
    );
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn a_tab_closing_asks_the_server_to_close_that_company(cx: &mut gpui::TestAppContext) {
    let w = World::new(&["alpha", "beta"]);
    let owner = Fake::new();
    let (view, cx) = w.start(cx, &["alpha", "beta"], &owner);
    view.update(cx, |app, cx| {
        let beta = tab_of(app, "beta");
        app.close(beta, cx);
    });
    until("beta closed", || {
        owner.said().contains(&"close beta".to_string())
    });
    view.read_with(cx, |app, _| {
        assert!(!app.serving().wants("beta"));
        assert!(app.serving().wants("alpha"), "the other stays open");
    });
    // Closed and opened again: a close, then an open, in that order.
    view.update(cx, |app, cx| {
        app.open(w.source("beta"), cx);
    });
    until("beta opened again", || {
        owner.said().contains(&"open beta".to_string())
    });
    let said = owner.said();
    let close = said.iter().position(|s| s == "close beta").unwrap();
    let open = said.iter().position(|s| s == "open beta").unwrap();
    assert!(close < open, "{said:?}");
    assert!(
        !said.contains(&"close alpha".to_string()),
        "closing one tab closes no other: {said:?}"
    );
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn a_close_that_was_not_whole_is_said_to_the_person(cx: &mut gpui::TestAppContext) {
    let w = World::new(&["alpha", "beta"]);
    let owner = Fake::new();
    owner.close_says.lock().unwrap().insert(
        "beta".into(),
        Ok(Some(
            "beta is closed to your assistants, but its last backup wasn't whole: the backup folder is gone."
                .into(),
        )),
    );
    owner.close_says.lock().unwrap().insert(
        "alpha".into(),
        Err("the books server isn't answering".into()),
    );
    let (view, cx) = w.start(cx, &["alpha", "beta"], &owner);
    view.update(cx, |app, cx| {
        let beta = tab_of(app, "beta");
        app.close(beta, cx);
    });
    gpui_owner::pump_until(&view, cx, "a notice about beta", |app| {
        app.server_notices()
            .iter()
            .any(|n| n.contains("wasn't whole"))
    });
    // A refused close is said too, naming the company.
    view.update(cx, |app, cx| {
        let alpha = tab_of(app, "alpha");
        app.close(alpha, cx);
    });
    gpui_owner::pump_until(&view, cx, "a notice about alpha", |app| {
        app.server_notices()
            .iter()
            .any(|n| n.contains("alpha could not be closed") && n.contains("isn't answering"))
    });
    // A company that would not open for assistants is said too, and asked
    // for again the next time its tab opens.
    owner.open_says.lock().unwrap().insert(
        "beta".into(),
        "beta couldn't be opened for your assistants: x".into(),
    );
    view.update(cx, |app, cx| {
        app.open(w.source("beta"), cx);
    });
    gpui_owner::pump_until(&view, cx, "a notice about the open", |app| {
        app.server_notices()
            .iter()
            .any(|n| n.contains("couldn't be opened"))
    });
    gpui_owner::pump_until(&view, cx, "beta no longer wanted", |app| {
        !app.serving().wants("beta")
    });
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn a_refused_start_is_said_and_nothing_is_asked_of_the_server(cx: &mut gpui::TestAppContext) {
    let w = World::new(&["alpha", "gamma"]);
    let owner = Fake::new();
    *owner.start_says.lock().unwrap() = Some("Another program has these books open".into());
    let (view, cx) = w.start(cx, &["alpha"], &owner);
    gpui_owner::pump_until(&view, cx, "the refusal is said", |app| {
        app.server_notices()
            .iter()
            .any(|n| n.contains("Another program has these books open"))
    });
    view.update(cx, |app, cx| {
        app.open(w.source("gamma"), cx);
        let alpha = tab_of(app, "alpha");
        app.close(alpha, cx);
    });
    a_while();
    // The next tab is a new try at the start (INVARIANT 7), which fails
    // the same way; no company is asked to open or close in a server that
    // isn't there.
    assert_eq!(
        owner.said(),
        vec!["start alpha".to_string(), "start alpha,gamma".to_string()]
    );
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn a_server_that_exits_on_its_own_is_said_once(cx: &mut gpui::TestAppContext) {
    let w = World::new(&["alpha"]);
    let owner = Fake::new();
    let (view, cx) = w.start(cx, &["alpha"], &owner);
    until("started", || !owner.said().is_empty());
    gpui_owner::pump_until(&view, cx, "server up", |app| app.serving().is_up());
    assert!(view.read_with(cx, |app, _| app.server_notices().is_empty()));
    *owner.exited.lock().unwrap() = Some("the books server stopped (exit status: 1)".into());
    gpui_owner::pump_until(&view, cx, "exit notice", |app| {
        !app.server_notices().is_empty()
    });
    view.read_with(cx, |app, _| {
        let said = app.server_notices();
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(
            said[0].contains("exit status: 1") && said[0].contains("can't reach your companies"),
            "{said:?}"
        );
    });
    // Subsequent pumps/frames must not repeat the notice.
    view.update(cx, |app, cx| {
        app.pump(cx);
        let _ = app.drive_connections(false, cx);
    });
    cx.run_until_parked();
    assert_eq!(
        view.read_with(cx, |app, _| app.server_notices().len()),
        1,
        "said once, not every frame"
    );
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn closing_the_window_stops_the_server_and_waits_for_it(cx: &mut gpui::TestAppContext) {
    use ledger_gui::ui::lifecycle::Dialog;

    let w = World::new(&["alpha"]);
    let owner = Fake::new();
    *owner.stop_takes.lock().unwrap() = Duration::from_millis(600);
    let (view, cx) = w.start(cx, &["alpha"], &owner);
    gpui_owner::wait_books(&view, cx);

    // The window is asked to close.
    assert!(!cx.simulate_close());
    gpui_owner::pump_until(&view, cx, "the close began", |app| {
        app.serving().is_closing()
    });
    assert_eq!(
        view.read_with(cx, |app, _| app.dialog().clone()),
        Dialog::Closing
    );
    assert!(gpui_support::a11y_tree(cx).has_label_containing("Closing your books"));
    assert!(!view.read_with(cx, |app, _| app.serving().is_closed()));

    // Asked again meanwhile: the owner is still asked once.
    assert!(!cx.simulate_close());
    cx.run_until_parked();

    let end = Instant::now() + Duration::from_secs(20);
    loop {
        cx.executor().advance_clock(Duration::from_millis(150));
        cx.run_until_parked();
        view.update(cx, |app, cx| app.pump(cx));
        if view.read_with(cx, |app, _| {
            app.serving().is_closed() && app.tabs().is_empty()
        }) {
            break;
        }
        assert!(Instant::now() < end, "never: the close is done");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        view.read_with(cx, |app, _| app.dialog().clone()),
        Dialog::Off
    );
    assert_eq!(
        owner.said().iter().filter(|s| *s == "stop").count(),
        1,
        "{:?}",
        owner.said()
    );
}

#[test]
fn a_server_that_will_not_exit_is_left_closing_and_the_window_closes() {
    let owner = Fake::new();
    *owner.stop_says.lock().unwrap() = Some("The books are still closing in the background".into());
    let serving = Serving::start(Some(owner.clone() as Arc<dyn Owner>), vec!["alpha".into()]);
    until("started", || !owner.said().is_empty());
    serving.begin_stop();
    until("the close returned", || serving.is_closed());
    // The wait ended with the owner's word; the person is told what is
    // left (the close's report, which the window shows, `close_report`).
    let report = serving.close_report();
    assert!(
        report.iter().any(|n| n.contains("still closing")),
        "{report:?}"
    );
    drop(serving);
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn a_window_with_no_server_asks_nothing_of_any(cx: &mut gpui::TestAppContext) {
    use gpui::{px, size};
    use ledger_gui::Start;
    use ledger_gui::ui::Launch;

    let w = World::new(&["alpha", "gamma"]);
    // An owner that does not host a server: the default.
    struct Plain;
    impl Owner for Plain {
        fn new_books(&self, _: &str, _: &str) -> Result<String, String> {
            Err("not here".into())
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
        fn connect(&self, _: Agent, _: &str) -> Result<Vec<String>, String> {
            Err("not here".into())
        }
        fn upgrade_format(&self, _: &str, _: &str) -> Result<Vec<String>, String> {
            Err("not here".into())
        }
    }
    let launch = || {
        Launch::Start(Start::Restore {
            root: w.root.clone(),
            fallback: w.source("alpha"),
        })
    };
    let (view, cx) = gpui_owner::open_kept(
        cx,
        launch(),
        Some(Arc::new(Plain)),
        w.kept(&["alpha"]),
        size(px(1000.0), px(700.0)),
    );
    view.update(cx, |app, cx| {
        assert!(!app.serving().is_on());
        app.open(w.source("gamma"), cx);
        app.close(0, cx);
        app.pump(cx);
        assert!(app.server_notices().is_empty());
        assert!(app.serving().is_closed(), "nothing to close");
    });

    // And no owner at all.
    let (view2, cx2) = gpui_owner::open_kept(
        &mut cx.cx,
        launch(),
        None,
        w.kept(&["alpha"]),
        size(px(1000.0), px(700.0)),
    );
    assert!(!view2.read_with(cx2, |app, _| app.serving().is_on()));
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn a_failed_start_is_tried_again_when_the_next_tab_opens(cx: &mut gpui::TestAppContext) {
    let w = World::new(&["alpha", "gamma"]);
    let owner = Fake::new();
    *owner.start_says.lock().unwrap() = Some("Another program has these books open".into());
    let (view, cx) = w.start(cx, &["alpha"], &owner);
    gpui_owner::pump_until(&view, cx, "the refusal is said", |app| {
        app.server_notices()
            .iter()
            .any(|n| n.contains("Another program has these books open"))
    });
    gpui_owner::pump_until(&view, cx, "the start is over", |app| {
        !app.serving().is_starting()
    });
    assert!(
        view.read_with(cx, |app, _| app.serving().is_down()),
        "the window offers to try again"
    );
    // Whatever held the books has let go: the next tab is the next try.
    *owner.start_says.lock().unwrap() = None;
    view.update(cx, |app, cx| {
        app.open(w.source("gamma"), cx);
    });
    until("started again", || owner.said().len() == 2);
    gpui_owner::pump_until(&view, cx, "up", |app| !app.serving().is_starting());
    a_while();
    // The new start has every company wanted, so none is asked for twice.
    assert_eq!(
        owner.said(),
        vec!["start alpha".to_string(), "start alpha,gamma".to_string()]
    );
    assert!(!view.read_with(cx, |app, _| app.serving().is_down()));
    // And it is up: a tab closing is asked of the server now.
    view.update(cx, |app, cx| {
        let gamma = tab_of(app, "gamma");
        app.close(gamma, cx);
    });
    until("gamma closed", || {
        owner.said().contains(&"close gamma".to_string())
    });
}

#[test]
fn the_person_can_try_a_failed_start_again() {
    let owner = Fake::new();
    *owner.start_says.lock().unwrap() = Some("the books server stopped (exit status: 1)".into());
    let serving = Serving::start(Some(owner.clone() as Arc<dyn Owner>), vec!["alpha".into()]);
    until("down", || serving.is_down());
    assert!(serving.retry(), "asked again, it starts again");
    until("settled", || !serving.is_starting());
    assert!(serving.is_down(), "failed again: it can be tried again");
    *owner.start_says.lock().unwrap() = None;
    assert!(serving.retry());
    until("up", || !serving.is_starting() && !serving.is_down());
    assert!(!serving.retry(), "a server that is up is not started again");
    assert_eq!(
        owner
            .said()
            .iter()
            .filter(|s| s.starts_with("start"))
            .count(),
        3
    );
    let notices = serving.take_notices();
    assert_eq!(notices.len(), 2, "each failure said once: {notices:?}");
}

#[test]
fn a_server_still_starting_is_said_to_be_starting() {
    let owner = Fake::new();
    *owner.start_takes.lock().unwrap() = Duration::from_millis(600);
    let serving = Serving::start(Some(owner.clone() as Arc<dyn Owner>), vec!["alpha".into()]);
    assert!(serving.is_starting());
    assert!(!serving.is_down(), "waited for, not given up on");
    until("up", || !serving.is_starting());
    assert!(!serving.is_down());
    assert!(serving.take_notices().is_empty());
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn a_company_that_did_not_open_at_the_start_is_said_and_asked_for_again(
    cx: &mut gpui::TestAppContext,
) {
    let w = World::new(&["alpha", "beta"]);
    let owner = Fake::new();
    *owner.not_open_says.lock().unwrap() = vec![(
        "beta".into(),
        "beta couldn't be opened for your assistants: a damaged line.".into(),
    )];
    // The tabs are opened (and wanted) before the server says ready.
    *owner.start_takes.lock().unwrap() = Duration::from_millis(300);
    let (view, cx) = w.start(cx, &["alpha", "beta"], &owner);
    gpui_owner::pump_until(&view, cx, "the failed open is said", |app| {
        app.server_notices()
            .iter()
            .any(|n| n.contains("a damaged line"))
    });
    view.read_with(cx, |app, _| {
        assert!(!app.serving().wants("beta"), "not open in the server");
        assert!(app.serving().wants("alpha"));
    });
    // Its tab closed and opened again asks the server again.
    view.update(cx, |app, cx| {
        let beta = tab_of(app, "beta");
        app.close(beta, cx);
    });
    a_while();
    assert!(
        !owner.said().contains(&"close beta".to_string()),
        "nothing to close: it was never open: {:?}",
        owner.said()
    );
    view.update(cx, |app, cx| {
        app.open(w.source("beta"), cx);
    });
    until("beta asked for", || {
        owner.said().contains(&"open beta".to_string())
    });
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn a_close_that_was_not_whole_keeps_the_window_up_until_the_person_closes_anyway(
    cx: &mut gpui::TestAppContext,
) {
    use ledger_gui::ui::lifecycle::Dialog;

    let w = World::new(&["alpha"]);
    let owner = Fake::new();
    *owner.stop_says.lock().unwrap() = Some(
        "alpha is closed to your assistants, but its last backup wasn't whole: the folder is gone\nThe books server ended badly (exit status: 1)."
            .into(),
    );
    let (view, cx) = w.start(cx, &["alpha"], &owner);
    gpui_owner::wait_books(&view, cx);

    assert!(!cx.simulate_close());
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        cx.executor().advance_clock(Duration::from_millis(150));
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        view.update(cx, |app, cx| app.pump(cx));
        if view.read_with(cx, |app, _| {
            app.serving().is_closed() && matches!(app.dialog(), Dialog::Report(_))
        }) {
            break;
        }
        assert!(Instant::now() < end, "never: the close is done");
        std::thread::sleep(Duration::from_millis(10));
    }

    // The close is over, and the window says what was not whole.
    let tree = gpui_support::a11y_tree(cx);
    assert!(tree.has_label("Your books did not close cleanly"));
    assert_eq!(
        tree.by_element_id("dialog-close")
            .and_then(|n| n.label.as_deref()),
        Some("Close anyway")
    );
    view.read_with(cx, |app, _| match app.dialog() {
        Dialog::Report(report) => {
            assert_eq!(report.len(), 2);
            assert!(
                report
                    .iter()
                    .any(|l| l.contains("last backup wasn't whole"))
            );
            assert!(report.iter().any(|l| l.contains("ended badly")));
        }
        other => panic!("expected Dialog::Report, got {other:?}"),
    });

    // Asked to close again, it is not "close anyway": still up, still said.
    assert!(!cx.simulate_close());
    cx.run_until_parked();
    assert!(gpui_support::a11y_tree(cx).has_label("Your books did not close cleanly"));
    assert_eq!(
        view.read_with(cx, |app, _| app.serving().close_report().len()),
        2
    );

    // The "Close anyway" button closes it.
    gpui_support::click(cx, "dialog-close");
    assert!(view.read_with(cx, |app, _| app.serving().close_report().is_empty()));
    assert!(view.read_with(cx, |app, _| app.tabs().is_empty()));
    assert_eq!(
        owner.said().iter().filter(|s| *s == "stop").count(),
        1,
        "the owner closed the server once: {:?}",
        owner.said()
    );
}
