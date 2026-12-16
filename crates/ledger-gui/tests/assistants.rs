//! The window and the assistants connected to its companies (connections.rs,
//! connect.rs, app.rs; plan/p15-app-and-relay.md 3.3; WB-assist-1 to
//! WB-assist-4): the three states, "Ask your assistant", the Connect page,
//! and the warning before a close.
//!
//! ```text
//! GOAL: a person sees, for each company, whether an assistant is connected
//!       and whether it is working, can connect or end one from a page,
//!       asks for changes through an assistant, and is warned before
//!       closing what an assistant is using; and none of it ever waits on
//!       the books server.
//! SOURCE: plan/p15-app-and-relay.md 3.3 (three states, "Ask your
//!         assistant", the Connect page), D-79 (closing with assistants
//!         connected warns, then closes), 3.1 (the sessions request);
//!         WB-assist-1, WB-assist-2, WB-assist-3, WB-assist-4.
//! INVARIANTS:
//!   1. Each state, from the server's own answer: none, connected (with the
//!      program's name), working (a call running); the last thing done in
//!      words; a company's state is its own.
//!   2. A server that is slow, gone or silent is "not known", never
//!      guessed, and no frame waits for it: one request is out at a time.
//!   3. "Ask your assistant" copies one ready sentence naming the company,
//!      says where to connect one when none is, and is not there when the
//!      window runs no server.
//!   4. The Connect page lists the keys with who is on each, what each may
//!      do, shows the exact command for a tool, and revokes a key only
//!      after asking once, through the owner.
//!   5. Closing the window or a tab warns when an assistant is connected
//!      and only then; it closes when the person says so, composing with
//!      "Closing your books"; one dialog at a time; a server that does not
//!      answer does not hold a close.
//!   6. The state mark of a tab, the top bar's state and the pages render
//!      cleanly across light/dark and with/without dock.
//! ```

use chrono::{DateTime, Utc};
use ledger_core::{AccountType, Currency};
use ledger_gui::connections::Link;
use ledger_gui::data::Source;
use ledger_gui::owner::{
    Agent, Assistant, LastCall, Owner, RestorePlan, Roster, TokenRow, WebApproval, WebRequest,
};
use ledger_store::root::{BookId, Root};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

fn now() -> DateTime<Utc> {
    "2026-11-21T10:30:00Z".parse().unwrap()
}

/// A data root of its own, with companies made in it.
struct World {
    _dir: tempfile::TempDir,
    root: PathBuf,
}

impl World {
    fn new(companies: &[(&str, &str)]) -> World {
        let dir = tempfile::Builder::new()
            .prefix("wb-gui-assist-")
            .tempdir()
            .unwrap();
        let home = dir.path().join("home");
        std::fs::create_dir_all(&home).unwrap();
        let root = dir.path().join("root");
        Root::setup(&home, Some(&root), None).unwrap();
        let found = Root::find(Some(&root)).unwrap();
        for (id, name) in companies {
            let mut s = found
                .create_book(&BookId::parse(id).unwrap(), Currency::USD)
                .unwrap();
            s.add_account("1000", "Cash", AccountType::Asset, None, false)
                .unwrap();
            s.change_settings(
                &[ledger_core::settings::Change {
                    key: "company.name".into(),
                    value: Some(serde_json::json!(name)),
                }],
                &ledger_core::settings::Source {
                    decided_by: "Test".into(),
                    decided_on: chrono::NaiveDate::from_ymd_opt(2026, 10, 15).unwrap(),
                    citation: None,
                    note: None,
                },
            )
            .unwrap();
            drop(s);
        }
        World { _dir: dir, root }
    }

    fn source(&self, id: &str) -> Source {
        Source {
            data_dir: self.root.join("books").join(id),
            today: chrono::NaiveDate::from_ymd_opt(2026, 10, 15),
        }
    }
}

/// An owner that hosts a server and answers who is connected as it is told.
#[derive(Default)]
struct Fake {
    log: Mutex<Vec<String>>,
    roster: Mutex<Option<Result<Roster, String>>>,
    /// While closed, the roster request does not return.
    gate: Mutex<bool>,
    gate_changed: Condvar,
    asked: Mutex<u32>,
    exited: Mutex<Option<String>>,
    stop_takes: Mutex<Duration>,
}

impl Fake {
    fn new() -> Arc<Fake> {
        let f = Fake::default();
        *f.gate.lock().unwrap() = true;
        Arc::new(f)
    }

    fn said(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }

    fn note(&self, s: String) {
        self.log.lock().unwrap().push(s);
    }

    fn answer(&self, r: Result<Roster, String>) {
        *self.roster.lock().unwrap() = Some(r);
    }

    #[cfg(feature = "gpui-tests")]
    fn close_gate(&self) {
        *self.gate.lock().unwrap() = false;
    }

    #[cfg(feature = "gpui-tests")]
    fn open_gate(&self) {
        *self.gate.lock().unwrap() = true;
        self.gate_changed.notify_all();
    }
}

impl Owner for Fake {
    fn serves(&self) -> bool {
        true
    }
    fn serve_start(&self, open: &[String]) -> Result<(), String> {
        self.note(format!("start {}", open.join(",")));
        Ok(())
    }
    fn serve_open(&self, book: &str) -> Result<Option<String>, String> {
        self.note(format!("open {book}"));
        Ok(None)
    }
    fn serve_close(&self, book: &str) -> Result<Option<String>, String> {
        self.note(format!("close {book}"));
        Ok(None)
    }
    fn serve_stop(&self) -> Result<Option<String>, String> {
        self.note("stop".into());
        std::thread::sleep(*self.stop_takes.lock().unwrap());
        Ok(None)
    }
    fn serve_exited(&self) -> Option<String> {
        self.exited.lock().unwrap().clone()
    }
    fn serve_roster(&self) -> Result<Roster, String> {
        *self.asked.lock().unwrap() += 1;
        let mut open = self.gate.lock().unwrap();
        let end = Instant::now() + Duration::from_secs(60);
        while !*open {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err("the books server isn't answering".into());
            }
            open = self.gate_changed.wait_timeout(open, left).unwrap().0;
        }
        drop(open);
        self.roster
            .lock()
            .unwrap()
            .clone()
            .unwrap_or_else(|| Ok(Roster::default()))
    }
    fn serve_revoke(&self, book: &str, name: &str, _id: &str) -> Result<String, String> {
        self.note(format!("revoke {book} {name}"));
        if let Some(Ok(r)) = self.roster.lock().unwrap().as_mut() {
            r.tokens.retain(|t| !(t.book == book && t.name == name));
            r.assistants
                .retain(|a| !(a.book == book && a.token == name));
        }
        Ok(format!("Ended {name:?}'s access to {book}."))
    }
    fn web_decide(&self, id: &str, approve: bool, post: bool) -> Result<String, String> {
        self.note(format!("web_decide {id} {approve} {post}"));
        if let Some(Ok(r)) = self.roster.lock().unwrap().as_mut() {
            let gone: Vec<_> = r
                .web_pending
                .iter()
                .filter(|p| p.id == id)
                .cloned()
                .collect();
            r.web_pending.retain(|p| p.id != id);
            if approve {
                for p in gone {
                    r.web_approvals.push(WebApproval {
                        id: format!("apr_{id}"),
                        book: p.book,
                        label: p.client_name,
                        token_id: "tok_1".into(),
                        may_post: post,
                        last_used: None,
                    });
                }
            }
        }
        Ok("done".into())
    }
    fn web_set_post(&self, approval: &str, post: bool) -> Result<String, String> {
        self.note(format!("web_set_post {approval} {post}"));
        if let Some(Ok(r)) = self.roster.lock().unwrap().as_mut() {
            for a in &mut r.web_approvals {
                if a.id == approval {
                    a.may_post = post;
                }
            }
        }
        Ok("done".into())
    }
    fn command_line(&self, words: &[&str]) -> Result<String, String> {
        Ok(format!("/opt/wanderbooks {}", words.join(" ")))
    }
    fn make_key(&self, book: &str) -> Result<bool, String> {
        self.note(format!("key {book}"));
        Ok(true)
    }
    fn connect(&self, agent: Agent, book: &str) -> Result<Vec<String>, String> {
        self.note(format!("connect {} {book}", agent.key()));
        Ok(vec![format!("{} reaches the books.", agent.label())])
    }
    fn claude_desktop_extension(
        &self,
        book: &str,
        company: &str,
    ) -> Result<ledger_gui::owner::ExtensionMade, String> {
        self.note(format!("extension {book} {company}"));
        Ok(ledger_gui::owner::ExtensionMade {
            file: "/docs/Wanderbooks/Extensions/wanderbooks-alpha.mcpb".into(),
            folder: "/docs/Wanderbooks/Extensions".into(),
        })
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
    fn upgrade_format(&self, _: &str, _: &str) -> Result<Vec<String>, String> {
        Err("not here".into())
    }
}

fn session(book: &str, token: &str, program: &str, running: u32, last: Option<&str>) -> Assistant {
    Assistant {
        book: book.into(),
        token: token.into(),
        client_name: Some(program.into()),
        client_version: Some("2.1".into()),
        model: None,
        connected_at: "2026-11-21T10:00:00Z".into(),
        running,
        last: last.map(|tool| LastCall {
            tool: tool.into(),
            outcome: "ok".into(),
            at: "2026-11-21T10:29:50Z".into(),
        }),
    }
}

fn token(book: &str, name: &str) -> TokenRow {
    TokenRow {
        id: format!("tok_{book}_{name}"),
        book: book.into(),
        name: name.into(),
        scopes: ["books:read", "books:write", "books:post"]
            .map(String::from)
            .to_vec(),
        created: "2026-11-01T09:00:00Z".into(),
    }
}

fn roster(assistants: Vec<Assistant>, tokens: Vec<TokenRow>) -> Result<Roster, String> {
    Ok(Roster {
        assistants,
        tokens,
        ..Roster::default()
    })
}

fn asking(id: &str, name: &str, known_host: bool) -> WebRequest {
    WebRequest {
        id: id.into(),
        book: "alpha".into(),
        client_name: name.into(),
        known_host,
        code: format!("482 {}", 100 + id.len()),
        redirect: "https://claude.ai/api/mcp/auth_callback".into(),
        redirect_host: "claude.ai".into(),
        from: "203.0.113.9".into(),
        wants_post: false,
        expires_in_secs: 240,
    }
}

fn with_pending(owner: &Fake, pending: Vec<WebRequest>, approvals: Vec<WebApproval>) {
    owner.answer(Ok(Roster {
        web_pending: pending,
        web_approvals: approvals,
        ..Roster::default()
    }));
}

/// The three states are three different shapes, whatever the colour (plugs
/// apart, plugs together, and an arc that is drawn, not a glyph).
#[test]
fn the_three_states_are_three_different_shapes() {
    let w = World::new(&[("alpha", "Wanderland Labs")]);
    assert!(w.source("alpha").data_dir.exists());
    let owner = Fake::new();
    with_pending(&owner, vec![asking("p_1", "Claude", true)], vec![]);
    assert_eq!(owner.serve_roster().unwrap().web_pending.len(), 1);
    owner.answer(roster(
        vec![session(
            "alpha",
            "agent",
            "claude-code",
            1,
            Some("books.post_entry"),
        )],
        vec![token("alpha", "agent")],
    ));
    assert_eq!(owner.serve_roster().unwrap().assistants.len(), 1);

    let (none, connected, working) = (
        Link::None.glyph(),
        Link::Connected.glyph(),
        Link::Working.glyph(),
    );
    assert!(none.is_some() && connected.is_some());
    assert_ne!(none, connected, "apart and together are two glyphs");
    assert_eq!(working, None, "working is an arc, drawn, and no glyph");
    assert_eq!(
        Link::Unknown.glyph(),
        None,
        "nothing is drawn when not known"
    );
    let _ = now();
    let _ = owner.said();
}

#[cfg(feature = "gpui-tests")]
#[path = "support/gpui_owner.rs"]
mod gpui_owner;
#[cfg(feature = "gpui-tests")]
#[path = "support/gpui.rs"]
mod gpui_support;

#[cfg(feature = "gpui-tests")]
fn start_sized<'a>(
    cx: &'a mut gpui::TestAppContext,
    w: &World,
    ids: &[&str],
    owner: &Arc<Fake>,
    dark: bool,
    size_: gpui::Size<gpui::Pixels>,
) -> (
    gpui::Entity<ledger_gui::ui::WbApp>,
    &'a mut gpui::VisualTestContext,
) {
    use ledger_gui::Start;
    use ledger_gui::ui::Launch;
    use ledger_gui::ui::lifecycle::Kept;
    use ledger_gui::ui::theme::Mode;

    let kept = Kept::in_memory([
        (ledger_gui::app::open_key(&w.root), ids.join(",")),
        ("first_connect_done".to_string(), "1".to_string()),
        ("dark".to_string(), dark.to_string()),
    ]);
    let for_app: Arc<dyn Owner> = owner.clone();
    let (view, cx) = gpui_owner::open_kept(
        cx,
        Launch::Start(Start::Restore {
            root: w.root.clone(),
            fallback: w.source(ids[0]),
        }),
        Some(for_app),
        kept,
        size_,
    );
    view.update(cx, |app, cx| {
        app.set_now(now());
        if dark {
            app.set_mode(Mode::Dark, cx);
        }
    });
    gpui_owner::wait_books(&view, cx);
    (view, cx)
}

#[cfg(feature = "gpui-tests")]
fn start<'a>(
    cx: &'a mut gpui::TestAppContext,
    w: &World,
    ids: &[&str],
    owner: &Arc<Fake>,
) -> (
    gpui::Entity<ledger_gui::ui::WbApp>,
    &'a mut gpui::VisualTestContext,
) {
    use gpui::{px, size};
    start_sized(cx, w, ids, owner, false, size(px(1280.0), px(2200.0)))
}

#[cfg(feature = "gpui-tests")]
fn refresh(view: &gpui::Entity<ledger_gui::ui::WbApp>, cx: &mut gpui::VisualTestContext) {
    gpui_owner::pump_until(view, cx, "server up", |app| app.serving().is_up());
    gpui_owner::refresh_connections(view, cx, Some(now()));
}

#[cfg(feature = "gpui-tests")]
fn links(
    view: &gpui::Entity<ledger_gui::ui::WbApp>,
    cx: &mut gpui::VisualTestContext,
) -> Vec<Link> {
    view.read_with(cx, |app, _| {
        (0..app.tabs().len())
            .map(|i| app.status_of(i).link)
            .collect()
    })
}

// ---- 1: the three states ----------------------------------------------------

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn each_state_is_read_from_the_servers_answer_and_is_the_companys_own(
    cx: &mut gpui::TestAppContext,
) {
    let w = World::new(&[("alpha", "Wanderland Labs"), ("beta", "Fernhill Studio")]);
    let owner = Fake::new();
    owner.answer(roster(vec![], vec![]));
    let (view, cx) = start(cx, &w, &["alpha", "beta"], &owner);
    refresh(&view, cx);

    // No assistant: said in words, and what to do.
    assert_eq!(links(&view, cx), [Link::None, Link::None]);
    let a = view.read_with(cx, |app, _| app.status_of(0));
    assert_eq!(a.word(), "No assistant connected");
    assert!(gpui_support::a11y_tree(cx).has_label("No assistant connected"));

    // One connected to alpha, idle: its name, and the last thing done.
    owner.answer(roster(
        vec![session(
            "alpha",
            "agent",
            "claude-code",
            0,
            Some("books.post_entry"),
        )],
        vec![token("alpha", "agent")],
    ));
    refresh(&view, cx);
    assert_eq!(
        links(&view, cx),
        [Link::Connected, Link::None],
        "beta is its own"
    );
    let a = view.read_with(cx, |app, _| app.status_of(0));
    assert_eq!(a.word(), "Claude Code connected");
    assert!(gpui_support::bounds(cx, "working-arc").is_none());
    assert!(gpui_support::a11y_tree(cx).has_label("Claude Code connected"));

    // A call running: working.
    owner.answer(roster(
        vec![session(
            "alpha",
            "agent",
            "claude-code",
            1,
            Some("books.post_entry"),
        )],
        vec![token("alpha", "agent")],
    ));
    refresh(&view, cx);
    assert_eq!(links(&view, cx)[0], Link::Working);
    let a = view.read_with(cx, |app, _| app.status_of(0));
    assert_eq!(a.word(), "Claude Code is working");
    gpui_support::require_bounds(cx, "working-arc");

    // Two programs on one company.
    owner.answer(roster(
        vec![
            session("alpha", "agent", "claude-code", 0, None),
            session("alpha", "codex", "codex-mcp-client", 0, None),
        ],
        vec![],
    ));
    refresh(&view, cx);
    assert_eq!(
        view.read_with(cx, |app, _| app.status_of(0).word()),
        "Claude Code and Codex connected"
    );
}

/// WB-assist-1: the top bar's assistant control is one 32x32 icon, in one
/// place, whatever the state, the assistant's name, its last action or the
/// width; only the working state moves, and nothing moves at idle.
#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn the_assistant_button_is_one_icon_that_stays_put_in_every_state_name_and_width(
    cx: &mut gpui::TestAppContext,
) {
    use gpui::{Bounds, Pixels, px};

    let w = World::new(&[("alpha", "Wanderland Labs")]);
    let owner = Fake::new();
    let (view, cx) = start(cx, &w, &["alpha"], &owner);
    gpui_owner::pump_until(&view, cx, "server up", |app| app.serving().is_up());
    let long = "an-extremely-long-assistant-program-name-that-goes-on-and-on-forever";
    let one = |name: &str, running, last| {
        roster(
            vec![session("alpha", "agent", name, running, last)],
            vec![token("alpha", "agent")],
        )
    };
    // (answer, words, mark that must be drawn, working arc drawn)
    let known = [
        (
            roster(vec![], vec![]),
            "No assistant connected",
            None,
            false,
        ),
        (
            one("claude-code", 0, Some("books.post_entry")),
            "Claude Code connected",
            None,
            false,
        ),
        (
            one("claude-code", 1, Some("books.backup")),
            "Claude Code is working",
            None,
            true,
        ),
        (
            one(long, 0, None),
            &format!("{long} connected"),
            None,
            false,
        ),
        (
            one(long, 1, Some("books.backup")),
            &format!("{long} is working"),
            None,
            true,
        ),
        (
            Err("the books server didn't answer".into()),
            "Checking for assistants",
            Some("assistant-checking"),
            false,
        ),
    ];
    let mut cases = 0;
    let mut frames = Vec::new();
    for (width, height) in [(360.0, 400.0), (820.0, 640.0), (1280.0, 800.0)] {
        gpui_support::resize_scaled(cx, width, height, 1.0);
        let mut first: Option<[Bounds<Pixels>; 3]> = None;
        let mut tab: Option<Bounds<Pixels>> = None;
        for (answer, words, mark, arc) in &known {
            owner.answer(answer.clone());
            refresh(&view, cx);
            let still = [
                gpui_support::require_bounds(cx, "assistant-chip"),
                gpui_support::require_bounds(cx, "search"),
                gpui_support::require_bounds(cx, "reload"),
            ];
            let chip = still[0];
            assert_eq!(chip.size, gpui::size(px(32.0), px(32.0)), "{width} {words}");
            let bar = gpui_support::require_bounds(cx, "top-bar");
            assert_eq!(bar.size.height, px(52.0));
            assert!(chip.top() >= bar.top() && chip.bottom() <= bar.bottom());
            assert_eq!(chip.top() - bar.top(), px(9.0), "{width} {words}");
            assert!(chip.right() <= px(width), "{width} {words}");
            assert_eq!(*first.get_or_insert(still), still, "{width}: {words} moved");
            let m = gpui_support::require_bounds(cx, "tab-mark-0");
            assert_eq!(m.size, gpui::size(px(14.), px(14.)));
            assert_eq!(*tab.get_or_insert(m), m, "{width}: tab mark moved");
            assert_eq!(
                gpui_support::bounds(cx, "working-arc").is_some(),
                *arc,
                "{width} {words}: only work moves"
            );
            assert_eq!(
                gpui_support::bounds(cx, "assistant-checking").is_some(),
                *mark == Some("assistant-checking"),
                "{width} {words}"
            );
            let tree = gpui_support::a11y_tree(cx);
            let node = tree.by_element_id("assistant-chip").expect("chip in tree");
            assert_eq!(node.label.as_deref(), Some(*words));
            let said = node.description.clone().unwrap_or_default();
            assert!(said.starts_with(*words), "{said}");
            assert!(said.contains("Click to open Assistants"), "{said}");
            for stale in ["ago", "Last", "Posted", "backup"] {
                assert!(!said.contains(stale), "{width}: {said}");
            }
            cases += 1;
        }
        frames.push(first.unwrap());
    }

    // The server is gone: a mark of its own, in the same place.
    *owner.exited.lock().unwrap() = Some("The books server stopped".into());
    gpui_owner::pump_until(&view, cx, "exited noticed", |app| app.status_of(0).down);
    for (i, (width, height)) in [(360.0, 400.0), (820.0, 640.0), (1280.0, 800.0)]
        .into_iter()
        .enumerate()
    {
        gpui_support::resize_scaled(cx, width, height, 1.0);
        let chip = gpui_support::require_bounds(cx, "assistant-chip");
        // The notice that says why sits above the bar and moves it down as a
        // whole; the button does not move within the bar.
        let bar = gpui_support::require_bounds(cx, "top-bar");
        let was = frames[i][0];
        assert_eq!(chip.size, was.size);
        assert_eq!(chip.left(), was.left(), "{width}: down moved the chip");
        assert_eq!(bar.size.height, px(52.0));
        assert_eq!(
            chip.top() - bar.top(),
            px(9.0),
            "{width}: down moved the chip"
        );
        gpui_support::require_bounds(cx, "assistant-down");
        assert!(gpui_support::bounds(cx, "assistant-checking").is_none());
        assert!(gpui_support::bounds(cx, "working-arc").is_none());
        let tree = gpui_support::a11y_tree(cx);
        let said = tree
            .by_element_id("assistant-chip")
            .and_then(|n| n.description.clone())
            .unwrap_or_default();
        assert!(said.contains("Assistants can't connect now"), "{said}");
        assert!(said.contains("Click to open Assistants"), "{said}");
        cases += 1;
    }
    assert_eq!(cases, 3 * known.len() + 3);

    cx.update(|window, cx| window.focus_next(cx));
    cx.run_until_parked();
    gpui_support::keystrokes(cx, "enter");
    // GPUI activates a button on release. simulate_keystrokes sends only key down.
    let keystroke =
        cx.update(|_, cx| gpui::Keystroke::parse_with_os("enter", cx.platform_info().os).unwrap());
    cx.simulate_event(gpui::KeyUpEvent { keystroke });
    cx.run_until_parked();
    assert_eq!(
        gpui_support::route(&view, cx),
        ledger_gui::nav::Route::Connect,
        "keyboard activation opens Assistants"
    );
    gpui_support::mouse_back(cx, "page-scroll");
    assert_eq!(
        gpui_support::route(&view, cx),
        ledger_gui::nav::Route::Overview
    );
    gpui_support::click(cx, "assistant-chip");
    assert_eq!(
        gpui_support::route(&view, cx),
        ledger_gui::nav::Route::Connect
    );
}

// ---- 2: slow, gone, silent -------------------------------------------------

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn a_slow_server_is_never_waited_for_and_one_request_is_out_at_a_time(
    cx: &mut gpui::TestAppContext,
) {
    let w = World::new(&[("alpha", "Wanderland Labs")]);
    let owner = Fake::new();
    owner.close_gate();
    owner.answer(roster(
        vec![session("alpha", "agent", "claude-code", 0, None)],
        vec![],
    ));
    let (view, cx) = start(cx, &w, &["alpha"], &owner);
    gpui_owner::pump_until(&view, cx, "server up", |app| app.serving().is_up());

    let frames = Instant::now();
    for _ in 0..10 {
        cx.executor().advance_clock(Duration::from_millis(600));
        view.update(cx, |app, cx| {
            let _ = app.drive_connections(false, cx);
            app.pump(cx);
        });
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
    }
    assert!(
        frames.elapsed() < Duration::from_secs(10),
        "frames did not wait for the server: {:?}",
        frames.elapsed()
    );

    // Not known, said so and not guessed; one request, still out.
    assert_eq!(links(&view, cx), [Link::Unknown]);
    assert!(view.read_with(cx, |app, _| app.connections().is_asking()));
    gpui_owner::wait_until("the request began", || *owner.asked.lock().unwrap() >= 1);
    assert_eq!(
        *owner.asked.lock().unwrap(),
        1,
        "never a second one beside it"
    );

    // Answered at last: known.
    owner.open_gate();
    gpui_owner::pump_until(&view, cx, "gate answered", |app| {
        !app.connections().is_asking()
    });
    assert_eq!(links(&view, cx), [Link::Connected]);
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn a_server_that_is_gone_or_refuses_is_not_known_and_the_window_goes_on(
    cx: &mut gpui::TestAppContext,
) {
    use ledger_gui::nav::Route;

    let w = World::new(&[("alpha", "Wanderland Labs")]);
    let owner = Fake::new();
    owner.answer(Err("the books server didn't answer (BrokenPipe)".into()));
    let (view, cx) = start(cx, &w, &["alpha"], &owner);
    refresh(&view, cx);
    assert_eq!(links(&view, cx), [Link::Unknown]);
    assert!(view.read_with(cx, |app, _| app.connections().trouble().is_some()));

    // The server exits on its own: said as down, still drawing.
    *owner.exited.lock().unwrap() = Some("The books server stopped".into());
    gpui_owner::pump_until(&view, cx, "exited noticed", |app| app.status_of(0).down);
    let chip_desc = gpui_support::a11y_tree(cx)
        .by_element_id("assistant-chip")
        .and_then(|n| n.description.clone());
    assert!(
        chip_desc
            .as_deref()
            .is_some_and(|d| d.contains("Assistants can't connect now")),
        "{chip_desc:?}"
    );

    // The company's own pages still draw.
    view.update(cx, |app, cx| app.go(Route::Transactions, cx));
    cx.run_until_parked();
    assert_eq!(gpui_support::route(&view, cx), Route::Transactions);
    gpui_support::require_bounds(cx, "transactions");
    assert!(gpui_support::a11y_tree(cx).has_label_containing("Transactions"));
}

// ---- 3: Ask your assistant ---------------------------------------------------

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn tabs_and_requests_identify_fresh_and_same_name_books(cx: &mut gpui::TestAppContext) {
    use ledger_gui::nav::Route;

    let w = World::new(&[
        ("north", "Juniper Studio"),
        ("south", "Juniper Studio"),
        ("studio", "studio"),
    ]);
    let root = Root::find(Some(&w.root)).unwrap();
    for id in ["studio-sample", "rental-sample"] {
        root.create_book(&BookId::parse(id).unwrap(), Currency::USD)
            .unwrap();
    }
    let ids = ["studio-sample", "rental-sample", "north", "south", "studio"];
    let owner = Fake::new();
    owner.answer(roster(vec![], vec![]));
    let (view, cx) = start(cx, &w, &ids, &owner);
    refresh(&view, cx);
    gpui_owner::pump_until(&view, cx, "all five books loaded", |app| {
        app.tabs().len() == ids.len() && app.tabs().iter().all(|t| t.books.is_some())
    });
    for (i, (label, report_name)) in [
        ("studio-sample", "Unnamed company"),
        ("rental-sample", "Unnamed company"),
        ("Juniper Studio · north", "Juniper Studio"),
        ("Juniper Studio · south", "Juniper Studio"),
        ("studio", "studio"),
    ]
    .into_iter()
    .enumerate()
    {
        let tab = format!("tab-{i}");
        gpui_support::click(cx, &tab);
        view.update(cx, |app, cx| app.go(Route::Transactions, cx));
        cx.run_until_parked();
        let tree = gpui_support::a11y_tree(cx);
        assert_eq!(
            tree.by_element_id(&tab).and_then(|n| n.label.as_deref()),
            Some(label)
        );
        view.read_with(cx, |app, _| {
            assert_eq!(app.window_title(), format!("{label} — Wanderbooks"));
            assert_eq!(
                app.tabs()[i].books.as_ref().unwrap().company_name(),
                report_name
            );
        });
        gpui_support::click(cx, "ask-assistant");
        assert_eq!(
            gpui_owner::clipboard_text(cx),
            Some(format!(
                "In my Wanderbooks books for {label}, please record a new transaction."
            ))
        );
    }
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn ask_your_assistant_copies_one_ready_sentence(cx: &mut gpui::TestAppContext) {
    use ledger_gui::nav::Route;

    let w = World::new(&[("alpha", "Wanderland Labs")]);
    let owner = Fake::new();
    owner.answer(roster(vec![], vec![]));
    let (view, cx) = start(cx, &w, &["alpha"], &owner);
    refresh(&view, cx);

    view.update(cx, |app, cx| app.go(Route::Transactions, cx));
    cx.run_until_parked();
    let below = gpui_support::require_bounds(cx, "transactions");
    gpui_support::click(cx, "ask-assistant");
    assert_eq!(
        gpui_owner::clipboard_text(cx).as_deref(),
        Some(
            "In my Wanderbooks books for Wanderland Labs · alpha, please record a new transaction."
        )
    );
    gpui_support::require_bounds(cx, "asked");
    assert_eq!(
        gpui_support::require_bounds(cx, "transactions"),
        below,
        "the feedback is a popover: the page does not move"
    );
    // With none connected it says so, and where to connect one.
    gpui_support::require_bounds(cx, "asked-connect");
    assert_eq!(
        gpui_support::a11y_tree(cx)
            .by_element_id("asked-connect")
            .and_then(|n| n.label.as_deref()),
        Some("Connect an assistant")
    );
    gpui_support::click(cx, "asked-connect");
    assert_eq!(gpui_support::route(&view, cx), Route::Connect);

    // With one connected, only what was copied.
    owner.answer(roster(
        vec![session("alpha", "agent", "claude-code", 0, None)],
        vec![],
    ));
    refresh(&view, cx);
    view.update(cx, |app, cx| app.go(Route::Receivables, cx));
    cx.run_until_parked();
    gpui_support::click(cx, "ask-assistant");
    assert_eq!(
        gpui_owner::clipboard_text(cx).as_deref(),
        Some("In my Wanderbooks books for Wanderland Labs · alpha, please create a new invoice.")
    );
    gpui_support::require_bounds(cx, "asked");
    assert!(gpui_support::bounds(cx, "asked-connect").is_none());
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn a_window_with_no_server_offers_no_assistant(cx: &mut gpui::TestAppContext) {
    use gpui::{px, size};
    use ledger_gui::Start;
    use ledger_gui::nav::Route;
    use ledger_gui::ui::Launch;

    let w = World::new(&[("alpha", "Wanderland Labs")]);
    let (view, cx) = gpui_owner::open_launch(
        cx,
        Launch::Start(Start::Only(w.source("alpha"))),
        None,
        size(px(1280.0), px(800.0)),
    );
    gpui_owner::wait_books(&view, cx);
    view.update(cx, |app, cx| app.go(Route::Transactions, cx));
    cx.run_until_parked();
    assert!(gpui_support::bounds(cx, "ask-assistant").is_none());
    assert!(gpui_support::bounds(cx, "assistant-chip").is_none());
    assert!(!gpui_support::a11y_tree(cx).has_label_containing("No assistant connected"));
}

// ---- 4: the Connect page ---------------------------------------------------

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn the_top_bar_state_opens_the_connect_page_which_lists_and_revokes(cx: &mut gpui::TestAppContext) {
    use ledger_gui::nav::Route;

    let w = World::new(&[("alpha", "Wanderland Labs")]);
    let owner = Fake::new();
    owner.answer(roster(
        vec![session(
            "alpha",
            "agent",
            "claude-code",
            0,
            Some("books.draft_entry"),
        )],
        vec![token("alpha", "agent"), token("alpha", "web")],
    ));
    let (view, cx) = start(cx, &w, &["alpha"], &owner);
    refresh(&view, cx);

    gpui_support::click(cx, "assistant-chip");
    assert_eq!(gpui_support::route(&view, cx), Route::Connect);

    // A row per tool, and the keys with who is on each.
    for sel in [
        "tool-claude",
        "tool-codex",
        "tool-another",
        "connection-0",
        "connection-1",
    ] {
        gpui_support::require_bounds(cx, sel);
    }
    view.read_with(cx, |app, _| {
        let status = app.status_of(0);
        let rows = status.connections();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].name, "agent");
        assert!(
            ledger_gui::connections::describe(rows[0].sessions[0], status.now)
                .contains("Claude Code 2.1, connected 30 minutes ago")
        );
        assert_eq!(rows[1].name, "web");
        assert_eq!(
            rows[1].may(),
            "Can read the books, draft entries and post them"
        );
    });

    // The exact command for a tool with no button of its own, and for
    // Claude Code once its by-hand part is opened.
    gpui_support::click(cx, "cmd-another-copy");
    assert_eq!(
        gpui_owner::clipboard_text(cx).as_deref(),
        Some("/opt/wanderbooks mcp --book alpha")
    );
    gpui_support::click(cx, "by-hand-claude");
    gpui_support::click(cx, "cmd-claude-copy");
    assert_eq!(
        gpui_owner::clipboard_text(cx).as_deref(),
        Some("claude mcp add --scope user wanderbooks-alpha -- /opt/wanderbooks mcp --book alpha")
    );

    // Revoke asks once, and does nothing until it is said again.
    gpui_support::click(cx, "revoke-0");
    gpui_support::require_bounds(cx, "revoke-yes-0");
    assert!(!owner.said().iter().any(|s| s.starts_with("revoke")));
    gpui_support::click(cx, "revoke-keep-0");
    assert!(gpui_support::bounds(cx, "revoke-yes-0").is_none());
    assert!(!owner.said().iter().any(|s| s.starts_with("revoke")));
    gpui_support::click(cx, "revoke-0");
    gpui_support::click(cx, "revoke-yes-0");
    gpui_owner::wait_until("the revoke ran", || {
        owner.said().contains(&"revoke alpha agent".to_string())
    });
    gpui_owner::drive_until(&view, cx, "the key is gone", |app| {
        app.tab().is_some_and(|t| t.pages.connect.said().is_some())
            && app.status_of(0).tokens.iter().all(|t| t.name != "agent")
    });
    gpui_support::require_bounds(cx, "connection-0");
    assert!(gpui_support::bounds(cx, "connection-1").is_none());
    assert_eq!(
        view.read_with(cx, |app, _| app
            .status_of(0)
            .tokens
            .iter()
            .map(|t| t.name.clone())
            .collect::<Vec<_>>()),
        ["web"]
    );
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn the_connect_buttons_do_what_connect_does(cx: &mut gpui::TestAppContext) {
    use ledger_gui::nav::Route;

    let w = World::new(&[("alpha", "Wanderland Labs")]);
    let owner = Fake::new();
    owner.answer(roster(vec![], vec![]));
    let (view, cx) = start(cx, &w, &["alpha"], &owner);
    refresh(&view, cx);
    view.update(cx, |app, cx| app.go(Route::Connect, cx));
    cx.run_until_parked();

    gpui_support::click(cx, "connect-codex");
    gpui_owner::wait_until("connect ran", || {
        owner.said().contains(&"connect codex alpha".to_string())
    });
    gpui_owner::pump_until(&view, cx, "the page is idle after Codex", |app| {
        let st = &app.tab().unwrap().pages.connect;
        st.said().is_some() && !st.busy()
    });
    assert!(gpui_support::a11y_tree(cx).has_label_containing("Codex reaches the books."));

    gpui_support::click(cx, "connect-claude");
    gpui_owner::wait_until("connect ran for Claude Code", || {
        owner.said().contains(&"connect claude alpha".to_string())
    });
    gpui_owner::pump_until(&view, cx, "the page is idle after Claude", |app| {
        !app.tab().unwrap().pages.connect.busy()
    });

    gpui_support::click(cx, "make-key");
    gpui_owner::wait_until("the key was made", || {
        owner.said().contains(&"key alpha".to_string())
    });
}

/// WB-pkg-5: the "Claude desktop app" row makes the extension for this
/// company through the owner, then says in words what to do with the file.
#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn the_claude_desktop_row_makes_the_extension_and_says_what_to_do_next(
    cx: &mut gpui::TestAppContext,
) {
    use ledger_gui::nav::Route;

    let w = World::new(&[("alpha", "Wanderland Labs")]);
    let owner = Fake::new();
    owner.answer(roster(vec![], vec![]));
    let (view, cx) = start(cx, &w, &["alpha"], &owner);
    refresh(&view, cx);
    view.update(cx, |app, cx| app.go(Route::Connect, cx));
    cx.run_until_parked();

    gpui_support::require_bounds(cx, "tool-desktop");
    gpui_support::require_bounds(cx, "make-extension");
    assert_eq!(
        gpui_support::a11y_tree(cx)
            .by_element_id("make-extension")
            .and_then(|n| n.label.as_deref()),
        Some("Make the Claude extension")
    );
    assert!(
        gpui_support::bounds(cx, "show-extension").is_none(),
        "nothing is made yet"
    );
    gpui_support::click(cx, "make-extension");
    gpui_owner::wait_until("the extension was made", || {
        owner
            .said()
            .contains(&"extension alpha Wanderland Labs".to_string())
    });
    gpui_owner::pump_until(&view, cx, "it said what came of it", |app| {
        app.tab().unwrap().pages.connect.said().is_some()
    });
    let tree = gpui_support::a11y_tree(cx);
    for words in [
        "wanderbooks-alpha.mcpb",
        "Settings",
        "Extensions",
        "Install Extension",
        "Keep Wanderbooks open",
    ] {
        assert!(
            tree.has_label_containing(words),
            "{words} is said on the page"
        );
    }
    gpui_support::require_bounds(cx, "show-extension");
}

// ---- 5: the warning before a close ---------------------------------------------

#[cfg(feature = "gpui-tests")]
fn connected_alpha(owner: &Fake) {
    owner.answer(roster(
        vec![session("alpha", "agent", "claude-code", 1, None)],
        vec![token("alpha", "agent")],
    ));
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn closing_the_window_with_an_assistant_connected_warns_and_then_closes_if_confirmed(
    cx: &mut gpui::TestAppContext,
) {
    use ledger_gui::ui::lifecycle::Dialog;

    let w = World::new(&[("alpha", "Wanderland Labs"), ("beta", "Fernhill Studio")]);
    let owner = Fake::new();
    *owner.stop_takes.lock().unwrap() = Duration::from_millis(400);
    connected_alpha(&owner);
    let (view, cx) = start(cx, &w, &["alpha", "beta"], &owner);
    refresh(&view, cx);

    assert!(!cx.simulate_close());
    assert_eq!(
        view.read_with(cx, |app, _| app.dialog().clone()),
        Dialog::WarnWindow(vec![(
            "Wanderland Labs · alpha".to_string(),
            "Claude Code is working".to_string()
        )])
    );
    let tree = gpui_support::a11y_tree(cx);
    assert!(tree.has_label("Assistants are connected"));
    // Only the company that has one is named; the books are not closing.
    assert!(!tree.has_label_containing("Fernhill Studio · beta:"));
    assert!(!tree.has_label("Closing your books"));
    assert!(!owner.said().contains(&"stop".to_string()));

    // Keep it open: nothing closes, and nothing is up.
    gpui_support::click(cx, "dialog-keep");
    assert_eq!(
        view.read_with(cx, |app, _| app.dialog().clone()),
        Dialog::Off
    );
    assert!(!owner.said().contains(&"stop".to_string()));

    // Asked again, and confirmed: the books close, in view, with no second
    // dialog beside it.
    assert!(!cx.simulate_close());
    assert!(matches!(
        view.read_with(cx, |app, _| app.dialog().clone()),
        Dialog::WarnWindow(_)
    ));
    gpui_support::click(cx, "dialog-close");
    gpui_owner::pump_until(&view, cx, "the close began", |app| {
        app.serving().is_closing()
    });
    assert_eq!(
        view.read_with(cx, |app, _| app.dialog().clone()),
        Dialog::Closing
    );
    let tree = gpui_support::a11y_tree(cx);
    assert!(tree.has_label_containing("Closing your books"));
    assert!(!tree.has_label("Assistants are connected"));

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
        owner.said().iter().filter(|s| *s == "stop").count(),
        1,
        "{:?}",
        owner.said()
    );
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn closing_the_window_with_no_assistant_connected_does_not_warn(cx: &mut gpui::TestAppContext) {
    use ledger_gui::ui::lifecycle::Dialog;

    let w = World::new(&[("alpha", "Wanderland Labs")]);
    let owner = Fake::new();
    owner.answer(roster(vec![], vec![token("alpha", "agent")]));
    let (view, cx) = start(cx, &w, &["alpha"], &owner);
    refresh(&view, cx);

    assert!(!cx.simulate_close());
    assert_eq!(
        view.read_with(cx, |app, _| app.dialog().clone()),
        Dialog::Closing
    );
    assert!(!gpui_support::a11y_tree(cx).has_label("Assistants are connected"));
    gpui_owner::pump_until(&view, cx, "the close began", |app| {
        app.serving().is_closing() || app.serving().is_closed()
    });
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn a_server_that_does_not_answer_does_not_hold_a_close(cx: &mut gpui::TestAppContext) {
    use ledger_gui::ui::lifecycle::Dialog;

    let w = World::new(&[("alpha", "Wanderland Labs")]);
    let owner = Fake::new();
    owner.close_gate();
    let (view, cx) = start(cx, &w, &["alpha"], &owner);
    gpui_owner::pump_until(&view, cx, "server up", |app| app.serving().is_up());
    assert_eq!(links(&view, cx), [Link::Unknown]);

    assert!(!cx.simulate_close());
    assert_eq!(
        view.read_with(cx, |app, _| app.dialog().clone()),
        Dialog::Closing,
        "it cannot be told"
    );
    owner.open_gate();
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn closing_a_tab_with_an_assistant_connected_warns_and_only_then(cx: &mut gpui::TestAppContext) {
    use ledger_gui::ui::lifecycle::Dialog;

    let w = World::new(&[("alpha", "Wanderland Labs"), ("beta", "Fernhill Studio")]);
    let owner = Fake::new();
    connected_alpha(&owner);
    let (view, cx) = start(cx, &w, &["alpha", "beta"], &owner);
    refresh(&view, cx);

    // Beta has none: its tab closes at once.
    gpui_support::click(cx, "tab-close-1");
    assert_eq!(view.read_with(cx, |app, _| app.tabs().len()), 1);
    assert_eq!(
        view.read_with(cx, |app, _| app.dialog().clone()),
        Dialog::Off
    );

    // Alpha has one: asked first.
    gpui_support::click(cx, "tab-close-0");
    assert!(matches!(
        view.read_with(cx, |app, _| app.dialog().clone()),
        Dialog::WarnTab(..)
    ));
    assert!(gpui_support::a11y_tree(cx).has_label("Close Wanderland Labs · alpha?"));
    assert_eq!(view.read_with(cx, |app, _| app.tabs().len()), 1);

    gpui_support::click(cx, "dialog-keep");
    assert_eq!(view.read_with(cx, |app, _| app.tabs().len()), 1);
    assert_eq!(
        view.read_with(cx, |app, _| app.dialog().clone()),
        Dialog::Off
    );

    gpui_support::click(cx, "tab-close-0");
    gpui_support::click(cx, "dialog-close");
    assert_eq!(view.read_with(cx, |app, _| app.tabs().len()), 0);
    gpui_owner::wait_until("the company closed in the server", || {
        owner.said().contains(&"close alpha".to_string())
    });
}

// ---- 6: how it looks in GPUI (light/dark, with/without dock) ------------------

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn the_state_marks_the_top_bar_and_the_pages_render_cleanly(cx: &mut gpui::TestAppContext) {
    use gpui::{px, size};
    use ledger_gui::nav::Route;

    let w = World::new(&[
        ("alpha", "Wanderland Labs LLC"),
        ("beta", "Fernhill Studio"),
        ("gamma", "Oak & Ash Carpentry"),
    ]);
    let owner = Fake::new();
    owner.answer(roster(
        vec![
            session("alpha", "agent", "claude-code", 1, Some("books.post_entry")),
            session(
                "gamma",
                "agent",
                "codex-mcp-client",
                0,
                Some("books.draft_entry"),
            ),
        ],
        vec![token("alpha", "agent"), token("gamma", "agent")],
    ));

    for with_dock in [true, false] {
        if with_dock && !ledger_gui::dock::offered() {
            continue;
        }
        let _held_back = (!with_dock).then(ledger_gui::dock::pretend_not_offered);
        for dark in [false, true] {
            let (view, cx) = start_sized(
                cx,
                &w,
                &["alpha", "beta", "gamma"],
                &owner,
                dark,
                size(px(1280.0), px(800.0)),
            );
            refresh(&view, cx);
            assert_eq!(
                links(&view, cx),
                [Link::Working, Link::None, Link::Connected]
            );
            for i in 0..3 {
                let mark = gpui_support::require_bounds(cx, &format!("tab-mark-{i}"));
                assert!(mark.right() <= px(1280.0) && mark.bottom() <= px(800.0));
            }
            let tree = gpui_support::a11y_tree(cx);
            assert!(tree.has_label("Claude Code is working"));
            let chip = gpui_support::require_bounds(cx, "assistant-chip");
            assert!(chip.right() <= px(1280.0) && chip.bottom() <= px(800.0));

            view.update(cx, |app, cx| app.activate(1, cx));
            cx.run_until_parked();
            assert!(gpui_support::a11y_tree(cx).has_label("No assistant connected"));

            view.update(cx, |app, cx| app.activate(2, cx));
            cx.run_until_parked();
            assert!(gpui_support::a11y_tree(cx).has_label("Codex connected"));

            view.update(cx, |app, cx| app.go(Route::Connect, cx));
            cx.run_until_parked();
            assert!(gpui_support::bounds(cx, "unported").is_none());
            for sel in [
                "connect",
                "tool-claude",
                "tool-codex",
                "tool-another",
                "connections",
            ] {
                gpui_support::require_bounds(cx, sel);
            }

            view.update(cx, |app, cx| {
                app.activate(1, cx);
                app.go(Route::Receivables, cx);
            });
            cx.run_until_parked();
            gpui_support::click(cx, "ask-assistant");
            let asked = gpui_support::require_bounds(cx, "asked");
            assert!(asked.right() <= px(1280.0) && asked.bottom() <= px(800.0));
            gpui_support::require_bounds(cx, "asked-connect");
        }
    }
}

// ---- 7: a web assistant asks to connect (plan P15 D-83, unit B1) --------------

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn a_web_assistant_asking_is_put_to_the_person_over_any_page_in_plain_words(
    cx: &mut gpui::TestAppContext,
) {
    use ledger_gui::nav::Route;

    let w = World::new(&[("alpha", "Wanderland Labs")]);
    let owner = Fake::new();
    with_pending(&owner, vec![asking("p_1", "Claude", true)], vec![]);
    let (view, cx) = start(cx, &w, &["alpha"], &owner);
    refresh(&view, cx);

    // On the company's own page, not the Connect page.
    assert_ne!(gpui_support::route(&view, cx), Route::Connect);
    gpui_support::require_bounds(cx, "web-prompt");
    gpui_support::require_bounds(cx, "web-card-p_1");
    gpui_support::require_bounds(cx, "web-post-p_1");
    gpui_support::require_bounds(cx, "web-allow-p_1");
    gpui_support::require_bounds(cx, "web-deny-p_1");
    let tree = gpui_support::a11y_tree(cx);
    assert!(tree.has_label("An assistant wants to connect"));
    assert!(tree.has_label("Code 482 103"));
    assert!(tree.has_label("Also let it post entries"));
    assert!(tree.has_label("Allow"));
    assert!(tree.has_label("Don't allow"));
    let pending = view.read_with(cx, |app, _| app.status_of(0).web_pending);
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].redirect_host, "claude.ai");
    assert_eq!(pending[0].from, "203.0.113.9");
    assert_eq!(pending[0].client_name, "Claude");
    assert!(pending[0].known_host);
    for word in ["OAuth", "token", "MCP"] {
        assert!(
            !tree.raw.to_string().contains(word),
            "{word} is not a word for the person"
        );
    }

    // Nothing is decided by looking at it.
    assert!(!owner.said().iter().any(|s| s.starts_with("web_decide")));
    gpui_support::click(cx, "web-allow-p_1");
    gpui_owner::wait_until("the answer was given", || {
        owner
            .said()
            .contains(&"web_decide p_1 true false".to_string())
    });
    refresh(&view, cx);
    assert!(gpui_support::bounds(cx, "web-prompt").is_none());
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn refusing_and_allowing_with_posting_are_their_own_answers(cx: &mut gpui::TestAppContext) {
    let w = World::new(&[("alpha", "Wanderland Labs")]);
    let owner = Fake::new();
    with_pending(
        &owner,
        vec![asking("p_7", "Someone's assistant", false)],
        vec![],
    );
    let (view, cx) = start(cx, &w, &["alpha"], &owner);
    refresh(&view, cx);

    // An address that isn't a known vendor's keeps its unknown-host flag.
    gpui_support::require_bounds(cx, "web-card-p_7");
    assert!(!view.read_with(cx, |app, _| app.status_of(0).web_pending[0].known_host));
    gpui_support::click(cx, "web-deny-p_7");
    gpui_owner::wait_until("the refusal was given", || {
        owner
            .said()
            .contains(&"web_decide p_7 false false".to_string())
    });
    refresh(&view, cx);
    assert!(gpui_support::bounds(cx, "web-prompt").is_none());

    // Another asks; this time posting is ticked, then allowed.
    with_pending(&owner, vec![asking("p_8", "Claude", true)], vec![]);
    refresh(&view, cx);
    gpui_support::click(cx, "web-post-p_8");
    gpui_support::click(cx, "web-allow-p_8");
    gpui_owner::wait_until("the answer with posting was given", || {
        owner
            .said()
            .contains(&"web_decide p_8 true true".to_string())
    });
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn waiting_requests_each_show_their_own_code_and_only_a_few_are_drawn(
    cx: &mut gpui::TestAppContext,
) {
    let w = World::new(&[("alpha", "Wanderland Labs")]);
    let owner = Fake::new();
    let mut all = Vec::new();
    for (i, id) in ["p_a", "p_b", "p_c", "p_d", "p_e"].iter().enumerate() {
        let mut r = asking(id, "Claude", true);
        r.code = format!("{}{}{} 6{}{}", i, i, i, i, i);
        r.expires_in_secs = 100 + 10 * i as u64;
        all.push(r);
    }
    with_pending(&owner, all, vec![]);
    let (view, cx) = start(cx, &w, &["alpha"], &owner);
    refresh(&view, cx);

    // The newest three, each with its own code; the rest are counted.
    for (id, code) in [("p_e", "444 644"), ("p_d", "333 633"), ("p_c", "222 622")] {
        gpui_support::require_bounds(cx, &format!("web-card-{id}"));
        assert!(
            gpui_support::a11y_tree(cx).has_label_containing(&format!("Code {code}")),
            "{code}"
        );
    }
    for (id, code) in [("p_b", "111 611"), ("p_a", "000 600")] {
        assert!(gpui_support::bounds(cx, &format!("web-card-{id}")).is_none());
        assert!(
            !gpui_support::a11y_tree(cx).has_label_containing(&format!("Code {code}")),
            "{code}"
        );
    }
    assert_eq!(
        view.read_with(cx, |app, _| app.status_of(0).web_pending.len()),
        5
    );
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn a_request_that_ran_out_goes_away_and_posting_is_turned_on_and_off_on_the_connect_page(
    cx: &mut gpui::TestAppContext,
) {
    use ledger_gui::nav::Route;

    let w = World::new(&[("alpha", "Wanderland Labs")]);
    let owner = Fake::new();
    with_pending(&owner, vec![asking("p_2", "Claude", true)], vec![]);
    let (view, cx) = start(cx, &w, &["alpha"], &owner);
    refresh(&view, cx);
    gpui_support::require_bounds(cx, "web-prompt");

    // The server turned it away unanswered: it is not listed any more, and
    // the window never keeps what the server has dropped.
    with_pending(&owner, vec![], vec![]);
    refresh(&view, cx);
    assert!(gpui_support::bounds(cx, "web-prompt").is_none());

    // A connection that was allowed shows on the Connect page, with what
    // it may do, and the person raises and lowers it.
    with_pending(
        &owner,
        vec![],
        vec![WebApproval {
            id: "apr_1".into(),
            book: "alpha".into(),
            label: "Claude on the web".into(),
            token_id: "tok_1".into(),
            may_post: false,
            last_used: None,
        }],
    );
    refresh(&view, cx);
    view.update(cx, |app, cx| app.go(Route::Connect, cx));
    cx.run_until_parked();
    gpui_support::require_bounds(cx, "approval-0");
    gpui_support::require_bounds(cx, "approval-post-0");
    assert_eq!(
        gpui_support::a11y_tree(cx)
            .by_element_id("approval-post-0")
            .and_then(|n| n.label.as_deref()),
        Some("Let it post entries")
    );
    assert!(!view.read_with(cx, |app, _| app.status_of(0).web_approvals[0].may_post));

    gpui_support::click(cx, "approval-post-0");
    gpui_owner::wait_until("posting was turned on", || {
        owner
            .said()
            .contains(&"web_set_post apr_1 true".to_string())
    });
    refresh(&view, cx);
    assert!(view.read_with(cx, |app, _| app.status_of(0).web_approvals[0].may_post));
    assert_eq!(
        gpui_support::a11y_tree(cx)
            .by_element_id("approval-post-0")
            .and_then(|n| n.label.as_deref()),
        Some("Stop letting it post")
    );

    gpui_support::click(cx, "approval-post-0");
    gpui_owner::wait_until("posting was turned off", || {
        owner
            .said()
            .contains(&"web_set_post apr_1 false".to_string())
    });
}
