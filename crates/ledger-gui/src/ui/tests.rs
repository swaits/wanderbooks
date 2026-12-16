//! Headless tests of the GPUI viewer over the real demo books (demo.rs,
//! built in a temp folder, read by data.rs): never the live books.

use super::app::{Launch, WbApp};
use crate::books::Books;
use crate::data::{Source, load_once};
use crate::nav::{ReportKind, Route};
use crate::pages::reports::Range;
use gpui::{
    Entity, Modifiers, MouseButton, NavigationDirection, TestAppContext, VisualTestContext, px,
    size,
};
use std::sync::Arc;

fn today() -> chrono::NaiveDate {
    chrono::NaiveDate::from_ymd_opt(2026, 3, 18).unwrap()
}

/// The demo company, built in `dir`.
fn demo_source(dir: &std::path::Path) -> Source {
    crate::demo::build(dir, today()).expect("the demo books build");
    Source {
        data_dir: dir.join("books-data"),
        today: Some(today()),
    }
}

fn demo_books() -> (tempfile::TempDir, Arc<Books>) {
    let dir = tempfile::tempdir().unwrap();
    let books = load_once(&demo_source(dir.path())).expect("the demo books load");
    (dir, Arc::new(books))
}

fn click(cx: &mut VisualTestContext, sel: &str) {
    cx.run_until_parked();
    let b = cx
        .debug_bounds(Box::leak(sel.to_string().into_boxed_str()))
        .unwrap_or_else(|| panic!("nothing drawn as `{sel}`"));
    cx.simulate_click(b.center(), Modifiers::none());
    cx.run_until_parked();
}

fn route(view: &Entity<WbApp>, cx: &mut VisualTestContext) -> Route {
    view.read_with(cx, |v, _| v.route().cloned().expect("a tab"))
}

fn mouse(cx: &mut VisualTestContext, button: MouseButton) {
    let at = cx.debug_bounds("crumb").expect("top bar").center();
    cx.simulate_mouse_down(at, button, Modifiers::none());
    cx.simulate_mouse_up(at, button, Modifiers::none());
    cx.run_until_parked();
}

#[gpui::test]
fn every_overview_interaction_on_the_demo_books(cx: &mut TestAppContext) {
    let (_dir, books) = demo_books();
    let b = books.clone();
    let (view, cx) = cx.add_window_view(move |_, cx| WbApp::with_books(vec![b], cx));
    cx.simulate_resize(size(px(1440.0), px(3600.0)));
    cx.run_until_parked();
    assert_eq!(route(&view, cx), Route::Overview);
    assert!(cx.debug_bounds("page-lead").is_some());
    assert!(cx.debug_bounds("unported").is_none());

    // Each KPI opens where its number comes from; Back returns.
    for (sel, to) in [
        ("kpi-cash", Route::Cash),
        ("kpi-owed", Route::Reports(ReportKind::BalanceSheet)),
        ("kpi-spending", Route::Profit),
        ("kpi-revenue", Route::Profit),
        ("kpi-net", Route::Reports(ReportKind::ProfitAndLoss)),
        ("kpi-runway", Route::Cash),
    ] {
        click(cx, sel);
        assert_eq!(route(&view, cx), to, "{sel}");
        assert!(cx.debug_bounds("unported").is_none(), "{sel}: {to:?}");
        click(cx, "nav-back");
        assert_eq!(route(&view, cx), Route::Overview);
    }
    // Forward, then the mouse's back and forward buttons.
    click(cx, "nav-forward");
    assert_eq!(route(&view, cx), Route::Cash);
    mouse(cx, MouseButton::Navigate(NavigationDirection::Back));
    assert_eq!(route(&view, cx), Route::Overview);
    mouse(cx, MouseButton::Navigate(NavigationDirection::Forward));
    assert_eq!(route(&view, cx), Route::Cash);
    mouse(cx, MouseButton::Navigate(NavigationDirection::Back));

    // Links.
    click(cx, "cash-details-link");
    assert_eq!(route(&view, cx), Route::Cash);
    click(cx, "nav-back");
    click(cx, "full-journal-link");
    assert_eq!(route(&view, cx), Route::Journal);
    click(cx, "nav-back");

    // The last month's bars open that month's profit and loss.
    let (start, end) = books.trailing_months(12);
    let start = books.kpis.first_entry.map_or(start, |f| {
        start.max(ledger_core::analysis::interval_start(
            f,
            ledger_core::analysis::Interval::Month,
        ))
    });
    let months = ledger_core::analysis::pnl_by_interval(
        &books.ledger,
        start,
        end,
        ledger_core::analysis::Interval::Month,
    )
    .unwrap();
    let last = months.len() - 1;
    click(cx, &format!("bar-month-{last}"));
    assert_eq!(route(&view, cx), Route::Reports(ReportKind::ProfitAndLoss));
    let range = view.read_with(cx, |v, _| v.tab().unwrap().pages.report_range);
    assert_eq!(range, Range::Custom(months[last].start, months[last].end));
    click(cx, "nav-back");

    // The biggest expense opens its account.
    let (ys, ye) = books.fiscal_ytd();
    let pl = ledger_core::reports::profit_and_loss_for_period(&books.ledger, ys, ye, None).unwrap();
    let top = pl.expenses.iter().max_by_key(|l| l.amount).unwrap();
    let account = books.ledger.chart().find_by_code(&top.code).unwrap().id;
    click(cx, "hbar-0");
    assert_eq!(route(&view, cx), Route::Account(account));
    click(cx, "nav-back");

    // Needs attention: more and fewer, a title's link, copying a prompt.
    assert!(
        books.attention.len() > super::overview::ATTENTION_FIRST,
        "the demo has more than a screen of items"
    );
    let first = super::overview::ATTENTION_FIRST;
    assert!(
        cx.debug_bounds(Box::leak(
            format!("attention-item-{first}").into_boxed_str()
        ))
        .is_none()
    );
    click(cx, "attention-toggle");
    assert!(
        cx.debug_bounds(Box::leak(
            format!("attention-item-{first}").into_boxed_str()
        ))
        .is_some()
    );
    click(cx, "attention-toggle");
    assert!(
        cx.debug_bounds(Box::leak(
            format!("attention-item-{first}").into_boxed_str()
        ))
        .is_none()
    );
    click(cx, "copy-prompt-0");
    let copied = cx
        .read_from_clipboard()
        .and_then(|c| c.text())
        .expect("copied");
    assert_eq!(copied, books.attention[0].prompt);
    assert_eq!(
        view.read_with(cx, |v, _| v.tab().unwrap().pages.overview.copied),
        Some(0)
    );
    if let Some(i) = books.attention.iter().position(|a| a.target.is_some()) {
        click(cx, &format!("attention-item-{i}"));
        assert_eq!(Some(route(&view, cx)), books.attention[i].target.clone());
        click(cx, "nav-back");
    }

    // The newest journal event opens what it is about.
    let (line, ev) = books
        .journal
        .iter()
        .rev()
        .find_map(|l| crate::pages::journal::describe(&books, l).map(|e| (l, e)))
        .unwrap();
    click(cx, "recent-row-0");
    assert_eq!(
        route(&view, cx),
        ev.route.unwrap_or(Route::JournalEvent(line.seq))
    );

    // The sidebar goes to a section's home; Back still works.
    click(cx, "nav-overview");
    assert_eq!(route(&view, cx), Route::Overview);
    click(cx, "nav-reports");
    assert_eq!(route(&view, cx), Route::Reports(ReportKind::ProfitAndLoss));
    cx.simulate_keystrokes("alt-left");
    assert_eq!(route(&view, cx), Route::Overview);
    cx.simulate_keystrokes("alt-right");
    assert_eq!(route(&view, cx), Route::Reports(ReportKind::ProfitAndLoss));

    // Dark and back.
    click(cx, "theme-toggle");
    assert_eq!(
        view.read_with(cx, |v, _| v.mode()),
        super::theme::Mode::Dark
    );
}

#[gpui::test]
fn the_shell_fits_phone_and_desktop_widths(cx: &mut TestAppContext) {
    let (_dir, books) = demo_books();
    let (_view, cx) = cx.add_window_view(move |_, cx| WbApp::with_books(vec![books], cx));
    cx.simulate_resize(size(px(360.0), px(400.0)));
    cx.run_until_parked();
    let rail = cx.debug_bounds("sidebar").expect("the rail");
    assert_eq!(rail.size.width, px(super::theme::RAIL_W));
    let page = cx.debug_bounds("overview").expect("the page");
    assert!(
        page.origin.x + page.size.width <= px(360.0),
        "the page fits the window"
    );
    let grid = cx.debug_bounds("kpi-grid").unwrap();
    assert!(grid.size.width <= px(360.0 - super::theme::RAIL_W));
    click(cx, "kpi-cash");
    click(cx, "nav-back");

    cx.simulate_resize(size(px(1440.0), px(920.0)));
    cx.run_until_parked();
    let side = cx.debug_bounds("sidebar").expect("the sidebar");
    assert_eq!(side.size.width, px(super::theme::SIDEBAR_W));
    let split = cx.debug_bounds("charts-split").unwrap();
    let inc = cx.debug_bounds("chart-income").unwrap();
    assert!(
        inc.size.width < split.size.width * 0.6,
        "the charts sit side by side"
    );
}

#[gpui::test]
fn tabs_switch_and_close(cx: &mut TestAppContext) {
    let (_a, one) = demo_books();
    let (_b, two) = demo_books();
    let (view, cx) = cx.add_window_view(move |_, cx| WbApp::with_books(vec![one, two], cx));
    cx.simulate_resize(size(px(1440.0), px(920.0)));
    cx.run_until_parked();
    click(cx, "tab-1");
    assert_eq!(view.read_with(cx, |v, _| v.active()), 1);
    click(cx, "kpi-cash");
    click(cx, "tab-0");
    assert_eq!(
        route(&view, cx),
        Route::Overview,
        "each tab has its own history"
    );
    click(cx, "tab-close-0");
    assert_eq!(view.read_with(cx, |v, _| v.tabs().len()), 1);
    assert_eq!(route(&view, cx), Route::Cash);
}

/// The real path: a loader over books on disk wakes the window, which
/// shows them; reload starts over and shows them again; books that can't
/// be read say so, with Try again.
#[gpui::test]
fn real_books_load_and_reload_through_the_loader(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let source = demo_source(dir.path());
    let (view, cx) = cx.add_window_view(move |_, cx| {
        WbApp::new_with(
            Launch::Start(crate::app::Start::Only(source)),
            None,
            Arc::new(|| {}),
            cx,
        )
    });
    cx.simulate_resize(size(px(1440.0), px(920.0)));
    let wait = |cx: &mut VisualTestContext| {
        for _ in 0..600 {
            view.update(cx, |v, cx| v.pump(cx));
            cx.run_until_parked();
            if view.read_with(cx, |v, _| v.tab().is_some_and(|t| t.books.is_some())) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!("the books never loaded");
    };
    wait(cx);
    cx.run_until_parked();
    assert!(cx.debug_bounds("page-lead").is_some());
    view.update(cx, |v, _| v.tab_mut().unwrap().books = None);
    click(cx, "reload");
    wait(cx);
    assert!(cx.debug_bounds("loading").is_none());

    let missing = tempfile::tempdir().unwrap();
    let bad = Source {
        data_dir: missing.path().join("nothing-here"),
        today: Some(today()),
    };
    view.update(cx, |v, cx| {
        v.open(bad, cx);
        cx.notify();
    });
    for _ in 0..600 {
        view.update(cx, |v, cx| v.pump(cx));
        cx.run_until_parked();
        if view.read_with(cx, |v, _| v.tab().is_some_and(|t| t.error.is_some())) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(view.read_with(cx, |v, _| v.tab().unwrap().error.is_some()));
    cx.run_until_parked();
    assert!(cx.debug_bounds("load-error").is_some());
    assert!(cx.debug_bounds("load-retry").is_some());
}

#[gpui::test]
fn page_scroll_belongs_to_the_company(cx: &mut TestAppContext) {
    let (_dir, books) = demo_books();
    let (view, cx) =
        cx.add_window_view(move |_, cx| WbApp::with_books(vec![books.clone(), books], cx));
    cx.simulate_resize(size(px(1024.), px(480.)));
    cx.run_until_parked();
    let top = |cx: &mut VisualTestContext| cx.debug_bounds("overview").unwrap().top();
    let initial = top(cx);
    cx.simulate_event(gpui::ScrollEvent {
        position: gpui::point(px(520.), px(310.)),
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-120.))),
        modifiers: Default::default(),
        touch_phase: gpui::TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
    });
    cx.run_until_parked();
    let scrolled = top(cx);
    assert!(scrolled < initial);
    view.update(cx, |app, cx| app.activate(1, cx));
    cx.run_until_parked();
    assert_eq!(top(cx), initial);
    view.update(cx, |app, cx| app.activate(0, cx));
    cx.run_until_parked();
    assert_eq!(top(cx), scrolled);
}

/// A grouped member-paid item lists every unlinked entry to review: one row
/// each with its own date and description, opening that entry, Back
/// returning, the item's own account link and prompt untouched, unrelated
/// items drawn as before, at phone and desktop width.
#[gpui::test]
fn a_grouped_attention_item_opens_each_entry(cx: &mut TestAppContext) {
    use ledger_core::{AccountType, Currency, Money, Side};
    use rust_decimal::Decimal;

    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path().join("books-data");
    let mut store = ledger_store::Store::create(&data_dir, Currency::USD).unwrap();
    let account = store
        .add_account(
            "2100",
            "Due to members",
            AccountType::Liability,
            None,
            false,
        )
        .unwrap();
    let expense = store
        .add_account("6100", "Supplies", AccountType::Expense, None, false)
        .unwrap();
    let mut ids = Vec::new();
    for i in 1..=26 {
        let id = store.create_entry(today(), &format!("Paper {i}")).unwrap();
        for (acct, side) in [(expense, Side::Debit), (account, Side::Credit)] {
            store
                .add_line(id, acct, side, Money::new(Decimal::ONE, Currency::USD))
                .unwrap();
        }
        store.post_entry(id).unwrap();
        ids.push(id);
    }
    drop(store);
    let source = Source {
        data_dir,
        today: Some(today()),
    };
    let books = Arc::new(load_once(&source).unwrap());
    assert_eq!(books.attention[0].entries, ids);
    let initial = books.attention.len();
    for width in [360.0, 1440.0] {
        let b = books.clone();
        let (view, cx) = cx.add_window_view(move |_, cx| WbApp::with_books(vec![b], cx));
        cx.simulate_resize(size(px(width), px(3600.0)));
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("review-entry-0-0").is_none(),
            "closed by default"
        );
        assert!(
            cx.debug_bounds("review-toggle-1").is_none(),
            "only the group has one"
        );
        let action = cx.debug_bounds("copy-prompt-0").unwrap();
        click(cx, "review-toggle-0");
        assert_eq!(cx.debug_bounds("copy-prompt-0").unwrap(), action);
        for j in 0..26 {
            let r = cx.debug_bounds(Box::leak(format!("review-entry-0-{j}").into_boxed_str()));
            let r = r.unwrap_or_else(|| panic!("entry row {j} at {width}"));
            assert!(r.right() <= px(width), "row {j} fits {width}");
        }
        assert!(
            cx.debug_bounds("attention-item-1").is_some(),
            "unrelated items stay"
        );
        assert!(
            cx.debug_bounds("copy-prompt-0").is_some(),
            "the prompt stays"
        );
        for (j, &id) in ids.iter().enumerate() {
            click(cx, &format!("review-entry-0-{j}"));
            assert_eq!(route(&view, cx), Route::Entry(id));
            click(cx, "nav-back");
            assert_eq!(route(&view, cx), Route::Overview);
            assert!(cx.debug_bounds("review-entry-0-0").is_some(), "still open");
        }
        click(cx, "attention-item-0");
        assert_eq!(route(&view, cx), Route::Account(account));
        click(cx, "nav-back");
        click(cx, "review-toggle-0");
        assert!(cx.debug_bounds("review-entry-0-0").is_none(), "closes");
        assert_eq!(
            view.read_with(cx, |v, _| v.tab().unwrap().pages.overview.reviewing),
            None
        );
        assert_eq!(books.attention.len(), initial);
    }
}
