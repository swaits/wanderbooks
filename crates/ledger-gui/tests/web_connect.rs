//! The web half of the Connect page (plan P15 unit B3; WB-assist-6,
//! WB-app-6): the switch, the progress in plain words, the address with
//! Copy, the steps, every state the page can be in, and the page opening
//! by itself, once, for a person who has never connected an assistant.
//!
//! ```text
//! GOAL: a person with no technical background turns web assistants on,
//!       watches it get an address and a certificate in words, copies the
//!       address, follows steps that were tried (and is told plainly where
//!       none were), sees what is wrong in words with nothing lost
//!       locally, turns it off, and can get a new address after being
//!       asked; and a first run shows the Connect page once.
//! SOURCE: plan/p15-app-and-relay.md 3.3 ("Allow web assistants" per
//!         company, off by default; the address with Copy; the exact steps
//!         for Claude and for ChatGPT; the relay unreachable in words, with
//!         nothing lost locally; turning off keeps the name; a new address
//!         behind a confirmation), 5 (the plan's research: ChatGPT's two
//!         pages disagree, so no steps are written); WB-assist-6,
//!         WB-app-6.
//! INVARIANTS:
//!   1. Off by default: the switch is shown off, with no address and no
//!      steps, and an owner with no web assistants (`web_state` none)
//!      shows no switch at all.
//!   2. The switch calls the owner and nothing else; the state is the
//!      owner's, read every frame.
//!   3. The steps for Claude are exactly the three in `claude_steps`;
//!      ChatGPT and any other assistant are told "we haven't tested this
//!      yet", never given steps nobody tried.
//!   4. A problem that mends itself says the window and the local
//!      assistants are not affected; one that needs the person does not
//!      say that and says what to do.
//!   5. A new address is asked for twice: the first click only asks.
//!   6. The Connect page opens by itself once, when the window's server
//!      says no assistant was ever connected, and never again; with any
//!      key, session, approval or waiting request it does not open.
//!   7. Once it is connected, the three progress steps are one line,
//!      "Connected"; they are shown while connecting and when one is the
//!      trouble. The page does not say that nobody can read the traffic:
//!      the relay cannot, the assistant's own company reads what it is
//!      sent.
//! ```

use ledger_core::{AccountType, Currency};
use ledger_gui::connect::{CHATGPT_NOTE, OTHER_NOTE, Progress, claude_steps, web_progress};
use ledger_gui::data::Source;
use ledger_gui::owner::{Owner, RestorePlan, Roster, TokenRow, WebConnect, WebStep};
use ledger_store::root::{BookId, Root};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const CONNECTOR: &str =
    "https://k3j9x0q7m2z8c5v1b4n6a9s2d.ledger-accrual-tally-mint.wanderbooks.link/b/alpha/mcp";

struct World {
    _dir: tempfile::TempDir,
    root: PathBuf,
}

impl World {
    fn new(companies: &[(&str, &str)]) -> World {
        let dir = tempfile::Builder::new()
            .prefix("wb-gui-web-")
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

/// An owner that serves, has web assistants in whatever state a test sets,
/// and says what it was asked.
struct Web {
    state: Mutex<Option<WebConnect>>,
    roster: Mutex<Roster>,
    log: Mutex<Vec<String>>,
}

impl Web {
    fn new(state: Option<WebConnect>) -> Arc<Web> {
        Arc::new(Web {
            state: Mutex::new(state),
            roster: Mutex::new(Roster::default()),
            log: Mutex::new(vec![]),
        })
    }

    #[cfg(feature = "gpui-tests")]
    fn set(&self, s: WebConnect) {
        *self.state.lock().unwrap() = Some(s);
    }

    fn said(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }
}

impl Owner for Web {
    fn serves(&self) -> bool {
        true
    }
    fn serve_start(&self, _open: &[String]) -> Result<(), String> {
        Ok(())
    }
    fn serve_open(&self, _book: &str) -> Result<Option<String>, String> {
        Ok(None)
    }
    fn serve_close(&self, _book: &str) -> Result<Option<String>, String> {
        Ok(None)
    }
    fn serve_stop(&self) -> Result<Option<String>, String> {
        Ok(None)
    }
    fn serve_roster(&self) -> Result<Roster, String> {
        Ok(self.roster.lock().unwrap().clone())
    }
    fn command_line(&self, words: &[&str]) -> Result<String, String> {
        Ok(format!("wanderbooks {}", words.join(" ")))
    }
    fn web_state(&self, _book: &str) -> Option<WebConnect> {
        self.state.lock().unwrap().clone()
    }
    fn web_turn_on(&self, book: &str) -> Result<String, String> {
        self.log.lock().unwrap().push(format!("on {book}"));
        Ok("Web assistants are on.".into())
    }
    fn web_turn_off(&self, book: &str) -> Result<String, String> {
        self.log.lock().unwrap().push(format!("off {book}"));
        Ok("Web assistants are off.".into())
    }
    fn web_new_address(&self, book: &str) -> Result<String, String> {
        self.log.lock().unwrap().push(format!("new {book}"));
        Ok("Your new address is ready.".into())
    }
    fn new_books(&self, _id: &str, _currency: &str) -> Result<String, String> {
        Err("not here".into())
    }
    fn back_up_now(&self, _book: &str) -> Result<Vec<String>, String> {
        Err("not here".into())
    }
    fn plan_restore(
        &self,
        _source: &str,
        _id: Option<String>,
        _replace: bool,
        _passphrase: Option<ledger_gui::owner::Secret>,
    ) -> Result<RestorePlan, String> {
        Err("not here".into())
    }
    fn restore(&self, _plan: &RestorePlan) -> Result<Vec<String>, String> {
        Err("not here".into())
    }
    fn connect(
        &self,
        _agent: ledger_gui::owner::Agent,
        _book: &str,
    ) -> Result<Vec<String>, String> {
        Err("not here".into())
    }
    fn upgrade_format(&self, _book: &str, _passphrase: &str) -> Result<Vec<String>, String> {
        Err("not here".into())
    }
}

fn off() -> WebConnect {
    WebConnect {
        on: false,
        step: WebStep::Off,
        address: None,
        connector: None,
        words: "Web assistants are off.".into(),
        problem: None,
        needs_person: false,
        kept: false,
    }
}

fn on(step: WebStep) -> WebConnect {
    WebConnect {
        on: true,
        step,
        address: Some(CONNECTOR.trim_end_matches("/b/alpha/mcp").into()),
        connector: Some(CONNECTOR.into()),
        words: String::new(),
        problem: None,
        needs_person: false,
        kept: true,
    }
}

fn token() -> TokenRow {
    TokenRow {
        id: "t1".into(),
        book: "alpha".into(),
        name: "agent".into(),
        scopes: vec!["read".into()],
        created: "2026-11-01T09:00:00Z".into(),
    }
}

/// The progress words are one function: what is done, what is under way,
/// what waits.
#[test]
fn the_progress_steps_are_in_order() {
    use Progress::*;
    let p = |s| web_progress(s).map(|(_, p)| p);
    assert_eq!(p(WebStep::GettingAddress), [Now, Waiting, Waiting]);
    assert_eq!(p(WebStep::Connecting), [Now, Waiting, Waiting]);
    assert_eq!(p(WebStep::GettingCertificate), [Done, Now, Waiting]);
    assert_eq!(p(WebStep::Connected), [Done, Done, Done]);
    let words: Vec<_> = web_progress(WebStep::Connected).map(|(w, _)| w).to_vec();
    assert_eq!(
        words,
        ["Getting an address", "Getting a certificate", "Connected"]
    );
    assert_eq!(claude_steps().len(), 3);
    assert!(CHATGPT_NOTE.contains("We haven't tested this yet"));
    assert!(OTHER_NOTE.contains("we haven't tested these yet"));
    for text in claude_steps()
        .iter()
        .copied()
        .chain([CHATGPT_NOTE, OTHER_NOTE])
    {
        assert!(!text.contains("MCP"), "{text}");
    }
}

#[test]
fn web_fixture_owner_tracks_state_and_commands() {
    let w = World::new(&[("alpha", "Wanderland Labs")]);
    assert!(w.source("alpha").data_dir.exists());
    let owner = Web::new(Some(off()));
    assert!(!owner.web_state("alpha").unwrap().on);
    assert_eq!(
        owner.web_turn_on("alpha").unwrap(),
        "Web assistants are on."
    );
    assert_eq!(
        owner.web_new_address("alpha").unwrap(),
        "Your new address is ready."
    );
    assert_eq!(
        owner.web_turn_off("alpha").unwrap(),
        "Web assistants are off."
    );
    assert_eq!(owner.said(), ["on alpha", "new alpha", "off alpha"]);
    *owner.state.lock().unwrap() = Some(on(WebStep::Connected));
    assert_eq!(
        owner.web_state("alpha").unwrap().connector.as_deref(),
        Some(CONNECTOR)
    );
    owner.roster.lock().unwrap().tokens.push(token());
    assert_eq!(owner.serve_roster().unwrap().tokens.len(), 1);
}

#[cfg(feature = "gpui-tests")]
#[path = "support/gpui_owner.rs"]
mod gpui_owner;
#[cfg(feature = "gpui-tests")]
#[path = "support/gpui.rs"]
mod gpui_support;

#[cfg(feature = "gpui-tests")]
fn start<'a>(
    cx: &'a mut gpui::TestAppContext,
    w: &World,
    owner: &Arc<Web>,
    kept: &[(&str, &str)],
) -> (
    gpui::Entity<ledger_gui::ui::WbApp>,
    &'a mut gpui::VisualTestContext,
) {
    use gpui::{px, size};
    use ledger_gui::Start;
    use ledger_gui::ui::Launch;
    use ledger_gui::ui::lifecycle::Kept;

    let mut pairs: Vec<(String, String)> = kept
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    pairs.push((ledger_gui::app::open_key(&w.root), "alpha".into()));
    let for_app: Arc<dyn Owner> = owner.clone();
    let (view, cx) = gpui_owner::open_kept(
        cx,
        Launch::Start(Start::Restore {
            root: w.root.clone(),
            fallback: w.source("alpha"),
        }),
        Some(for_app),
        Kept::in_memory(pairs),
        size(px(1280.0), px(2600.0)),
    );
    let now = "2026-11-21T10:30:00Z".parse().unwrap();
    view.update(cx, |app, _| app.set_now(now));
    gpui_owner::wait_books(&view, cx);
    (view, cx)
}

#[cfg(feature = "gpui-tests")]
fn connect_page<'a>(
    cx: &'a mut gpui::TestAppContext,
    w: &World,
    owner: &Arc<Web>,
) -> (
    gpui::Entity<ledger_gui::ui::WbApp>,
    &'a mut gpui::VisualTestContext,
) {
    use ledger_gui::nav::Route;
    let (view, cx) = start(cx, w, owner, &[("first_connect_done", "1")]);
    gpui_owner::pump_until(&view, cx, "server is up", |app| app.serving().is_up());
    gpui_owner::refresh_connections(&view, cx, Some("2026-11-21T10:30:00Z".parse().unwrap()));
    view.update(cx, |app, cx| app.go(Route::Connect, cx));
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    (view, cx)
}

#[cfg(feature = "gpui-tests")]
fn redraw(view: &gpui::Entity<ledger_gui::ui::WbApp>, cx: &mut gpui::VisualTestContext) {
    view.update(cx, |_, cx| cx.notify());
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
}

#[cfg(feature = "gpui-tests")]
fn node_toggled<'a>(tree: &'a gpui_support::A11yTree, element_id: &str) -> Option<&'a str> {
    let want = format!("Name(\"{element_id}\")");
    tree.raw
        .get("nodes")?
        .as_object()?
        .values()
        .find(|entry| {
            entry
                .get("element_id")
                .and_then(|v| v.as_str())
                .is_some_and(|id| id == want || id == element_id)
        })
        .and_then(|entry| entry.get("aria"))
        .and_then(|aria| aria.get("toggled"))
        .and_then(|v| v.as_str())
}

/// WB-assist-6: off by default, nothing but the switch and
/// words; and no switch at all when the window cannot offer them.
#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn the_switch_is_off_by_default_and_an_owner_without_web_assistants_has_none(
    cx: &mut gpui::TestAppContext,
) {
    let w = World::new(&[("alpha", "Wanderland Labs")]);
    let owner = Web::new(Some(off()));
    let (_view, cx) = connect_page(cx, &w, &owner);
    let tree = gpui_support::a11y_tree(cx);
    let switch = tree
        .by_element_id("web-switch")
        .expect("Allow web assistants switch");
    assert_eq!(switch.role, "Switch");
    assert_eq!(switch.label.as_deref(), Some("Allow web assistants"));
    assert_eq!(node_toggled(&tree, "web-switch"), Some("False"));
    assert!(gpui_support::bounds(cx, "web-step-0").is_none());
    assert!(gpui_support::bounds(cx, "web-address").is_none());
    assert!(gpui_support::bounds(cx, "web-address-copy").is_none());
    assert!(owner.said().is_empty(), "looking asks nothing of the owner");

    let none = Web::new(None);
    let (_view2, cx2) = connect_page(&mut cx.cx, &w, &none);
    assert!(gpui_support::bounds(cx2, "web-switch").is_none());
    assert!(gpui_support::bounds(cx2, "web").is_none());
}

/// WB-assist-6: turned on, the progress in plain words,
/// then the address with Copy, the three steps for Claude, and for ChatGPT
/// and the rest the plain "we haven't tested this yet".
#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn turning_it_on_shows_progress_then_the_address_the_steps_and_what_was_not_tried(
    cx: &mut gpui::TestAppContext,
) {
    let w = World::new(&[("alpha", "Wanderland Labs")]);
    let owner = Web::new(Some(off()));
    let (view, cx) = connect_page(cx, &w, &owner);
    gpui_support::click(cx, "web-switch");
    gpui_owner::pump_until(&view, cx, "the owner was asked", |app| {
        !owner.said().is_empty() && !app.tab().unwrap().pages.connect.busy()
    });
    assert_eq!(owner.said(), ["on alpha"]);

    owner.set(on(WebStep::GettingAddress));
    redraw(&view, cx);
    gpui_support::require_bounds(cx, "web-step-0");
    gpui_support::require_bounds(cx, "web-step-1");
    gpui_support::require_bounds(cx, "web-step-2");
    assert!(
        gpui_support::bounds(cx, "web-address").is_none(),
        "no address or steps before there is an address that works"
    );

    owner.set(on(WebStep::GettingCertificate));
    redraw(&view, cx);
    gpui_support::require_bounds(cx, "web-step-1");
    assert!(gpui_support::bounds(cx, "web-address").is_none());

    owner.set(on(WebStep::Connected));
    redraw(&view, cx);
    let tree = gpui_support::a11y_tree(cx);
    assert_eq!(node_toggled(&tree, "web-switch"), Some("True"));
    // Once it works the three steps collapse: none of web-step-* is drawn.
    assert!(gpui_support::bounds(cx, "web-step-0").is_none());
    assert!(gpui_support::bounds(cx, "web-step-1").is_none());
    assert!(gpui_support::bounds(cx, "web-step-2").is_none());
    gpui_support::require_bounds(cx, "web-address");
    gpui_support::require_bounds(cx, "web-address-copy");
    assert_eq!(
        tree.by_element_id("web-address-copy")
            .and_then(|n| n.label.as_deref()),
        Some("Copy the address")
    );
    // The word MCP is nowhere in rendered accessibility text.
    assert!(!tree.raw.to_string().contains("MCP"));

    // Copy puts the address for this company on the clipboard.
    gpui_support::click(cx, "web-address-copy");
    assert_eq!(gpui_owner::clipboard_text(cx).as_deref(), Some(CONNECTOR));
}

/// The three steps are shown while connecting, and when a step is the
/// trouble even though the address works; a clean connection is one line.
#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn the_steps_collapse_to_one_line_when_connected_and_return_with_a_trouble(
    cx: &mut gpui::TestAppContext,
) {
    let w = World::new(&[("alpha", "Wanderland Labs")]);
    let owner = Web::new(Some(on(WebStep::Connected)));
    let (view, cx) = connect_page(cx, &w, &owner);
    assert!(gpui_support::bounds(cx, "web-step-0").is_none());
    assert!(gpui_support::bounds(cx, "web-problem").is_none());
    gpui_support::require_bounds(cx, "web-address");

    // The certificate could not be renewed: the steps are back, with the
    // trouble.
    owner.set(WebConnect {
        problem: Some("The certificate could not be renewed yet.".into()),
        ..on(WebStep::Connected)
    });
    redraw(&view, cx);
    gpui_support::require_bounds(cx, "web-step-0");
    gpui_support::require_bounds(cx, "web-step-1");
    gpui_support::require_bounds(cx, "web-problem");

    // Connecting again shows them as well.
    owner.set(on(WebStep::Connecting));
    redraw(&view, cx);
    gpui_support::require_bounds(cx, "web-step-0");
}

/// The words of the switch are true about who can read what (plan 5): the
/// relay cannot; the assistant's own company reads what it is sent.
#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn the_page_says_who_can_read_what_and_not_that_nobody_can(cx: &mut gpui::TestAppContext) {
    let w = World::new(&[("alpha", "Wanderland Labs")]);
    let owner = Web::new(Some(off()));
    let (_view, cx) = connect_page(cx, &w, &owner);
    gpui_support::require_bounds(cx, "web");
    gpui_support::require_bounds(cx, "web-switch");
    let tree = gpui_support::a11y_tree(cx);
    assert!(!tree.raw.to_string().contains("nobody can read"));
    assert!(!tree.raw.to_string().contains("MCP"));
}

/// WB-assist-6: the relay cannot be reached (nothing is lost,
/// the window and the local assistants work), the clock is wrong (it needs
/// the person), the certificate is waited for.
#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn what_goes_wrong_is_in_words_and_says_what_is_not_affected(cx: &mut gpui::TestAppContext) {
    let w = World::new(&[("alpha", "Wanderland Labs")]);
    let owner = Web::new(Some(WebConnect {
        problem: Some("This computer can't reach the internet. Your assistants on this computer still work. Web assistants will connect again as soon as the internet is back.".into()),
        ..on(WebStep::Connecting)
    }));
    let (view, cx) = connect_page(cx, &w, &owner);
    gpui_support::require_bounds(cx, "web-problem");
    gpui_support::require_bounds(cx, "web-unaffected");
    // The local rows are there, above, untouched.
    let local = gpui_support::require_bounds(cx, "tool-claude");
    let web = gpui_support::require_bounds(cx, "web");
    assert!(local.bottom() <= web.top());

    owner.set(WebConnect {
        problem: Some("This computer's clock looks wrong, so the relay can't be trusted yet. Set the date and time (turn on \"set automatically\"), and Wanderbooks will connect by itself.".into()),
        needs_person: true,
        ..on(WebStep::Connecting)
    });
    redraw(&view, cx);
    gpui_support::require_bounds(cx, "web-problem");
    assert!(gpui_support::bounds(cx, "web-unaffected").is_none());

    owner.set(WebConnect {
        problem: Some(
            "Wanderbooks could not get a certificate yet: the authority says no. It keeps trying."
                .into(),
        ),
        ..on(WebStep::GettingCertificate)
    });
    redraw(&view, cx);
    gpui_support::require_bounds(cx, "web-problem");
    gpui_support::require_bounds(cx, "web-unaffected");
}

/// WB-assist-6: off calls the owner; a new address is asked for twice.
#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn off_and_a_new_address_go_through_the_owner_and_a_new_one_is_asked_twice(
    cx: &mut gpui::TestAppContext,
) {
    let w = World::new(&[("alpha", "Wanderland Labs")]);
    let owner = Web::new(Some(on(WebStep::Connected)));
    let (view, cx) = connect_page(cx, &w, &owner);

    // The first click only asks.
    gpui_support::click(cx, "new-address");
    gpui_support::require_bounds(cx, "new-address-yes");
    gpui_support::require_bounds(cx, "new-address-keep");
    assert!(owner.said().is_empty());

    // Keeping the old one does nothing.
    gpui_support::click(cx, "new-address-keep");
    assert!(gpui_support::bounds(cx, "new-address-yes").is_none());
    gpui_support::require_bounds(cx, "new-address");
    assert!(owner.said().is_empty());

    // The second click does it.
    gpui_support::click(cx, "new-address");
    gpui_support::click(cx, "new-address-yes");
    gpui_owner::pump_until(&view, cx, "the owner was asked", |app| {
        !owner.said().is_empty() && !app.tab().unwrap().pages.connect.busy()
    });
    assert_eq!(owner.said(), ["new alpha"]);

    gpui_support::click(cx, "web-switch");
    gpui_owner::pump_until(&view, cx, "off", |app| {
        owner.said().len() == 2 && !app.tab().unwrap().pages.connect.busy()
    });
    assert_eq!(owner.said()[1], "off alpha");
}

/// WB-app-6: the first time a company is open and no assistant was ever
/// connected, the Connect page opens by itself, once.
#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn the_connect_page_opens_by_itself_once_for_a_first_run(cx: &mut gpui::TestAppContext) {
    use ledger_gui::nav::Route;

    let w = World::new(&[("alpha", "Wanderland Labs")]);
    let owner = Web::new(Some(off()));
    let (view, cx) = start(cx, &w, &owner, &[]);
    gpui_owner::drive_until(&view, cx, "the page opens", |app| app.first_connect_done());
    assert_eq!(gpui_support::route(&view, cx), Route::Connect);
    // Local rows first, the web below.
    let local = gpui_support::require_bounds(cx, "tool-claude");
    let web = gpui_support::require_bounds(cx, "web");
    assert!(local.bottom() <= web.top());
    // The person goes elsewhere: it does not open again.
    view.update(cx, |app, cx| app.go(Route::Company, cx));
    gpui_owner::drive_until(&view, cx, "company route stays", |app| {
        app.route() == Some(&Route::Company)
    });
    assert_ne!(gpui_support::route(&view, cx), Route::Connect);
}

/// WB-app-6: it is remembered per installation, and not for a person who
/// has connected an assistant, or has one waiting.
#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn the_connect_page_does_not_open_when_it_was_shown_or_an_assistant_exists(
    cx: &mut gpui::TestAppContext,
) {
    use ledger_gui::nav::Route;

    let w = World::new(&[("alpha", "Wanderland Labs")]);
    // Shown before (kept preference).
    let owner = Web::new(Some(off()));
    let (view, cx) = start(cx, &w, &owner, &[("first_connect_done", "1")]);
    gpui_owner::pump_until(&view, cx, "server up", |app| app.serving().is_up());
    gpui_owner::refresh_connections(&view, cx, None);
    assert_ne!(gpui_support::route(&view, cx), Route::Connect);

    // A key exists.
    let owner2 = Web::new(Some(off()));
    owner2.roster.lock().unwrap().tokens.push(token());
    let (view2, cx2) = start(&mut cx.cx, &w, &owner2, &[]);
    gpui_owner::pump_until(&view2, cx2, "server up", |app| app.serving().is_up());
    gpui_owner::refresh_connections(&view2, cx2, None);
    assert_ne!(gpui_support::route(&view2, cx2), Route::Connect);
    assert!(
        view2.read_with(cx2, |app, _| app.first_connect_done()),
        "an existing assistant ends the first run for good"
    );
}
