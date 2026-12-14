//! Headless tests of the GPUI Reports page over the real demo books
//! (demo.rs in a temp folder): never the live books, never a window.

use super::super::app::WbApp;
use super::{Copied, Pdf, kind_key};
use crate::books::Books;
use crate::data::{Source, load_once};
use crate::nav::{ReportKind, Route};
use crate::pages::accounts::RegisterRange;
use crate::pages::reports::model::{self, Body, Columns, Compare, GROUPS, Range, Setup};
use gpui::{
    Entity, Modifiers, MouseButton, NavigationDirection, TestAppContext, VisualTestContext, px,
    size,
};
use std::sync::Arc;

fn today() -> chrono::NaiveDate {
    chrono::NaiveDate::from_ymd_opt(2026, 3, 18).unwrap()
}

fn demo_books() -> (tempfile::TempDir, Arc<Books>) {
    let dir = tempfile::tempdir().unwrap();
    crate::demo::build(dir.path(), today()).expect("the demo books build");
    let books = load_once(&Source {
        data_dir: dir.path().join("books-data"),
        today: Some(today()),
    })
    .expect("the demo books load");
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

fn route(view: &Entity<WbApp>, cx: &mut VisualTestContext) -> Route {
    view.read_with(cx, |v, _| v.route().cloned().expect("a tab"))
}

fn go(view: &Entity<WbApp>, cx: &mut VisualTestContext, r: Route) {
    view.update(cx, |v, cx| v.go(r, cx));
    cx.run_until_parked();
}

fn mouse_back(cx: &mut VisualTestContext) {
    let at = cx.debug_bounds("crumb").expect("top bar").center();
    let b = MouseButton::Navigate(NavigationDirection::Back);
    cx.simulate_mouse_down(at, b, Modifiers::none());
    cx.simulate_mouse_up(at, b, Modifiers::none());
    cx.run_until_parked();
}

fn setup_of(view: &Entity<WbApp>, cx: &mut VisualTestContext) -> Setup {
    view.read_with(cx, |v, _| {
        let pg = &v.tab().unwrap().pages;
        Setup {
            range: pg.report_range,
            columns: pg.reports.columns,
            compare: pg.reports.compare,
        }
    })
}

/// Every report kind draws, at desktop and at phone size: the side list
/// wide, the picker narrow, never the "not ported" notice; each body is
/// the model's (a table, the ledger, the worksheet, or the engine's
/// reason).
#[gpui::test]
fn every_report_kind_draws_wide_and_narrow(cx: &mut TestAppContext) {
    let (_dir, books) = demo_books();
    let b = books.clone();
    let (view, cx) = cx.add_window_view(move |_, cx| WbApp::with_books(vec![b], cx));
    for (w, h, wide) in [(1440.0, 920.0, true), (360.0, 400.0, false)] {
        cx.simulate_resize(size(px(w), px(h)));
        for (_, kinds) in GROUPS {
            for k in kinds.iter().copied() {
                go(&view, cx, Route::Reports(k));
                assert!(drawn(cx, "report"), "{k:?} at {w}");
                assert!(!drawn(cx, "unported"), "{k:?} at {w}");
                assert_eq!(drawn(cx, "report-list"), wide, "{k:?} at {w}");
                assert_eq!(drawn(cx, "report-kind"), !wide, "{k:?} at {w}");
                assert!(drawn(cx, "report-range"), "{k:?}");
                let built = model::build(&books, k, &Setup::default());
                let what = match built.body {
                    Body::Table(_) | Body::Vendor1099 { .. } => "report-card",
                    Body::Ledger(_) => "report-gl",
                    Body::Refused(_) => "report-refused",
                };
                assert!(drawn(cx, what), "{k:?} at {w}: {what}");
                assert_eq!(
                    drawn(cx, "report-columns"),
                    model::controls(k, &Setup::default()).splittable,
                    "{k:?}"
                );
            }
        }
    }
}

/// The numbers are ledger-core's: the P&L's net income and the balance
/// sheet's totals as the page builds them equal the statements'.
#[gpui::test]
fn the_numbers_are_the_ledgers(_cx: &mut TestAppContext) {
    let (_dir, b) = demo_books();
    let (s, e) = Range::YearToDate.dates(&b);
    let pnl = ledger_core::reports::profit_and_loss_for_period(&b.ledger, s, e, None).unwrap();
    let rows = super::built_rows(&b, ReportKind::ProfitAndLoss, &Setup::default());
    let net = rows
        .iter()
        .find(|r| r.0 == "Net income")
        .expect("net income");
    assert_eq!(net.1[0], crate::fmt::accounting(pnl.net_income()));
    let bs = ledger_core::reports::balance_sheet_as_of(&b.ledger, e).unwrap();
    let rows = super::built_rows(&b, ReportKind::BalanceSheet, &Setup::default());
    let assets = rows
        .iter()
        .find(|r| r.0 == "Total assets")
        .expect("total assets");
    assert_eq!(assets.1[0], crate::fmt::accounting(bs.total_assets));
}

/// Every control and link of the page, by simulated mouse.
#[gpui::test]
fn every_reports_interaction(cx: &mut TestAppContext) {
    let (_dir, books) = demo_books();
    let downloads = tempfile::tempdir().unwrap();
    let b = books.clone();
    let (view, cx) = cx.add_window_view(move |_, cx| WbApp::with_books(vec![b], cx));
    cx.simulate_resize(size(px(1440.0), px(4000.0)));
    go(&view, cx, Route::Reports(ReportKind::ProfitAndLoss));

    // The side list opens each report.
    click(
        cx,
        &format!("report-kind-{}", kind_key(ReportKind::BalanceSheet)),
    );
    assert_eq!(route(&view, cx), Route::Reports(ReportKind::BalanceSheet));
    click(
        cx,
        &format!("report-kind-{}", kind_key(ReportKind::ProfitAndLoss)),
    );

    // The range menu: open, pick "Last month"; a press outside closes it.
    click(cx, "report-range");
    assert!(drawn(cx, "report-range-menu"));
    click(cx, "report-range-item-1");
    assert!(!drawn(cx, "report-range-menu"));
    assert_eq!(setup_of(&view, cx).range, Range::LastMonth);
    click(cx, "report-range");
    click(cx, "report-subtitle");
    assert!(!drawn(cx, "report-range-menu"));

    // Split by month: a column per month; the comparison hides.
    click(cx, "report-columns-months");
    assert_eq!(setup_of(&view, cx).columns, Columns::Month);
    assert!(!drawn(cx, "report-compare"));
    click(cx, "report-columns-total");

    // Compare with the prior year: change and % columns.
    click(cx, "report-compare");
    click(cx, "report-compare-item-2");
    assert_eq!(setup_of(&view, cx).compare, Compare::PriorYear);
    let built = model::build(&books, ReportKind::ProfitAndLoss, &setup_of(&view, cx));
    let t = built.table().unwrap();
    assert_eq!(&t.columns[2..], ["Change", "%"]);

    // Custom dates: the fields show the range; typing sets it, in order.
    click(cx, "report-range");
    click(cx, &format!("report-range-item-{}", Range::PRESETS.len()));
    assert!(drawn(cx, "report-dates"));
    let (from, to) = view.read_with(cx, |v, _| {
        let c = v.tab().unwrap().pages.reports.custom.as_ref().unwrap();
        (c.from.clone(), c.to.clone())
    });
    let d = |y, m, day| chrono::NaiveDate::from_ymd_opt(y, m, day).unwrap();
    to.update(cx, |f, cx| f.set_text("2026-01-01", cx));
    from.update(cx, |f, cx| f.set_text("2026-02-28", cx));
    cx.run_until_parked();
    assert_eq!(
        setup_of(&view, cx).range,
        Range::Custom(d(2026, 1, 1), d(2026, 2, 28))
    );
    from.update(cx, |f, cx| f.set_text("not a date", cx));
    assert!(drawn(cx, "report-dates"));
    from.update(cx, |f, cx| f.set_text("2026-01-01", cx));
    cx.run_until_parked();

    // A range set elsewhere (a month bar) shows its dates and a button.
    view.update(cx, |v, cx| {
        v.tab_mut().unwrap().pages.report_range = Range::Custom(d(2026, 2, 1), d(2026, 2, 28));
        cx.notify();
    });
    assert!(drawn(cx, "report-change-dates"));
    click(cx, "report-change-dates");
    assert!(drawn(cx, "report-dates"));

    // An amount drills to its account for exactly its dates; mouse Back
    // returns to the report as it was.
    let su = setup_of(&view, cx);
    let built = model::build(&books, ReportKind::ProfitAndLoss, &su);
    let t = built.table().unwrap();
    let (ri, ci, drill) = t
        .rows
        .iter()
        .enumerate()
        .find_map(|(ri, r)| {
            r.cells
                .iter()
                .enumerate()
                .find_map(|(ci, c)| c.drill.map(|d| (ri, ci, d)))
        })
        .expect("a drillable amount");
    click(cx, &format!("report-cell-{ri}-{ci}"));
    assert_eq!(route(&view, cx), Route::Account(drill.account));
    assert_eq!(
        view.read_with(cx, |v, _| v.tab().unwrap().pages.account_range),
        RegisterRange::Dates(drill.start, drill.end)
    );
    mouse_back(cx);
    assert_eq!(route(&view, cx), Route::Reports(ReportKind::ProfitAndLoss));
    assert_eq!(setup_of(&view, cx), su);

    // An amount with no drill-down copies its plain decimal.
    let (ri, ci) = t
        .rows
        .iter()
        .enumerate()
        .find_map(|(ri, r)| {
            r.cells
                .iter()
                .position(|c| c.drill.is_none() && c.value.is_some())
                .map(|ci| (ri, ci))
        })
        .expect("a total");
    click(cx, &format!("report-cell-{ri}-{ci}"));
    let v = t.rows[ri].cells[ci].value.unwrap();
    let copied = cx.read_from_clipboard().and_then(|c| c.text()).unwrap();
    assert_eq!(Some(copied), crate::fmt::plain(&crate::fmt::accounting(v)));
    assert_eq!(
        view.read_with(cx, |v, _| v.tab().unwrap().pages.reports.copied),
        Some(Copied::Cell(ri, ci))
    );

    // Copy for a spreadsheet: the table as tab-separated values.
    click(cx, "report-copy");
    let copied = cx.read_from_clipboard().and_then(|c| c.text()).unwrap();
    assert_eq!(copied, t.tsv());

    // Save PDF: typeset, saved to the downloads folder (opened outside
    // tests), and the page says where.
    view.update(cx, |app, _| {
        app.tab_mut().unwrap().pages.reports.downloads = Some(downloads.path().into());
    });
    click(cx, "report-pdf");
    cx.run_until_parked();
    let pdf = view.read_with(cx, |v, _| {
        v.tab().unwrap().pages.reports.pdf.borrow().clone()
    });
    let Pdf::Done {
        result: Ok(path), ..
    } = pdf
    else {
        panic!("no PDF: {pdf:?}")
    };
    assert_eq!(path.parent(), Some(downloads.path()));
    assert!(std::fs::read(&path).unwrap().starts_with(b"%PDF"));
    assert!(drawn(cx, "report-pdf-status"));
    let _ = std::fs::remove_file(&path);

    // The general ledger: a posting opens its entry; the account its
    // register for the ledger's dates.
    go(&view, cx, Route::Reports(ReportKind::GeneralLedger));
    view.update(cx, |v, cx| {
        v.tab_mut().unwrap().pages.report_range = Range::YearToDate;
        cx.notify();
    });
    let built = model::build(&books, ReportKind::GeneralLedger, &setup_of(&view, cx));
    let Body::Ledger(g) = &built.body else {
        panic!("no ledger")
    };
    let first = g
        .accounts
        .iter()
        .find(|a| !a.postings.is_empty() || !a.beginning_balance.is_zero())
        .unwrap();
    if let Some(post) = first.postings.first() {
        click(cx, "gl-post-0-0");
        assert_eq!(route(&view, cx), Route::Entry(post.entry_id));
        mouse_back(cx);
    }
    click(cx, "gl-account-0");
    assert!(matches!(route(&view, cx), Route::Account(_)));
    assert_eq!(
        view.read_with(cx, |v, _| v.tab().unwrap().pages.account_range),
        RegisterRange::Dates(built.start, built.end)
    );

    // Narrow: the picker menu opens another report.
    cx.simulate_resize(size(px(360.0), px(2000.0)));
    go(&view, cx, Route::Reports(ReportKind::ProfitAndLoss));
    click(cx, "report-kind");
    let i = GROUPS
        .iter()
        .flat_map(|(_, k)| k.iter())
        .position(|k| *k == ReportKind::TrialBalance)
        .unwrap();
    click(cx, &format!("report-kind-item-{i}"));
    assert_eq!(route(&view, cx), Route::Reports(ReportKind::TrialBalance));
}

#[gpui::test]
fn switching_tabs_during_export_keeps_the_result_in_the_source_tab(cx: &mut TestAppContext) {
    let (_dir, books) = demo_books();
    let downloads = tempfile::tempdir().unwrap();
    let built = model::build(&books, ReportKind::ProfitAndLoss, &Setup::default());
    let (view, cx) =
        cx.add_window_view(move |_, cx| WbApp::with_books(vec![books.clone(), books], cx));
    view.update(cx, |app, cx| {
        app.tab_mut().unwrap().pages.reports.downloads = Some(downloads.path().into());
        super::start_pdf(app, &built.table().unwrap(), &built.pdf, cx);
        app.activate(1, cx);
    });
    cx.run_until_parked();
    view.read_with(cx, |app, _| {
        assert_eq!(*app.tabs()[1].pages.reports.pdf.borrow(), Pdf::Idle);
        assert!(matches!(
            *app.tabs()[0].pages.reports.pdf.borrow(),
            Pdf::Done { result: Ok(ref path), .. } if path.parent() == Some(downloads.path())
        ));
    });
}
