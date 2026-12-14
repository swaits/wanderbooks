//! Headless tests of the GPUI Transactions, Entry and Journal pages over
//! the real demo books, built in a temp folder (never the live books).
//! Each interaction is clicked or typed as a person would; each number is
//! checked against the accounting of the public `Books`.

use super::app::WbApp;
use crate::books::Books;
use crate::data::{Source, load_once};
use crate::nav::Route;
use crate::pages::transactions::{self as model, Cash, Filter};
use gpui::{
    Entity, Modifiers, MouseButton, NavigationDirection, TestAppContext, VisualTestContext, px,
    size,
};
use ledger_core::EntryStatus;
use rust_decimal::Decimal;
use std::sync::Arc;

fn today() -> chrono::NaiveDate {
    chrono::NaiveDate::from_ymd_opt(2026, 3, 18).unwrap()
}

fn demo_books() -> (tempfile::TempDir, Arc<Books>) {
    let dir = tempfile::tempdir().unwrap();
    crate::demo::build(dir.path(), today()).expect("the demo books build");
    let src = Source {
        data_dir: dir.path().join("books-data"),
        today: Some(today()),
    };
    (dir, Arc::new(load_once(&src).expect("the demo books load")))
}

fn sel(s: &str) -> &'static str {
    Box::leak(s.to_string().into_boxed_str())
}

fn drawn(cx: &mut VisualTestContext, s: &str) -> bool {
    cx.run_until_parked();
    cx.debug_bounds(sel(s)).is_some()
}

/// Scroll the page (with the wheel, as a person would) until `s` is in
/// the window, and give its bounds.
fn into_view(cx: &mut VisualTestContext, s: &str) -> gpui::Bounds<gpui::Pixels> {
    cx.run_until_parked();
    let win = cx.debug_bounds("app-root").expect("the window").size;
    let h = win.height;
    for _ in 0..400 {
        let b = cx
            .debug_bounds(sel(s))
            .unwrap_or_else(|| panic!("nothing drawn as `{s}`"));
        let y = b.center().y;
        if y > px(80.0) && y < h - px(10.0) {
            return b;
        }
        let at = gpui::point(win.width * 0.6, h / 2.0);
        let dy = if y >= h - px(10.0) {
            -px(300.0)
        } else {
            px(300.0)
        };
        cx.simulate_event(gpui::ScrollEvent {
            position: at,
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.0), dy)),
            ..Default::default()
        });
        cx.run_until_parked();
    }
    panic!("`{s}` never scrolled into view");
}

fn click(cx: &mut VisualTestContext, s: &str) {
    let b = into_view(cx, s);
    cx.simulate_click(b.center(), Modifiers::none());
    cx.run_until_parked();
}

fn right_click(cx: &mut VisualTestContext, s: &str) {
    let at = into_view(cx, s).center();
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
}

fn mouse_back(cx: &mut VisualTestContext) {
    let at = cx.debug_bounds("crumb").expect("top bar").center();
    let b = MouseButton::Navigate(NavigationDirection::Back);
    cx.simulate_mouse_down(at, b, Modifiers::none());
    cx.simulate_mouse_up(at, b, Modifiers::none());
    cx.run_until_parked();
}

fn route(view: &Entity<WbApp>, cx: &mut VisualTestContext) -> Route {
    view.read_with(cx, |v, _| v.route().cloned().expect("a tab"))
}

fn go(view: &Entity<WbApp>, cx: &mut VisualTestContext, r: Route) {
    view.update(cx, |v, cx| v.go(r, cx));
    cx.run_until_parked();
}

fn open(
    cx: &mut TestAppContext,
    books: Arc<Books>,
    w: f32,
    h: f32,
) -> (Entity<WbApp>, &mut VisualTestContext) {
    cx.update(super::bind_keys);
    let (view, cx) = cx.add_window_view(move |_, cx| WbApp::with_books(vec![books], cx));
    cx.simulate_resize(size(px(w), px(h)));
    cx.run_until_parked();
    (view, cx)
}

/// The rows the list should show for a filter, query and account.
fn expected(b: &Books, filter: Filter, query: &str, account: Option<u64>) -> Vec<u64> {
    let st = model::State {
        query: query.into(),
        filter,
        account,
    };
    model::rows(b, &st)
        .into_iter()
        .take(super::transactions::PAGE)
        .map(|e| e.id)
        .collect()
}

/// Exactly the entries `want` are drawn as rows (every entry checked).
#[track_caller]
fn rows_are(cx: &mut VisualTestContext, b: &Books, want: &[u64]) {
    for e in &b.entries {
        assert_eq!(
            drawn(cx, &format!("txn-row-{}", e.id)),
            want.contains(&e.id),
            "entry #{} {}",
            e.id,
            e.description
        );
    }
}

#[gpui::test]
fn transactions_numbers_filters_search_copy_and_drilldowns(cx: &mut TestAppContext) {
    let (_dir, b) = demo_books();
    // The numbers: every entry's debits equal its credits (exactly) and
    // its amount; a row's amount is its cash effect, signed.
    for e in &b.entries {
        let entry = b.ledger.get_entry(e.id).unwrap();
        let (dr, cr) = crate::pages::entry::line_totals(entry);
        assert_eq!(dr, cr, "#{} balances", e.id);
        assert_eq!(dr, e.amount, "#{} amount is its debits", e.id);
        let (text, look) = model::amount_text(e);
        match e.cash_effect {
            Some(c) if c > Decimal::ZERO => {
                assert_eq!(
                    (text, look),
                    (format!("+{}", crate::fmt::money(c)), Cash::In)
                )
            }
            Some(c) if c < Decimal::ZERO => {
                assert_eq!((text, look), (crate::fmt::money(c), Cash::Out))
            }
            _ => assert_eq!(look, Cash::None),
        }
    }
    assert!(b.entries.len() > 10, "the demo has entries");

    // Tall, so a long entry's every link is on screen to click.
    let (view, cx) = open(cx, b.clone(), 1440.0, 3600.0);
    click(cx, "nav-transactions");
    assert_eq!(route(&view, cx), Route::Transactions);
    assert!(drawn(cx, "transactions") && !drawn(cx, "unported"));
    let all = expected(&b, Filter::All, "", None);
    rows_are(cx, &b, &all);
    if b.entries.len() > super::transactions::PAGE {
        click(cx, "transactions-more");
        assert!(drawn(
            cx,
            &format!("txn-row-{}", b.entries.last().unwrap().id)
        ));
    }

    // The filters: each shows exactly its entries.
    for (i, (f, _)) in model::FILTERS.into_iter().enumerate() {
        click(cx, &format!("txn-filter-{i}"));
        let want = expected(&b, f, "", None);
        if want.is_empty() {
            assert!(drawn(cx, "transactions-none"), "{f:?}");
        }
        rows_are(cx, &b, &want);
    }
    click(cx, "txn-filter-0");

    // Search, typed: every word must match.
    let word = b.entries[0]
        .description
        .split_whitespace()
        .next()
        .unwrap()
        .to_lowercase();
    click(cx, "transactions-search");
    cx.simulate_input(&word);
    cx.run_until_parked();
    let want = expected(&b, Filter::All, &word, None);
    assert!(!want.is_empty() && want.len() < b.entries.len(), "{word}");
    rows_are(cx, &b, &want);
    cx.simulate_input(" zzqx-nothing");
    assert!(drawn(cx, "transactions-none"));
    for _ in 0..(" zzqx-nothing".len() + word.len()) {
        cx.simulate_keystrokes("backspace");
    }
    cx.run_until_parked();
    rows_are(cx, &b, &all);

    // Copy: a row's menu copies its number and its amount as plain digits.
    let e = b
        .entries
        .iter()
        .take(10)
        .find(|e| e.cash_effect.is_some_and(|c| !c.is_zero()))
        .unwrap();
    right_click(cx, &format!("txn-row-{}", e.id));
    assert!(drawn(cx, &format!("txn-menu-{}", e.id)));
    let items = model::copy_items(e);
    assert_eq!(items[1].0, "Copy cash effect");
    for (i, (_, text)) in items.iter().enumerate() {
        click(cx, &format!("copy-txn-{}-{i}", e.id));
        assert_eq!(
            &cx.read_from_clipboard().and_then(|c| c.text()).unwrap(),
            text
        );
    }
    assert_eq!(items[2].1, format!("#{}", e.id));

    // A row opens its entry beside the list, its lines and totals.
    click(cx, &format!("txn-row-{}", e.id));
    assert_eq!(route(&view, cx), Route::Entry(e.id));
    for s in [
        "transactions-split",
        "transactions",
        "entry",
        "entry-lines",
        "entry-totals",
        "entry-history",
    ] {
        assert!(drawn(cx, s), "{s}");
    }
    let entry = b.ledger.get_entry(e.id).unwrap();
    for i in 0..entry.lines().len() {
        assert!(drawn(cx, &format!("entry-line-{i}")));
    }
    click(cx, &format!("copy-entry-{}-amount", e.id));
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()).unwrap(),
        crate::fmt::plain(&crate::fmt::dollars_or(e.amount)).unwrap()
    );
    // Its account link, then mouse Back to the entry.
    click(cx, "entry-line-0-account");
    assert_eq!(route(&view, cx), Route::Account(entry.lines()[0].account));
    mouse_back(cx);
    assert_eq!(route(&view, cx), Route::Entry(e.id));
    // Its history opens the journal line, and Back returns.
    let seq = b.journal[e.events[0]].seq;
    click(cx, &format!("entry-event-{seq}"));
    assert_eq!(route(&view, cx), Route::JournalEvent(seq));
    assert!(drawn(cx, "journal-event"));
    mouse_back(cx);
    assert_eq!(route(&view, cx), Route::Entry(e.id));
    // A party, an attachment, a reversal: each link goes where it says.
    {
        let pe = b
            .entries
            .iter()
            .find(|e| !e.parties.is_empty())
            .expect("an entry with a party");
        go(&view, cx, Route::Entry(pe.id));
        let pid = pe.parties[0].id;
        click(cx, &format!("entry-party-{pid}"));
        assert_eq!(route(&view, cx), Route::Party(pid));
        mouse_back(cx);
    }
    {
        let (ae, a) = b
            .entries
            .iter()
            .find_map(|e| {
                crate::pages::entry::attachments_of(&b, e.id)
                    .first()
                    .map(|a| (e.id, a.id))
            })
            .expect("an entry with a receipt");
        go(&view, cx, Route::Entry(ae));
        click(cx, &format!("entry-file-{a}-open"));
        assert_eq!(route(&view, cx), Route::Document(a));
        mouse_back(cx);
        assert_eq!(route(&view, cx), Route::Entry(ae));
    }
    // The demo has no reversal; when books do, its link opens it.
    if let Some(re) = b.entries.iter().find(|e| e.reversal_of.is_some()) {
        go(&view, cx, Route::Entry(re.id));
        click(cx, "entry-reverses");
        assert_eq!(route(&view, cx), Route::Entry(re.reversal_of.unwrap()));
        assert!(drawn(cx, "entry-reversed-by"));
    }
    // Close goes back to the list.
    click(cx, "entry-close");
    assert_eq!(route(&view, cx), Route::Transactions);
    assert!(!drawn(cx, "entry"));
    // A draft says it's in no report.
    if let Some(dr) = b.entries.iter().find(|e| e.status == EntryStatus::Draft) {
        go(&view, cx, Route::Entry(dr.id));
        assert!(drawn(cx, "entry"));
    }
    go(&view, cx, Route::Entry(9_999_999));
    assert!(drawn(cx, "no-entry"));
}

#[gpui::test]
fn find_in_transactions_filters_by_the_registers_account(cx: &mut TestAppContext) {
    let (_dir, b) = demo_books();
    let a = b.entries[0].accounts[0];
    let (view, cx) = open(cx, b.clone(), 1440.0, 920.0);
    go(&view, cx, Route::Account(a));
    click(cx, "find-in-transactions");
    assert_eq!(route(&view, cx), Route::Transactions);
    assert!(drawn(cx, "txn-account-filter"));
    let want = expected(&b, Filter::All, "", Some(a));
    assert!(!want.is_empty() && want.len() < b.entries.len().min(super::transactions::PAGE));
    rows_are(cx, &b, &want);
    mouse_back(cx);
    assert_eq!(route(&view, cx), Route::Account(a));
    go(&view, cx, Route::Transactions);
    click(cx, "txn-account-filter");
    assert!(!drawn(cx, "txn-account-filter"));
    rows_are(cx, &b, &expected(&b, Filter::All, "", None));
}

#[gpui::test]
fn the_journal_lists_filters_and_opens_every_event(cx: &mut TestAppContext) {
    let (_dir, b) = demo_books();
    let (view, cx) = open(cx, b.clone(), 1440.0, 920.0);
    click(cx, "nav-journal");
    assert_eq!(route(&view, cx), Route::Journal);
    assert!(drawn(cx, "journal") && !drawn(cx, "unported"));
    let shown = |b: &Books, q: &str, hide: bool| -> Vec<u64> {
        crate::pages::journal::rows(b, q, hide)
            .into_iter()
            .take(super::journal::PAGE)
            .map(|(l, _)| l.seq)
            .collect()
    };
    let check = |cx: &mut VisualTestContext, want: &[u64]| {
        for (l, _) in &b.history {
            assert_eq!(
                drawn(cx, &format!("journal-row-{}", l.seq)),
                want.contains(&l.seq),
                "event {}",
                l.seq
            );
        }
    };
    let all = shown(&b, "", false);
    assert_eq!(all[0], b.history.len() as u64, "newest first");
    check(cx, &all);
    click(cx, "journal-hide-steps");
    let fewer = shown(&b, "", true);
    assert!(crate::pages::journal::rows(&b, "", true).len() < b.history.len());
    check(cx, &fewer);
    click(cx, "journal-hide-steps");
    if b.history.len() > super::journal::PAGE {
        click(cx, "journal-more");
        let deepest = b.history.len().saturating_sub(2 * super::journal::PAGE) + 1;
        assert!(drawn(cx, &format!("journal-row-{deepest}")));
        assert!(!drawn(cx, &format!("journal-row-{}", deepest - 1)) || deepest == 1);
    }
    click(cx, "journal-search");
    cx.simulate_input("posted");
    cx.run_until_parked();
    let posted = shown(&b, "posted", false);
    assert!(!posted.is_empty() && posted.len() < b.history.len());
    check(cx, &posted);
    // An event opens beside the list, with its hash and payload; its
    // link opens the entry; mouse Back returns.
    let seq = posted[0];
    click(cx, &format!("journal-row-{seq}"));
    assert_eq!(route(&view, cx), Route::JournalEvent(seq));
    for s in ["journal-split", "journal-event", "journal-payload"] {
        assert!(drawn(cx, s), "{s}");
    }
    let line = &b.history[seq as usize - 1].0;
    click(cx, &format!("copy-event-{seq}-hash"));
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()).unwrap(),
        crate::pages::journal::own_hash(line)
    );
    // The chain: the next event's "previous" is this one's hash.
    if let Some((next, _)) = b.history.get(seq as usize) {
        assert_eq!(next.prev, crate::pages::journal::own_hash(line));
    }
    click(cx, "journal-open-0");
    assert!(matches!(route(&view, cx), Route::Entry(_)));
    mouse_back(cx);
    assert_eq!(route(&view, cx), Route::JournalEvent(seq));
    click(cx, "journal-event-close");
    assert_eq!(route(&view, cx), Route::Journal);
    go(&view, cx, Route::JournalEvent(0));
    assert!(drawn(cx, "no-event"));
}

/// At the smallest window, an open entry or event takes the page alone
/// and Close returns to its list.
#[gpui::test]
fn the_pages_fit_the_smallest_window(cx: &mut TestAppContext) {
    let (_dir, b) = demo_books();
    let (view, cx) = open(cx, b.clone(), 360.0, 400.0);
    go(&view, cx, Route::Transactions);
    assert!(drawn(cx, "transactions") && drawn(cx, "transactions-search"));
    let id = b.entries[0].id;
    click(cx, &format!("txn-row-{id}"));
    assert_eq!(route(&view, cx), Route::Entry(id));
    assert!(drawn(cx, "entry") && !drawn(cx, "transactions-split"));
    let w = cx.debug_bounds("entry").unwrap().size.width;
    assert!(w <= px(360.0), "{w:?}");
    click(cx, "entry-close");
    assert_eq!(route(&view, cx), Route::Transactions);
    go(&view, cx, Route::Journal);
    let seq = b.history.len() as u64;
    click(cx, &format!("journal-row-{seq}"));
    assert!(drawn(cx, "journal-event") && !drawn(cx, "journal-split"));
    mouse_back(cx);
    assert_eq!(route(&view, cx), Route::Journal);
}
