//! Headless tests of the GPUI financial pages (Cash, Profit, Accounts,
//! an account's register, a reconciliation) over the real demo books,
//! built in a temp folder: never the live books. Each interaction is
//! clicked as a person would, and each number is checked against the
//! accounting it shows.

use super::app::WbApp;
use crate::books::Books;
use crate::data::{Source, load_once};
use crate::nav::{ReportKind, Route};
use crate::pages::accounts::RegisterRange;
use crate::pages::reports::Range;
use chrono::Months;
use gpui::{
    Entity, Modifiers, MouseButton, NavigationDirection, TestAppContext, VisualTestContext, px,
    size,
};
use ledger_core::kernel::Amount;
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
    let books = load_once(&src).expect("the demo books load");
    (dir, Arc::new(books))
}

fn sel(s: &str) -> &'static str {
    Box::leak(s.to_string().into_boxed_str())
}

fn drawn(cx: &mut VisualTestContext, s: &str) -> bool {
    cx.run_until_parked();
    cx.debug_bounds(sel(s)).is_some()
}

fn click(cx: &mut VisualTestContext, s: &str) {
    cx.run_until_parked();
    let b = cx
        .debug_bounds(sel(s))
        .unwrap_or_else(|| panic!("nothing drawn as `{s}`"));
    cx.simulate_click(b.center(), Modifiers::none());
    cx.run_until_parked();
}

fn right_click(cx: &mut VisualTestContext, s: &str) {
    cx.run_until_parked();
    let at = cx.debug_bounds(sel(s)).expect("drawn").center();
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
}

/// The mouse's Back button, over the top bar.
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

fn pages<T>(
    view: &Entity<WbApp>,
    cx: &mut VisualTestContext,
    f: impl FnOnce(&super::page::PageState) -> T,
) -> T {
    view.read_with(cx, |v, _| f(&v.tab().unwrap().pages))
}

fn open(
    cx: &mut TestAppContext,
    books: Arc<Books>,
    w: f32,
    h: f32,
) -> (Entity<WbApp>, &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(move |_, cx| WbApp::with_books(vec![books], cx));
    cx.simulate_resize(size(px(w), px(h)));
    cx.run_until_parked();
    (view, cx)
}

#[gpui::test]
fn cash_numbers_and_every_link(cx: &mut TestAppContext) {
    let (_dir, b) = demo_books();
    // The numbers: the tiles of the cash accounts sum to the cash KPI.
    let tiles = crate::pages::cash::tiles(&b);
    let cash: Decimal =
        ledger_core::kernel::total_of(tiles.iter().filter(|t| !t.card), |t| t.balance).unwrap();
    assert_eq!(cash, b.kpis.cash, "the cash tiles add up to cash on hand");
    // Expected in and out are the upcoming items' positive and negative
    // amounts, exactly.
    let up = crate::pages::cash::upcoming(&b);
    let (inflow, outflow) = crate::pages::cash::upcoming_totals(&up);
    let mut i = Decimal::ZERO;
    let mut o = Decimal::ZERO;
    for u in &up {
        let a = u.amount.expect("the demo's items are exact");
        if a > Decimal::ZERO {
            i = Amount::checked_add(i, a).unwrap();
        } else {
            o = Amount::checked_sub(o, a).unwrap();
        }
    }
    assert_eq!((inflow, outflow), (Some(i), Some(o)));

    let (view, cx) = open(cx, b.clone(), 1440.0, 3600.0);
    click(cx, "nav-cash");
    assert_eq!(route(&view, cx), Route::Cash);
    assert!(drawn(cx, "cash") && !drawn(cx, "unported"));
    for s in [
        "cash-balance-card",
        "cash-months-card",
        "runway",
        "coming-up-card",
        "outflows-card",
    ] {
        assert!(drawn(cx, s), "{s}");
    }
    // A tile opens its account on the default dates, whatever a report
    // left behind.
    view.update(cx, |v, _| {
        v.tab_mut().unwrap().pages.account_range =
            RegisterRange::Dates(today() - Months::new(1), today())
    });
    click(cx, "cash-tile-0");
    assert_eq!(route(&view, cx), Route::Account(tiles[0].account));
    assert_eq!(
        pages(&view, cx, |p| p.account_range),
        RegisterRange::Default
    );
    mouse_back(cx);
    assert_eq!(route(&view, cx), Route::Cash);
    // Coming up opens what is due.
    {
        let r = up
            .first()
            .and_then(|u| u.route.clone())
            .expect("something is coming up");
        click(cx, "upcoming-0");
        assert_eq!(route(&view, cx), r);
        mouse_back(cx);
    }
    // The biggest payment opens its entry.
    let out = crate::pages::cash::biggest_outflows_of(&b);
    {
        let e = out.first().expect("a payment in the last 30 days");
        click(cx, "outflow-0");
        assert_eq!(route(&view, cx), Route::Entry(e.id));
        mouse_back(cx);
    }
    assert_eq!(route(&view, cx), Route::Cash);
}

#[gpui::test]
fn profit_drills_to_months_accounts_and_projects(cx: &mut TestAppContext) {
    let (_dir, b) = demo_books();
    let months = crate::pages::profit::months(&b);
    assert!(!months.is_empty(), "the demo has months");
    // Each month's net is its income less its spending.
    for m in &months {
        assert_eq!(m.net(), Amount::checked_sub(m.revenue, m.expenses).unwrap());
    }
    let (view, cx) = open(cx, b.clone(), 1440.0, 4000.0);
    click(cx, "nav-profit");
    assert_eq!(route(&view, cx), Route::Profit);
    assert!(drawn(cx, "profit") && !drawn(cx, "unported"));
    // A month's bars open that month's profit and loss.
    let last = months.len() - 1;
    click(cx, &format!("bar-month-{last}"));
    assert_eq!(route(&view, cx), Route::Reports(ReportKind::ProfitAndLoss));
    assert_eq!(
        pages(&view, cx, |p| p.report_range),
        Range::Custom(months[last].start, months[last].end)
    );
    mouse_back(cx);
    // The table lists the newest month first.
    click(cx, "month-row-0");
    assert_eq!(
        pages(&view, cx, |p| p.report_range),
        Range::Custom(months[last].start, months[last].end)
    );
    mouse_back(cx);
    // A spending category opens its account over the last three months.
    let rows = crate::pages::profit::spending_rows(&b);
    {
        let r = rows.first().expect("spending");
        let id = b.ledger.chart().find_by_code(&r.code).unwrap().id;
        click(cx, "spending-row-0");
        assert_eq!(route(&view, cx), Route::Account(id));
        assert_eq!(
            pages(&view, cx, |p| p.account_range),
            RegisterRange::Dates(b.month_start() - Months::new(3), b.today)
        );
        // The register shows exactly those dates.
        assert!(drawn(cx, "register-range"));
        mouse_back(cx);
    }
    // A project opens its project.
    let classes = crate::pages::profit::by_class_rows(&b);
    {
        let c = classes.first().expect("a project");
        click(cx, "project-0");
        assert_eq!(route(&view, cx), Route::Project(c.0));
        mouse_back(cx);
    }
    assert_eq!(route(&view, cx), Route::Profit);
    if let Ok((rows, total)) = crate::pages::profit::by_customer_rows(&b) {
        let sum = ledger_core::kernel::total_of(rows.iter(), |r| r.1).unwrap();
        assert_eq!(sum, total, "the customers add up to the invoiced total");
        if !rows.is_empty() {
            assert!(drawn(cx, "customer-0"));
        }
    }
}

#[gpui::test]
fn the_chart_and_an_accounts_register(cx: &mut TestAppContext) {
    let (_dir, b) = demo_books();
    let (view, cx) = open(cx, b.clone(), 1440.0, 6000.0);
    click(cx, "nav-accounts");
    assert_eq!(route(&view, cx), Route::Accounts);
    assert!(drawn(cx, "accounts") && !drawn(cx, "unported"));
    // Showing accounts with no activity shows at least as many.
    let used: usize = crate::pages::accounts::chart_groups(&b, false)
        .iter()
        .map(|g| g.1.len())
        .sum();
    let every: usize = crate::pages::accounts::chart_groups(&b, true)
        .iter()
        .map(|g| g.1.len())
        .sum();
    assert!(every >= used);
    // Every account in the list is drawn, and the toggle shows the
    // whole chart (the demo uses every account, so the lists match).
    for show in [false, true] {
        for g in crate::pages::accounts::chart_groups(&b, show) {
            for a in g.1 {
                assert!(drawn(cx, &format!("account-{}", a.code)), "{}", a.code);
            }
        }
        click(cx, "show-empty");
        assert_eq!(pages(&view, cx, |p| p.accounts.show_empty), !show);
    }
    // The first cash account: its register.
    let cash = b.cash_accounts[0];
    let code = b.ledger.chart().get(cash).unwrap().code.clone();
    view.update(cx, |v, _| {
        v.tab_mut().unwrap().pages.account_range = RegisterRange::All
    });
    click(cx, &format!("account-{code}"));
    assert_eq!(route(&view, cx), Route::Account(cash));
    assert_eq!(
        pages(&view, cx, |p| p.account_range),
        RegisterRange::Default
    );
    assert!(drawn(cx, "register"));
    // The register's ending balance is the books' balance on its last day.
    let (s, e) = RegisterRange::Default.dates(&b);
    let gl = ledger_core::reports::general_ledger(&b.ledger, s, e).unwrap();
    let acct = gl.accounts.iter().find(|a| a.code == code).unwrap();
    assert_eq!(acct.ending_balance, b.balance_on(cash, e));
    // All dates and back.
    click(cx, "register-range-toggle");
    assert_eq!(pages(&view, cx, |p| p.account_range), RegisterRange::All);
    click(cx, "register-range-toggle");
    assert_eq!(
        pages(&view, cx, |p| p.account_range),
        RegisterRange::Default
    );
    // The newest posting opens its entry.
    let newest = acct.postings.last().unwrap().entry_id;
    click(cx, "register-row-1");
    assert_eq!(route(&view, cx), Route::Entry(newest));
    mouse_back(cx);
    assert_eq!(route(&view, cx), Route::Account(cash));
    // Right-click: copy the balance, as plain digits.
    right_click(cx, "register-row-1");
    assert!(drawn(cx, "register-menu-1"));
    click(cx, "copy-row-1-balance");
    let copied = cx.read_from_clipboard().and_then(|c| c.text()).unwrap();
    let want =
        crate::fmt::plain(&crate::fmt::money(acct.postings.last().unwrap().balance)).unwrap();
    assert_eq!(copied, want);
    // Copy the balance today.
    click(cx, "copy-balance");
    let copied = cx.read_from_clipboard().and_then(|c| c.text()).unwrap();
    assert_eq!(
        copied,
        crate::fmt::plain(&crate::fmt::dollars(b.balance_on(cash, b.today))).unwrap()
    );
    // Find in transactions hands the account over.
    click(cx, "find-in-transactions");
    assert_eq!(route(&view, cx), Route::Transactions);
    assert_eq!(pages(&view, cx, |p| p.accounts.find_account), Some(cash));
    mouse_back(cx);
    // A reconciliation opens from the account.
    {
        assert!(!b.reconciliations_for(cash).is_empty());
        let newest = b.reconciliations_for(cash).last().unwrap().id;
        click(cx, "reconciliation-0");
        assert_eq!(route(&view, cx), Route::Reconciliation(newest));
        mouse_back(cx);
    }
    // A drill-down's dates are the register's (Reports hands them over).
    let d = (today() - Months::new(2), today() - Months::new(1));
    view.update(cx, |v, _| {
        v.tab_mut().unwrap().pages.account_range = RegisterRange::Dates(d.0, d.1)
    });
    go(&view, cx, Route::Account(cash));
    assert_eq!(
        pages(&view, cx, |p| p.account_range),
        RegisterRange::Dates(d.0, d.1)
    );
    assert!(drawn(cx, "register") || drawn(cx, "register-empty"));
}

#[gpui::test]
fn a_reconciliation_and_its_lines(cx: &mut TestAppContext) {
    let (_dir, b) = demo_books();
    let recs: Vec<u64> = b
        .cash_accounts
        .iter()
        .chain(b.card_accounts.iter())
        .flat_map(|a| b.reconciliations_for(*a))
        .map(|r| r.id)
        .collect();
    assert!(!recs.is_empty(), "the demo reconciles its accounts");
    for id in &recs {
        let r = b.reconciliation(*id).unwrap();
        // Every line through the statement date is cleared or
        // outstanding: together they are the books' balance then.
        let all = crate::pages::reconciliation::lines(&b, r);
        let cleared: Vec<_> = all.iter().filter(|l| l.5).collect();
        let outstanding: Vec<_> = all.iter().filter(|l| !l.5).collect();
        let sum = Amount::checked_add(
            crate::pages::reconciliation::cleared_total(&cleared),
            crate::pages::reconciliation::cleared_total(&outstanding),
        )
        .unwrap();
        assert_eq!(
            sum,
            b.balance_on(r.account_id, r.statement_date),
            "rec {id}"
        );
    }
    let id = recs[0];
    let r = b.reconciliation(id).unwrap().clone();
    let (view, cx) = open(cx, b.clone(), 1440.0, 6000.0);
    go(&view, cx, Route::Reconciliation(id));
    assert!(drawn(cx, "reconciliation") && !drawn(cx, "unported"));
    assert!(drawn(cx, "cleared-summary") && drawn(cx, "statement-balance"));
    click(cx, "copy-statement-balance");
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()).unwrap(),
        r.statement_balance.to_string()
    );
    let all = crate::pages::reconciliation::lines(&b, &r);
    {
        let l = all.iter().find(|l| l.5).expect("a cleared line");
        click(cx, "cleared-0");
        assert_eq!(route(&view, cx), Route::Entry(l.0));
        mouse_back(cx);
    }
    click(cx, "statement-file");
    assert_eq!(route(&view, cx), Route::Document(r.attachment_id));
    mouse_back(cx);
    {
        assert!(!crate::pages::reconciliation::history(&b, id).is_empty());
        let seq = crate::pages::reconciliation::history(&b, id)[0].seq;
        click(cx, "history-0");
        assert_eq!(route(&view, cx), Route::JournalEvent(seq));
        mouse_back(cx);
    }
    click(cx, "reconciliation-account");
    assert_eq!(route(&view, cx), Route::Account(r.account_id));
    // A reconciliation not in the books says so.
    go(&view, cx, Route::Reconciliation(999_999));
    assert!(drawn(cx, "reconciliation-missing"));
}

#[gpui::test]
fn the_financial_pages_fit_phone_and_desktop(cx: &mut TestAppContext) {
    let (_dir, b) = demo_books();
    let rec = b
        .cash_accounts
        .iter()
        .flat_map(|a| b.reconciliations_for(*a))
        .map(|r| r.id)
        .next()
        .unwrap();
    let routes = [
        (Route::Cash, "cash"),
        (Route::Profit, "profit"),
        (Route::Accounts, "accounts"),
        (Route::Account(b.cash_accounts[0]), "account"),
        (Route::Reconciliation(rec), "reconciliation"),
    ];
    let (view, cx) = open(cx, b.clone(), 360.0, 400.0);
    for (w, h) in [(360.0, 400.0), (1440.0, 920.0)] {
        cx.simulate_resize(size(px(w), px(h)));
        for (r, s) in &routes {
            go(&view, cx, r.clone());
            let page = cx
                .debug_bounds(sel(s))
                .unwrap_or_else(|| panic!("{s} at {w}"));
            assert!(
                page.origin.x + page.size.width <= px(w) + px(0.5),
                "{s} fits {w} px"
            );
            assert!(!drawn(cx, "unported"));
        }
    }
    // Wide, the cash charts sit side by side; narrow, stacked.
    go(&view, cx, Route::Cash);
    let a = cx.debug_bounds("cash-balance-card").unwrap();
    let m = cx.debug_bounds("cash-months-card").unwrap();
    assert_eq!(a.origin.y, m.origin.y, "side by side at 1440");
    cx.simulate_resize(size(px(360.0), px(400.0)));
    cx.run_until_parked();
    let a = cx.debug_bounds("cash-balance-card").unwrap();
    let m = cx.debug_bounds("cash-months-card").unwrap();
    assert!(m.origin.y > a.origin.y, "stacked at 360");
}
