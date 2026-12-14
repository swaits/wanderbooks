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
use std::sync::Arc;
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
fn books_show_goes_where_the_agent_asked_and_ignores_what_it_cannot_honour(
    app: &mut TestAppContext,
) {
    use ledger_store::ops::ViewerTarget as T;
    let dir = tempfile::tempdir().unwrap();
    let root = root_with(dir.path(), &["acme"]);
    let launch = Launch::Start(crate::app::Start::Only(source(&root, "acme")));
    let (view, cx) = window(app, launch, None, Kept::default());
    until(cx, "the books load", |cx| {
        view.update(cx, |v, cx| {
            v.pump(cx);
            v.tab().is_some_and(|t| t.books.is_some())
        })
    });
    let show = |view: &Entity<WbApp>, cx: &mut VisualTestContext, t: T| {
        view.update(cx, |v, cx| {
            v.tab_mut().unwrap().show(t);
            cx.notify();
        });
        cx.run_until_parked();
        view.read_with(cx, |v, _| v.route().cloned().unwrap())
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
