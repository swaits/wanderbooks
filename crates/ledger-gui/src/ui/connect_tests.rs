//! Assistants in the GPUI viewer, offscreen: a fake books server (an
//! in-memory roster, every answer this file's), demo books in a temp root.
//! Never the network, a real server, a real agent or the live books.

use super::app::{Launch, WbApp};
use super::lifecycle::Kept;
use super::lifecycle_tests::{Fake, click, root_with, source, until, window};
use crate::connections::Link;
use crate::nav::{ReportKind, Route};
use crate::owner::{Assistant, LastCall, Owner, Roster, TokenRow, WebRequest};
use gpui::{Entity, MouseButton, NavigationDirection, TestAppContext, VisualTestContext, px, size};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// Claude Code connected to each of `books` on a key "agent" of its own.
pub(super) fn roster_of(books: &[&str]) -> Roster {
    Roster {
        assistants: books
            .iter()
            .map(|b| Assistant {
                book: b.to_string(),
                token: "agent".into(),
                client_name: Some("claude-code".into()),
                client_version: Some("2.1".into()),
                model: None,
                connected_at: "2026-03-18T11:59:00Z".into(),
                running: 0,
                last: Some(LastCall {
                    tool: "books.post_entry".into(),
                    outcome: "ok".into(),
                    at: "2026-03-18T11:59:50Z".into(),
                }),
            })
            .collect(),
        tokens: books
            .iter()
            .map(|b| TokenRow {
                id: format!("tok-{b}"),
                book: b.to_string(),
                name: "agent".into(),
                scopes: vec!["books:read".into(), "books:write".into()],
                created: "2026-03-01T00:00:00Z".into(),
            })
            .collect(),
        ..Roster::default()
    }
}

fn asking(id: &str, book: &str, secs: u64) -> WebRequest {
    WebRequest {
        id: id.into(),
        book: book.into(),
        client_name: "Claude".into(),
        known_host: false,
        code: format!("C-{id}"),
        redirect: "https://claude.ai/cb".into(),
        redirect_host: "claude.ai".into(),
        from: "203.0.113.7".into(),
        wants_post: false,
        expires_in_secs: secs,
    }
}

fn noon() -> chrono::DateTime<chrono::Utc> {
    "2026-03-18T12:00:00Z".parse().unwrap()
}

/// Poll through the app's own path until every tab's state is known.
pub(super) fn known(view: &Entity<WbApp>, cx: &mut VisualTestContext) {
    until(cx, "the server's answer", |cx| {
        cx.executor().advance_clock(Duration::from_millis(600));
        view.update(cx, |v, cx| {
            v.set_now(noon());
            v.pump(cx);
            (0..v.tabs().len())
                .all(|i| v.status_of(i).link != Link::Unknown && v.tabs()[i].books.is_some())
        })
    });
}

/// Wait until the fake's roster reached the window again.
fn settle(view: &Entity<WbApp>, cx: &mut VisualTestContext, ok: impl Fn(&WbApp) -> bool) {
    until(cx, "the window caught up", |cx| {
        cx.executor().advance_clock(Duration::from_millis(600));
        view.update(cx, |v, cx| {
            v.pump(cx);
            let _ = v.drive_connections(false, cx);
            ok(v)
        })
    });
}

fn start<'a>(
    app: &'a mut TestAppContext,
    dir: &std::path::Path,
    ids: &[&str],
    owner: Arc<Fake>,
) -> (Entity<WbApp>, &'a mut VisualTestContext) {
    let root = root_with(dir, ids);
    let kept = Kept::in_memory([(crate::app::open_key(&root), ids.join(","))]);
    let launch = Launch::Start(crate::app::Start::Restore {
        root: root.clone(),
        fallback: source(&root, ids[0]),
    });
    let o: Arc<dyn Owner> = owner;
    window(app, launch, Some(o), kept)
}

fn drawn(cx: &mut VisualTestContext, sel: &'static str) -> bool {
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    cx.debug_bounds(sel).is_some()
}

fn route(view: &Entity<WbApp>, cx: &mut VisualTestContext) -> Route {
    view.read_with(cx, |v, _| v.route().cloned().unwrap())
}

fn mouse_back(cx: &mut VisualTestContext, at: gpui::Point<gpui::Pixels>) {
    cx.simulate_mouse_down(
        at,
        MouseButton::Navigate(NavigationDirection::Back),
        gpui::Modifiers::none(),
    );
    cx.run_until_parked();
}

fn clipboard(cx: &mut VisualTestContext) -> Option<String> {
    cx.read_from_clipboard().and_then(|c| c.text())
}

/// Let the app's own timer run a few times, with real time for threads.
fn ticks(cx: &mut VisualTestContext, n: usize) {
    for _ in 0..n {
        std::thread::sleep(Duration::from_millis(10));
        cx.executor().advance_clock(Duration::from_millis(600));
        cx.run_until_parked();
    }
}

#[gpui::test]
fn ask_your_assistant_copies_one_ready_sentence_from_every_page_that_has_it(
    app: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    // A key, nobody on it: none connected, and no first-run jump.
    let mut roster = roster_of(&["acme"]);
    roster.assistants.clear();
    let owner = Fake::serving(roster);
    let (view, cx) = start(app, dir.path(), &["acme"], owner.clone());
    known(&view, cx);
    let company = view.read_with(cx, |v, _| v.tabs()[0].title());
    let pages = [
        (Route::Accounts, "add an account to the chart"),
        (Route::Company, "change a company setting"),
        (Route::Assets, "add a fixed asset"),
        (Route::Receivables, "create a new invoice"),
        (Route::Payables, "enter a new bill"),
        (Route::Projects, "add a project"),
        (Route::Transactions, "record a new transaction"),
        (Route::Parties, "add a customer or vendor"),
        (Route::Documents, "attach a receipt or document"),
    ];
    for (size_, (page, what)) in [(1440.0, 920.0), (360.0, 400.0)]
        .into_iter()
        .flat_map(|s| pages.iter().map(move |p| (s, p.clone())))
    {
        cx.simulate_resize(size(px(size_.0), px(size_.1)));
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(String::new()));
        view.update(cx, |v, cx| v.go(page.clone(), cx));
        assert!(drawn(cx, "ask-assistant"), "{page:?}");
        let before = cx.debug_bounds("ask-assistant").unwrap();
        let scroll = cx.debug_bounds("page-scroll").unwrap();
        assert!(before.right() <= px(size_.0), "{page:?} {before:?}");
        assert!(!drawn(cx, "copy-ask"), "one button, not two: {page:?}");
        click(cx, "ask-assistant");
        assert_eq!(
            clipboard(cx),
            Some(format!(
                "In my Wanderbooks books for {company}, please {what}."
            )),
            "{page:?}"
        );
        assert!(drawn(cx, "asked"), "{page:?}");
        let card = cx.debug_bounds("asked").unwrap();
        assert!(
            card.origin.x >= px(0.0) && card.right() <= px(size_.0),
            "{card:?}"
        );
        assert_eq!(
            cx.debug_bounds("ask-assistant"),
            Some(before),
            "a popover: nothing moves"
        );
        assert_eq!(cx.debug_bounds("page-scroll"), Some(scroll));
    }
    assert!(owner.calls().is_empty(), "copying asks nothing of anyone");

    // The layout sweep can outlive STALE. Get a fresh answer before
    // checking the action that requires a known, empty roster.
    view.update(cx, |v, cx| {
        let _ = v.drive_connections(true, cx);
    });
    settle(&view, cx, |v| v.status_of(0).link == Link::None);

    // None connected: the popover offers the way; Back returns.
    cx.simulate_resize(size(px(1440.0), px(920.0)));
    view.update(cx, |v, cx| v.go(Route::Transactions, cx));
    click(cx, "ask-assistant");
    click(cx, "asked-connect");
    assert_eq!(route(&view, cx), Route::Connect);
    assert!(!drawn(cx, "ask-assistant"));
    let at = cx.debug_bounds("connect").unwrap().center();
    mouse_back(cx, at);
    assert_eq!(route(&view, cx), Route::Transactions);
    // A click elsewhere puts it away.
    click(cx, "ask-assistant");
    assert!(drawn(cx, "asked"));
    click(cx, "top-bar");
    assert!(!drawn(cx, "asked"));
    // Back over the popover itself still goes back.
    click(cx, "ask-assistant");
    assert!(drawn(cx, "asked"));
    let at = cx.debug_bounds("asked").unwrap().center();
    mouse_back(cx, at);
    assert_ne!(route(&view, cx), Route::Transactions);
    assert!(!drawn(cx, "asked"));
    // And it goes away by itself, not before its time.
    view.update(cx, |v, cx| v.go(Route::Transactions, cx));
    click(cx, "ask-assistant");
    cx.executor().advance_clock(Duration::from_secs(7));
    assert!(drawn(cx, "asked"));
    cx.executor().advance_clock(Duration::from_secs(2));
    assert!(!drawn(cx, "asked"));

    // With one connected, only what was copied.
    owner.roster.lock().unwrap().as_mut().unwrap().assistants = roster_of(&["acme"]).assistants;
    view.update(cx, |v, cx| {
        let _ = v.drive_connections(true, cx);
    });
    settle(&view, cx, |v| v.status_of(0).link == Link::Connected);
    click(cx, "ask-assistant");
    assert!(drawn(cx, "asked"));
    assert!(!drawn(cx, "asked-connect"));
    // Pages with nothing to ask for offer nothing.
    view.update(cx, |v, cx| v.go(Route::Overview, cx));
    assert!(!drawn(cx, "ask-assistant"));
}

#[gpui::test]
fn a_window_with_no_server_offers_no_assistant(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    // An owner that hosts no server.
    let (view, cx) = start(app, dir.path(), &["acme"], Arc::new(Fake::default()));
    until(cx, "the books load", |cx| {
        view.update(cx, |v, cx| {
            v.pump(cx);
            v.tabs()[0].books.is_some()
        })
    });
    for page in [Route::Transactions, Route::Assets, Route::Receivables] {
        view.update(cx, |v, cx| v.go(page.clone(), cx));
        for sel in [
            "ask-assistant",
            "copy-ask",
            "assistant-chip",
            "server-notices",
        ] {
            assert!(!drawn(cx, sel), "{sel} on {page:?}");
        }
    }
    ticks(cx, 3);
    assert!(!view.read_with(cx, |v, _| v.first_connect_done()));
}

#[gpui::test]
fn the_connect_page_opens_by_itself_once_for_a_first_run(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let owner = Fake::serving(Roster::default());
    let (view, cx) = start(app, dir.path(), &["acme"], owner.clone());
    until_app(&view, cx, "the page opens", |v| {
        v.first_connect_done() && v.tabs()[0].books.is_some()
    });
    assert_eq!(route(&view, cx), Route::Connect);
    assert!(view.read_with(cx, |v, _| v.kept().get("first_connect_done").is_some()));
    assert!(drawn(cx, "connect"));
    // Back leaves it, and it does not open again.
    let at = cx.debug_bounds("connect").unwrap().center();
    mouse_back(cx, at);
    ticks(cx, 4);
    assert_eq!(route(&view, cx), Route::Overview);
    assert!(owner.calls().is_empty(), "opening it connects nothing");
}

#[gpui::test]
fn the_connect_page_does_not_open_when_it_was_shown_or_an_assistant_exists(
    app: &mut TestAppContext,
) {
    // Shown before (the kept preference).
    let dir = tempfile::tempdir().unwrap();
    let root = root_with(dir.path(), &["acme"]);
    let launch = || {
        Launch::Start(crate::app::Start::Restore {
            root: root.clone(),
            fallback: source(&root, "acme"),
        })
    };
    let owner: Arc<dyn Owner> = Fake::serving(Roster::default());
    let kept = Kept::in_memory([("first_connect_done".to_string(), "1".to_string())]);
    let (view, cx) = window(app, launch(), Some(owner), kept);
    known(&view, cx);
    ticks(cx, 4);
    assert_eq!(route(&view, cx), Route::Overview);

    // A key exists: never opened, and remembered as done.
    let mut roster = roster_of(&["acme"]);
    roster.assistants.clear();
    let owner: Arc<dyn Owner> = Fake::serving(roster);
    let (view, cx) = window(&mut cx.cx, launch(), Some(owner), Kept::default());
    known(&view, cx);
    ticks(cx, 4);
    assert_eq!(route(&view, cx), Route::Overview);
    assert!(view.read_with(cx, |v, _| v.first_connect_done()));
}

/// A books server that can be slow to start, fail, be held by a host, or
/// stop by itself, and that has web approvals.
#[derive(Default)]
struct Server {
    hold: Mutex<bool>,
    let_go: Condvar,
    fails: Mutex<Option<String>>,
    host: Mutex<bool>,
    exited: Mutex<Option<String>>,
    roster: Mutex<Option<Result<Roster, String>>>,
    said: Mutex<Vec<String>>,
}

impl Server {
    fn said(&self) -> Vec<String> {
        self.said.lock().unwrap().clone()
    }

    fn say(&self, what: String) {
        self.said.lock().unwrap().push(what);
    }
}

impl Owner for Server {
    fn serves(&self) -> bool {
        true
    }
    fn serve_start(&self, _: &[String]) -> Result<(), String> {
        let mut hold = self.hold.lock().unwrap();
        while *hold {
            hold = self.let_go.wait(hold).unwrap();
        }
        self.say("start".into());
        self.fails.lock().unwrap().clone().map_or(Ok(()), Err)
    }
    fn serve_host_holds(&self) -> bool {
        *self.host.lock().unwrap()
    }
    fn serve_close_host(&self) -> Result<String, String> {
        self.say("close host".into());
        *self.host.lock().unwrap() = false;
        *self.fails.lock().unwrap() = None;
        Ok("closed".into())
    }
    fn serve_exited(&self) -> Option<String> {
        self.exited.lock().unwrap().clone()
    }
    fn serve_roster(&self) -> Result<Roster, String> {
        self.roster
            .lock()
            .unwrap()
            .clone()
            .unwrap_or_else(|| Ok(Roster::default()))
    }
    fn web_set_post(&self, id: &str, post: bool) -> Result<String, String> {
        self.say(format!("web_set_post {id} {post}"));
        if let Some(Ok(r)) = self.roster.lock().unwrap().as_mut() {
            for a in r.web_approvals.iter_mut().filter(|a| a.id == id) {
                a.may_post = post;
            }
        }
        Ok("changed".into())
    }
    fn claude_desktop_extension(
        &self,
        book: &str,
        company: &str,
    ) -> Result<crate::owner::ExtensionMade, String> {
        self.say(format!("extension {book} {company}"));
        Ok(crate::owner::ExtensionMade {
            file: "/nowhere/wanderbooks-acme.mcpb".into(),
            folder: "/nowhere".into(),
        })
    }
    fn command_line(&self, words: &[&str]) -> Result<String, String> {
        Err(format!("no program for {}", words.join(" ")))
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
        _: Option<crate::owner::Secret>,
    ) -> Result<crate::owner::RestorePlan, String> {
        Err("not here".into())
    }
    fn restore(&self, _: &crate::owner::RestorePlan) -> Result<Vec<String>, String> {
        Err("not here".into())
    }
    fn connect(&self, _: crate::owner::Agent, _: &str) -> Result<Vec<String>, String> {
        Err("not here".into())
    }
    fn upgrade_format(&self, _: &str, _: &str) -> Result<Vec<String>, String> {
        Err("not here".into())
    }
}

fn served<'a>(
    app: &'a mut TestAppContext,
    dir: &std::path::Path,
    server: &Arc<Server>,
) -> (Entity<WbApp>, &'a mut VisualTestContext) {
    let root = root_with(dir, &["acme"]);
    let launch = Launch::Start(crate::app::Start::Only(source(&root, "acme")));
    let o: Arc<dyn Owner> = server.clone();
    let (view, cx) = window(app, launch, Some(o), Kept::default());
    until(cx, "the books load", |cx| {
        view.update(cx, |v, cx| {
            v.pump(cx);
            v.tabs()[0].books.is_some()
        })
    });
    (view, cx)
}

fn until_app(
    view: &Entity<WbApp>,
    cx: &mut VisualTestContext,
    what: &str,
    ok: impl Fn(&WbApp) -> bool,
) {
    until(cx, what, |cx| {
        ticks(cx, 1);
        view.update(cx, |v, cx| {
            v.pump(cx);
            ok(v)
        })
    });
}

#[gpui::test]
fn a_slow_start_is_said_until_the_server_is_up_and_an_exit_is_said_once(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let server = Arc::new(Server::default());
    *server.hold.lock().unwrap() = true;
    let (view, cx) = served(app, dir.path(), &server);
    assert!(drawn(cx, "server-starting"));
    assert!(!drawn(cx, "server-retry"));
    // Not known while starting: never a first-run jump from a guess.
    ticks(cx, 3);
    assert_eq!(route(&view, cx), Route::Overview);
    assert!(!view.read_with(cx, |v, _| v.first_connect_done()));
    *server.hold.lock().unwrap() = false;
    server.let_go.notify_all();
    until_app(&view, cx, "up", |v| v.serving().is_up());
    ticks(cx, 2);
    assert!(!drawn(cx, "server-starting"));
    assert!(!drawn(cx, "server-notices"));

    *server.exited.lock().unwrap() = Some("The books server stopped".into());
    ticks(cx, 3);
    assert_eq!(
        view.read_with(cx, |v, _| v.server_notices().to_vec()),
        [
            "The books server stopped. Assistants can't reach your companies until Wanderbooks is started again."
        ]
    );
    assert!(view.read_with(cx, |v, _| v.status_of(0).down));
    assert!(drawn(cx, "server-notice-0"));
    assert!(!drawn(cx, "server-retry-0"));
    click(cx, "server-dismiss-0");
    ticks(cx, 3);
    assert!(!drawn(cx, "server-notices"), "said once");
}

#[gpui::test]
fn a_server_that_is_down_offers_try_again_even_after_dismiss(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let server = Arc::new(Server::default());
    *server.fails.lock().unwrap() = Some("no luck".into());
    let (view, cx) = served(app, dir.path(), &server);
    cx.simulate_resize(size(px(360.0), px(400.0)));
    until_app(&view, cx, "the refusal", |v| !v.server_notices().is_empty());
    assert_eq!(
        view.read_with(cx, |v, _| v.server_notices().to_vec()),
        ["Assistants can't reach your companies: no luck"]
    );
    assert!(drawn(cx, "server-retry-0"));
    assert!(!drawn(cx, "server-close-host-0"));
    for sel in ["server-retry-0", "server-dismiss-0"] {
        assert!(drawn(cx, sel));
        let b = cx.debug_bounds(sel).unwrap();
        assert!(b.right() <= px(360.0) && b.bottom() <= px(400.0), "{b:?}");
    }
    click(cx, "server-dismiss-0");
    assert!(drawn(cx, "server-retry"));
    *server.fails.lock().unwrap() = None;
    click(cx, "server-retry");
    until_app(&view, cx, "up", |v| v.serving().is_up());
    ticks(cx, 2);
    assert!(!drawn(cx, "server-notices"));
    assert_eq!(server.said(), ["start", "start"]);
}

#[gpui::test]
fn a_host_holding_the_books_offers_to_close_it_and_its_words_go_when_it_has(
    app: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let server = Arc::new(Server::default());
    *server.fails.lock().unwrap() = Some("held".into());
    *server.host.lock().unwrap() = true;
    let (view, cx) = served(app, dir.path(), &server);
    until_app(&view, cx, "the refusal", |v| !v.server_notices().is_empty());
    assert_eq!(
        view.read_with(cx, |v, _| v.server_notices().to_vec()),
        [crate::serving::HOST_HOLDS]
    );
    // Seen, it closes nothing by itself.
    ticks(cx, 3);
    assert_eq!(server.said(), ["start"]);
    assert!(drawn(cx, "server-close-host-0") && drawn(cx, "server-retry-0"));
    click(cx, "server-close-host-0");
    until_app(&view, cx, "up", |v| v.serving().is_up());
    ticks(cx, 2);
    assert!(!drawn(cx, "server-notices"));
    assert_eq!(server.said(), ["start", "close host", "start"]);
}

#[gpui::test]
fn a_server_that_refuses_the_question_is_not_known_and_the_pages_still_draw(
    app: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let server = Arc::new(Server::default());
    *server.roster.lock().unwrap() = Some(Err("the books server didn't answer".into()));
    let (view, cx) = served(app, dir.path(), &server);
    until_app(&view, cx, "the trouble", |v| {
        v.connections().trouble().is_some()
    });
    assert_eq!(
        view.read_with(cx, |v, _| v.status_of(0).link),
        Link::Unknown
    );
    ticks(cx, 3);
    assert_eq!(route(&view, cx), Route::Overview);
    assert!(!view.read_with(cx, |v, _| v.first_connect_done()));
    view.update(cx, |v, cx| v.go(Route::Transactions, cx));
    assert!(drawn(cx, "ask-assistant") && drawn(cx, "assistant-chip"));
}

#[gpui::test]
fn the_extension_is_made_and_posting_is_raised_and_lowered_for_a_web_approval(
    app: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let server = Arc::new(Server::default());
    *server.roster.lock().unwrap() = Some(Ok(Roster {
        web_approvals: vec![crate::owner::WebApproval {
            id: "apr_1".into(),
            book: "acme".into(),
            label: "Claude on the web".into(),
            token_id: "tok_1".into(),
            may_post: false,
            last_used: None,
        }],
        ..Roster::default()
    }));
    let (view, cx) = served(app, dir.path(), &server);
    cx.simulate_resize(size(px(1440.0), px(2000.0)));
    until_app(&view, cx, "the approval", |v| {
        !v.status_of(0).web_approvals.is_empty()
    });
    view.update(cx, |v, cx| v.go(Route::Connect, cx));
    assert!(!drawn(cx, "show-extension"));
    click(cx, "make-extension");
    until_app(&view, cx, "the extension", |v| {
        v.tab().is_some_and(|t| t.pages.connect.said().is_some())
    });
    assert!(drawn(cx, "show-extension"));
    let company = view.read_with(cx, |v, _| v.tabs()[0].title());
    for (to, n) in [(true, 2), (false, 3)] {
        click(cx, "approval-post-0");
        until_app(&view, cx, "posting changed", |v| {
            v.status_of(0).web_approvals[0].may_post == to && !v.tab().unwrap().pages.connect.busy()
        });
        assert_eq!(server.said().len(), n + 1);
    }
    assert_eq!(
        server.said()[1..],
        [
            format!("extension acme {company}"),
            "web_set_post apr_1 true".to_string(),
            "web_set_post apr_1 false".to_string()
        ]
    );
}

#[gpui::test]
fn the_web_steps_show_progress_and_trouble_and_collapse_when_connected(app: &mut TestAppContext) {
    use crate::owner::{WebConnect, WebStep};
    let dir = tempfile::tempdir().unwrap();
    let owner = Fake::serving(roster_of(&["acme"]));
    let web = |on, step, problem: Option<&str>, needs_person| {
        *owner.web.lock().unwrap() = Some(WebConnect {
            on,
            step,
            address: None,
            connector: Some("https://relay.example/x/acme".into()),
            words: String::new(),
            problem: problem.map(str::to_string),
            needs_person,
            kept: false,
        });
    };
    let (view, cx) = start(app, dir.path(), &["acme"], owner.clone());
    known(&view, cx);
    cx.simulate_resize(size(px(1440.0), px(2600.0)));
    view.update(cx, |v, cx| v.go(Route::Connect, cx));
    assert!(!drawn(cx, "web"), "an owner with no web half has none");
    let check = |cx: &mut VisualTestContext, yes: &[&'static str], no: &[&'static str]| {
        view.update(cx, |_, cx| cx.notify());
        for s in yes {
            assert!(drawn(cx, s), "{s}");
        }
        for s in no {
            assert!(!drawn(cx, s), "{s}");
        }
    };
    web(false, WebStep::GettingAddress, None, false);
    check(cx, &["web-switch"], &["web-step-0", "web-address"]);
    web(true, WebStep::GettingCertificate, None, false);
    check(
        cx,
        &["web-step-0", "web-step-2"],
        &["web-address", "web-problem"],
    );
    web(true, WebStep::Connected, None, false);
    check(cx, &["web-address"], &["web-step-0", "web-problem"]);
    web(true, WebStep::Connected, Some("Not renewed."), false);
    check(
        cx,
        &["web-step-0", "web-problem", "web-unaffected", "web-address"],
        &[],
    );
    web(true, WebStep::Connecting, Some("The clock is wrong."), true);
    check(cx, &["web-problem", "web-address"], &["web-unaffected"]);
    assert!(owner.calls().is_empty());
}

#[gpui::test]
fn the_state_is_the_servers_until_known_and_the_chip_opens_connect_which_revokes_twice(
    app: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    // The server answers only once it is let to: until then, "Checking".
    let owner = Fake::serving(roster_of(&["acme"]));
    let (view, cx) = start(app, dir.path(), &["acme"], owner.clone());
    let early = view.read_with(cx, |v, _| v.status_of(0));
    if early.link == Link::Unknown {
        assert_eq!(early.word(), "Checking for assistants");
    }
    known(&view, cx);
    let s = view.read_with(cx, |v, _| v.status_of(0));
    assert_eq!(s.link, Link::Connected);
    assert_eq!(s.word(), "Claude Code connected");
    assert_eq!(s.detail(), "Posted an entry, 10 seconds ago");
    assert!(drawn(cx, "assistant-chip"));
    // A pending answer is never a guess: no web card, nothing asked.
    assert!(!drawn(cx, "web-prompt"));

    click(cx, "assistant-chip");
    assert_eq!(
        view.read_with(cx, |v, _| v.route().cloned()),
        Some(Route::Connect)
    );
    assert!(drawn(cx, "connect"));
    assert!(drawn(cx, "connection-0"));
    // Revoke asks first; nothing is ended by the first click.
    click(cx, "revoke-0");
    assert!(drawn(cx, "revoke-yes-0"));
    assert!(owner.calls().is_empty());
    click(cx, "revoke-keep-0");
    assert!(!drawn(cx, "revoke-yes-0"));
    click(cx, "revoke-0");
    click(cx, "revoke-yes-0");
    settle(&view, cx, |v| {
        v.tab().is_some_and(|t| t.pages.connect.said().is_some())
            && v.status_of(0).link == Link::None
    });
    assert_eq!(
        owner.calls(),
        vec!["revoke acme agent tok-acme".to_string()]
    );
    let said = view.read_with(cx, |v, _| v.tab().unwrap().pages.connect.said().cloned());
    assert_eq!(said, Some(("Revoke agent".into(), Ok("revoked".into()))));
    assert_eq!(
        view.read_with(cx, |v, _| v.status_of(0).word()),
        "No assistant connected"
    );
    assert!(drawn(cx, "connections"));

    // The mouse's Back leaves the Connect page.
    let b = cx.debug_bounds("connect").unwrap();
    cx.simulate_mouse_down(
        b.center(),
        MouseButton::Navigate(NavigationDirection::Back),
        gpui::Modifiers::none(),
    );
    cx.run_until_parked();
    assert_eq!(
        view.read_with(cx, |v, _| v.route().cloned()),
        Some(Route::Overview)
    );
}

#[gpui::test]
fn the_connect_buttons_go_through_the_owner_and_the_command_copies(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let owner = Fake::serving(Roster::default());
    let (view, cx) = start(app, dir.path(), &["acme"], owner.clone());
    known(&view, cx);
    assert_eq!(view.read_with(cx, |v, _| v.status_of(0).link), Link::None);
    view.update(cx, |v, cx| v.go(Route::Connect, cx));
    assert!(drawn(cx, "tool-claude"));
    click(cx, "connect-claude");
    settle(&view, cx, |v| {
        v.tab().is_some_and(|t| t.pages.connect.said().is_some())
    });
    assert_eq!(owner.calls(), vec!["connect Claude acme".to_string()]);
    assert!(drawn(cx, "connect-said"));
    click(cx, "make-key");
    settle(&view, cx, |v| {
        v.tab()
            .and_then(|t| t.pages.connect.said())
            .is_some_and(|(w, _)| w == "Make the key")
    });
    assert_eq!(owner.calls()[1], "make_key acme");
    // Do it yourself: the line, copied as shown.
    click(cx, "by-hand-codex");
    click(cx, "cmd-codex-copy");
    let copied = cx.read_from_clipboard().and_then(|c| c.text());
    assert_eq!(
        copied.as_deref(),
        Some("codex mcp add wanderbooks-acme -- /opt/wanderbooks mcp --book acme")
    );
    click(cx, "cmd-another-copy");
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
        Some("/opt/wanderbooks mcp --book acme")
    );
}

#[gpui::test]
fn a_web_request_is_asked_over_its_own_company_only_and_only_a_button_answers(
    app: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let roster = Roster {
        web_pending: vec![asking("w1", "beta", 500), asking("w2", "beta", 400)],
        ..Roster::default()
    };
    let owner = Fake::serving(roster);
    let (view, cx) = start(app, dir.path(), &["acme", "beta"], owner.clone());
    known(&view, cx);
    // acme in front: beta's request is not asked over it.
    view.update(cx, |v, cx| v.activate(0, cx));
    assert!(!drawn(cx, "web-prompt"));
    view.update(cx, |v, cx| v.activate(1, cx));
    assert!(drawn(cx, "web-prompt"));
    assert!(drawn(cx, "web-card-w1") && drawn(cx, "web-card-w2"));
    // Drawn and waited on, nothing is answered by itself.
    settle(&view, cx, |_| true);
    assert!(owner.calls().is_empty());
    // Allow with posting ticked; then Don't allow the other.
    click(cx, "web-post-w1");
    click(cx, "web-allow-w1");
    settle(&view, cx, |v| v.status_of(1).web_pending.len() == 1);
    click(cx, "web-deny-w2");
    settle(&view, cx, |v| v.status_of(1).web_pending.is_empty());
    assert_eq!(
        owner.calls(),
        vec![
            "web_decide w1 true true".to_string(),
            "web_decide w2 false false".to_string()
        ]
    );
    assert!(!drawn(cx, "web-prompt"));
}

#[gpui::test]
fn more_requests_than_cards_are_counted_and_posting_is_off_unless_ticked(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let roster = Roster {
        web_pending: (1..=5)
            .map(|i| asking(&format!("r{i}"), "acme", i * 60))
            .collect(),
        ..Roster::default()
    };
    let owner = Fake::serving(roster);
    let (view, cx) = start(app, dir.path(), &["acme"], owner.clone());
    known(&view, cx);
    // The newest three (most time left), and the rest counted.
    assert!(drawn(cx, "web-card-r5") && drawn(cx, "web-card-r3"));
    assert!(!drawn(cx, "web-card-r2"));
    click(cx, "web-allow-r5");
    settle(&view, cx, |v| v.status_of(0).web_pending.len() == 4);
    assert_eq!(owner.calls(), vec!["web_decide r5 true false".to_string()]);
    // On the Connect page the same cards are the page's, not a prompt.
    view.update(cx, |v, cx| v.go(Route::Connect, cx));
    assert!(!drawn(cx, "web-prompt"));
    assert!(drawn(cx, "web-card-r4"));
}

#[gpui::test]
fn the_web_switch_and_a_new_address_go_through_the_owner(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let owner = Fake::serving(Roster::default());
    *owner.web.lock().unwrap() = Some(crate::owner::WebConnect {
        on: true,
        step: crate::owner::WebStep::Connected,
        address: Some("https://relay.example/x".into()),
        connector: Some("https://relay.example/x/acme".into()),
        words: String::new(),
        problem: None,
        needs_person: false,
        kept: true,
    });
    let (view, cx) = start(app, dir.path(), &["acme"], owner.clone());
    known(&view, cx);
    view.update(cx, |v, cx| v.go(Route::Connect, cx));
    // Tall enough that the web half is on screen to click.
    cx.simulate_resize(size(px(1440.0), px(2600.0)));
    assert!(drawn(cx, "web-address"));
    click(cx, "web-address-copy");
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
        Some("https://relay.example/x/acme")
    );
    // A new address is asked twice.
    click(cx, "new-address");
    assert!(owner.calls().is_empty());
    click(cx, "new-address-yes");
    settle(&view, cx, |v| {
        v.tab().is_some_and(|t| t.pages.connect.said().is_some())
    });
    click(cx, "web-switch");
    settle(&view, cx, |v| {
        v.tab()
            .and_then(|t| t.pages.connect.said())
            .is_some_and(|(w, _)| w.starts_with("Turning"))
    });
    assert_eq!(
        owner.calls(),
        vec![
            "web_new_address acme".to_string(),
            "web_turn_off acme".to_string()
        ]
    );
}

#[gpui::test]
fn the_connect_page_and_a_request_fit_a_phone_window(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let mut roster = roster_of(&["acme"]);
    roster.web_pending = vec![asking("w1", "acme", 300)];
    let owner = Fake::serving(roster);
    let (view, cx) = start(app, dir.path(), &["acme"], owner.clone());
    known(&view, cx);
    cx.simulate_resize(size(px(360.0), px(400.0)));
    let d = {
        assert!(drawn(cx, "web-prompt"));
        cx.debug_bounds("web-prompt").unwrap()
    };
    assert!(d.origin.x >= px(0.0) && d.right() <= px(360.0), "{d:?}");
    assert!(drawn(cx, "web-allow-w1"));
    // The card scrolls at this height; answered at desktop size.
    cx.simulate_resize(size(px(1440.0), px(920.0)));
    click(cx, "web-deny-w1");
    settle(&view, cx, |v| v.status_of(0).web_pending.is_empty());
    view.update(cx, |v, cx| v.go(Route::Connect, cx));
    cx.simulate_resize(size(px(360.0), px(400.0)));
    for sel in ["connect", "tool-claude", "connection-0", "assistant-chip"] {
        assert!(drawn(cx, sel), "{sel}");
        let b = cx.debug_bounds(sel).unwrap();
        assert!(b.right() <= px(361.0), "{sel} {b:?}");
    }
}

#[gpui::test]
fn closing_a_tab_warns_by_the_servers_answer_and_not_after_a_revoke(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let owner = Fake::serving(roster_of(&["acme"]));
    let (view, cx) = start(app, dir.path(), &["acme", "beta"], owner.clone());
    known(&view, cx);
    // beta has no assistant: it closes at once.
    view.update(cx, |v, cx| v.ask_close(1, cx));
    assert_eq!(view.read_with(cx, |v, _| v.tabs().len()), 1);
    // acme has one: warned.
    view.update(cx, |v, cx| v.ask_close(0, cx));
    assert!(matches!(
        view.read_with(cx, |v, _| v.dialog().clone()),
        super::lifecycle::Dialog::WarnTab(_, _, ref w) if w == "Claude Code connected"
    ));
    click(cx, "dialog-keep");
    // Its key revoked: the next close does not warn.
    owner
        .roster
        .lock()
        .unwrap()
        .as_mut()
        .unwrap()
        .assistants
        .clear();
    settle(&view, cx, |v| {
        let _ = v.connections().roster();
        v.status_of(0).link == Link::None
    });
    view.update(cx, |v, cx| v.ask_close(0, cx));
    assert!(view.read_with(cx, |v, _| v.tabs().is_empty()));
}

#[gpui::test]
fn books_show_waits_for_a_click_and_ignores_invalid_requests(app: &mut TestAppContext) {
    use ledger_store::ops::ViewerTarget as T;
    let dir = tempfile::tempdir().unwrap();
    let owner = Fake::serving(roster_of(&["acme"]));
    let (view, cx) = start(app, dir.path(), &["acme"], owner);
    known(&view, cx);

    // Exercise the same tab with repeated suggestions of every target kind.
    view.update(cx, |v, cx| {
        let t = v.tab_mut().unwrap();
        let targets = [
            T::Entry { entry_id: 1 },
            T::Account {
                code: "1000".into(),
                start: None,
                end: None,
            },
            T::Report {
                report: "balance_sheet".into(),
                start: None,
                end: None,
                columns: None,
                compare: None,
            },
            T::Document { attachment_id: 1 },
            T::Asset { asset_id: 1 },
            T::Party { party_id: 1 },
            T::Project { class_id: 1 },
            T::Reconciliation { id: 1 },
            T::Search {
                query: "rent".into(),
            },
            T::Page {
                page: "cash".into(),
            },
        ];
        t.pages.transactions.filter = crate::pages::transactions::Filter::Drafts;
        t.pages.report_range = crate::pages::reports::Range::LastMonth;
        for target in targets.iter().cycle().take(1_000) {
            t.offer(target.clone());
            assert_eq!(t.suggestion.as_ref(), Some(target));
            assert_eq!(t.nav.current, Route::Overview);
            assert!(!t.nav.can_back() && !t.nav.can_forward());
        }
        assert_eq!(
            t.pages.transactions.filter,
            crate::pages::transactions::Filter::Drafts
        );
        assert_eq!(
            t.pages.report_range,
            crate::pages::reports::Range::LastMonth
        );
        t.offer(T::Party { party_id: 999_999 });
        assert_eq!(t.offered_view().as_deref(), Some("Cash"));
        cx.notify();
    });
    for width in [360., 640., 700., 820., 920., 1024., 1440.] {
        cx.simulate_resize(size(px(width), px(400.)));
        assert!(drawn(cx, "view-offer"));
        assert_eq!(
            drawn(cx, "crumb-here"),
            width > 360.,
            "breadcrumb at {width}"
        );
        let bar = cx.debug_bounds("top-bar").unwrap();
        assert_eq!(bar.size.height, px(52.));
        for id in [
            "view-offer",
            "view-dismiss",
            "assistant-chip",
            "search",
            "reload",
        ] {
            let button = cx.debug_bounds(id).unwrap();
            assert!(
                button.left() >= bar.left() && button.right() <= bar.right(),
                "{width} {id}: {button:?}"
            );
        }
    }
    click(cx, "view-dismiss");
    assert_eq!(route(&view, cx), Route::Overview);
    let show = |view: &Entity<WbApp>, cx: &mut VisualTestContext, t: T| {
        let before = route(view, cx);
        view.update(cx, |v, cx| {
            v.tab_mut().unwrap().offer(t);
            cx.notify();
        });
        assert_eq!(route(view, cx), before);
        if drawn(cx, "view-offer") {
            click(cx, "view-offer");
        }
        route(view, cx)
    };
    assert_eq!(
        show(
            &view,
            cx,
            T::Page {
                page: "journal".into()
            }
        ),
        Route::Journal
    );
    // A report with a start after its end is refused whole.
    let before = view.read_with(cx, |v, _| v.tab().unwrap().pages.report_range);
    assert_eq!(
        show(
            &view,
            cx,
            T::Report {
                report: "balance_sheet".into(),
                start: Some("2026-03-01".into()),
                end: Some("2026-01-01".into()),
                columns: None,
                compare: None,
            }
        ),
        Route::Journal
    );
    assert_eq!(
        view.read_with(cx, |v, _| v.tab().unwrap().pages.report_range),
        before
    );
    assert_eq!(
        show(
            &view,
            cx,
            T::Report {
                report: "balance_sheet".into(),
                start: Some("2026-01-01".into()),
                end: Some("2026-02-28".into()),
                columns: Some("month".into()),
                compare: Some("prior_year".into()),
            }
        ),
        Route::Reports(ReportKind::BalanceSheet)
    );
    view.read_with(cx, |v, _| {
        let state = &v.tab().unwrap().pages.reports;
        assert_eq!(state.columns, crate::pages::reports::Columns::Month);
        assert_eq!(state.compare, crate::pages::reports::Compare::PriorYear);
    });
    let range = view.read_with(cx, |v, _| v.tab().unwrap().pages.report_range);
    assert_eq!(
        range,
        crate::pages::reports::Range::Custom(
            chrono::NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(),
            chrono::NaiveDate::from_ymd_opt(2026, 2, 28).unwrap()
        )
    );
    assert_eq!(
        show(
            &view,
            cx,
            T::Page {
                page: "nowhere".into()
            }
        ),
        Route::Reports(ReportKind::BalanceSheet)
    );
    // Back returns through what was shown.
    view.update(cx, |v, cx| v.back(cx));
    assert_eq!(
        view.read_with(cx, |v, _| v.route().cloned()),
        Some(Route::Journal)
    );
    // A party not in the books is ignored too.
    assert_eq!(
        show(&view, cx, T::Party { party_id: 999_999 }),
        Route::Journal
    );
    let account = show(
        &view,
        cx,
        T::Account {
            code: "1000".into(),
            start: Some("2026-01-01".into()),
            end: Some("2026-02-28".into()),
        },
    );
    assert!(matches!(account, Route::Account(_)));
    assert_eq!(
        view.read_with(cx, |v, _| v.tab().unwrap().pages.account_range),
        crate::pages::accounts::RegisterRange::Dates(
            chrono::NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(),
            chrono::NaiveDate::from_ymd_opt(2026, 2, 28).unwrap()
        )
    );
    for query in ["Checking", "Savings"] {
        view.update(cx, |v, _| {
            let pages = &mut v.tab_mut().unwrap().pages;
            pages.accounts.find_account = Some(1);
            pages.transactions.filter = crate::pages::transactions::Filter::Drafts;
        });
        assert_eq!(
            show(
                &view,
                cx,
                T::Search {
                    query: query.into()
                }
            ),
            Route::Transactions
        );
        view.read_with(cx, |v, cx| {
            let pages = &v.tab().unwrap().pages;
            assert_eq!(pages.accounts.find_account, None);
            assert_eq!(
                pages.transactions.filter,
                crate::pages::transactions::Filter::All
            );
            assert_eq!(
                pages.transactions.search.as_ref().unwrap().read(cx).text(),
                query
            );
        });
    }
}
