//! View opens a valid `books.show` suggestion at the right place.
//!
//! Pure resolver checks (`show_resolve_...`) run by default; full GPUI viewer
//! integration tests run under `gpui-tests` (`src/ui/connect_tests.rs` also
//! checks `books_show` for connect/ops flow).

#[cfg(feature = "gpui-tests")]
#[path = "support/gpui.rs"]
mod gpui_support;

use chrono::NaiveDate;
use ledger_gui::books::Books;
use ledger_gui::nav::{ReportKind, Route};
#[cfg(feature = "gpui-tests")]
use ledger_gui::pages::accounts::RegisterRange;
use ledger_gui::pages::reports::{Columns, Compare, Range};
use ledger_gui::{Source, data, show};
use ledger_store::ops::ViewerTarget;
use std::sync::Arc;

fn day(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

fn demo_books_at(today: NaiveDate) -> (tempfile::TempDir, Arc<Books>) {
    let dir = tempfile::Builder::new()
        .prefix("wb-gui-show-")
        .tempdir()
        .expect("tempdir");
    ledger_gui::demo::build(dir.path(), today).expect("demo books build");
    let books = data::load_once(&Source {
        data_dir: dir.path().join("books-data"),
        today: Some(today),
    })
    .expect("demo books load");
    (dir, Arc::new(books))
}

#[cfg(feature = "gpui-tests")]
fn apply_show(
    view: &gpui::Entity<ledger_gui::ui::WbApp>,
    cx: &mut gpui::VisualTestContext,
    target: ViewerTarget,
) {
    view.update(cx, |app, cx| {
        app.tab_mut().unwrap().show(target);
        cx.notify();
    });
    cx.run_until_parked();
}

/// Pure resolver checks (BS-period-3, defects 15-16), always run by default.
#[test]
fn show_resolve_matches_valid_and_refuses_inverted_targets() {
    let today = day(2026, 10, 20);
    let (_dir, books) = demo_books_at(today);

    for target in [
        ViewerTarget::Entry { entry_id: u64::MAX },
        ViewerTarget::Document {
            attachment_id: u64::MAX,
        },
    ] {
        assert_eq!(show::resolve(&books, target), None);
    }

    let shown = show::resolve(
        &books,
        ViewerTarget::Report {
            report: "profit_and_loss".into(),
            start: None,
            end: Some("2025-06-30".into()),
            columns: None,
            compare: None,
        },
    )
    .expect("end-only report resolves");
    assert_eq!(shown.route, Route::Reports(ReportKind::ProfitAndLoss));
    assert_eq!(
        shown.report,
        Some((
            Columns::Total,
            Compare::None,
            Range::Custom(day(2025, 1, 1), day(2025, 6, 30)),
        ))
    );

    assert!(
        show::resolve(
            &books,
            ViewerTarget::Report {
                report: "profit_and_loss".into(),
                start: Some("2026-12-31".into()),
                end: Some("2026-01-01".into()),
                columns: None,
                compare: None,
            },
        )
        .is_none()
    );
    assert!(
        show::resolve(
            &books,
            ViewerTarget::Account {
                code: "9999".into(),
                start: None,
                end: None,
            },
        )
        .is_none()
    );
}

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn accepted_suggestions_navigate_the_viewer(cx: &mut gpui::TestAppContext) {
    let today = day(2026, 10, 12);
    let (_dir, books) = demo_books_at(today);
    let rent = books.ledger.chart().find_by_code("6200").unwrap().id;
    let laptop = books.ledger.asset_by_tag("js-0001").unwrap().id;
    let (view, cx) = gpui_support::open_app(
        cx,
        books.clone(),
        gpui::size(gpui::px(1440.0), gpui::px(920.0)),
    );

    // "Compare this quarter's P&L with the same quarter last year, by month."
    apply_show(
        &view,
        cx,
        ViewerTarget::Report {
            report: "profit_and_loss".into(),
            start: Some("2026-07-01".into()),
            end: Some("2026-09-30".into()),
            columns: Some("month".into()),
            compare: Some("prior_year".into()),
        },
    );
    assert_eq!(
        gpui_support::route(&view, cx),
        Route::Reports(ReportKind::ProfitAndLoss)
    );
    gpui_support::require_bounds(cx, "report");
    view.read_with(cx, |app, _| {
        let pages = &app.tab().unwrap().pages;
        assert_eq!(
            pages.report_range,
            Range::Custom(day(2026, 7, 1), day(2026, 9, 30))
        );
        assert_eq!(pages.reports.columns, Columns::Month);
        assert_eq!(pages.reports.compare, Compare::PriorYear);
    });

    // "Show me the rent account for the summer."
    apply_show(
        &view,
        cx,
        ViewerTarget::Account {
            code: "6200".into(),
            start: Some("2026-06-01".into()),
            end: Some("2026-08-31".into()),
        },
    );
    assert_eq!(gpui_support::route(&view, cx), Route::Account(rent));
    gpui_support::require_bounds(cx, "account");
    view.read_with(cx, |app, _| {
        assert_eq!(
            app.tab().unwrap().pages.account_range,
            RegisterRange::Dates(day(2026, 6, 1), day(2026, 8, 31))
        );
    });

    // "Find every Adobe charge."
    apply_show(
        &view,
        cx,
        ViewerTarget::Search {
            query: "adobe".into(),
        },
    );
    assert_eq!(gpui_support::route(&view, cx), Route::Transactions);
    gpui_support::require_bounds(cx, "transactions");
    let query = view.read_with(cx, |app, cx| {
        app.tab()
            .unwrap()
            .pages
            .transactions
            .search
            .as_ref()
            .map(|f| f.read(cx).text().to_string())
    });
    assert_eq!(query.as_deref(), Some("adobe"));

    // "Show me the asset register", "the laptop", "the register at June 30".
    apply_show(
        &view,
        cx,
        ViewerTarget::Page {
            page: "assets".into(),
        },
    );
    assert_eq!(gpui_support::route(&view, cx), Route::Assets);
    gpui_support::require_bounds(cx, "assets");
    apply_show(&view, cx, ViewerTarget::Asset { asset_id: laptop });
    assert_eq!(gpui_support::route(&view, cx), Route::Asset(laptop));
    gpui_support::require_bounds(cx, "asset");
    apply_show(
        &view,
        cx,
        ViewerTarget::Report {
            report: "fixed_asset_register".into(),
            start: None,
            end: Some("2026-06-30".into()),
            columns: None,
            compare: None,
        },
    );
    assert_eq!(
        gpui_support::route(&view, cx),
        Route::Reports(ReportKind::FixedAssetRegister)
    );
    view.read_with(cx, |app, _| {
        assert!(matches!(
            app.tab().unwrap().pages.report_range,
            Range::Custom(_, e) if e == day(2026, 6, 30)
        ));
    });

    // An unknown asset is ignored.
    apply_show(&view, cx, ViewerTarget::Asset { asset_id: 999 });
    assert_eq!(
        gpui_support::route(&view, cx),
        Route::Reports(ReportKind::FixedAssetRegister)
    );
    apply_show(
        &view,
        cx,
        ViewerTarget::Search {
            query: "adobe".into(),
        },
    );
    assert_eq!(gpui_support::route(&view, cx), Route::Transactions);

    // Unknown accounts are ignored, not crashes.
    apply_show(
        &view,
        cx,
        ViewerTarget::Account {
            code: "9999".into(),
            start: None,
            end: None,
        },
    );
    assert_eq!(gpui_support::route(&view, cx), Route::Transactions);
}

/// Defect 15, repros 1.1.1-1.1.2 (BS-period-3): a target the viewer
/// can't honour is ignored whole, never swapped or guessed: a start after
/// the end (an earlier writer's, or a hand-edited ops/show.jsonl), text
/// that isn't a date, an unknown split or comparison. The page, the
/// report's range and split, and the register's range stay as they were.
#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn show_never_swaps_an_inverted_target_defect_15(cx: &mut gpui::TestAppContext) {
    let (_dir, books) = demo_books_at(day(2026, 10, 20));
    let (view, cx) =
        gpui_support::open_app(cx, books, gpui::size(gpui::px(1440.0), gpui::px(920.0)));
    view.update(cx, |app, cx| {
        let pages = &mut app.tab_mut().unwrap().pages;
        pages.report_range = Range::LastMonth;
        pages.reports.columns = Columns::Quarter;
        pages.account_range = RegisterRange::All;
        cx.notify();
    });
    cx.run_until_parked();

    let report =
        |start: Option<&str>, end: Option<&str>, columns: Option<&str>, compare: Option<&str>| {
            ViewerTarget::Report {
                report: "profit_and_loss".into(),
                start: start.map(Into::into),
                end: end.map(Into::into),
                columns: columns.map(Into::into),
                compare: compare.map(Into::into),
            }
        };
    for target in [
        report(Some("2026-12-31"), Some("2026-01-01"), None, None),
        report(Some("2027-01-01"), None, None, None),
        report(Some("January"), None, None, None),
        report(None, Some("2026-13-01"), None, None),
        report(None, None, Some("weekly"), None),
        report(None, None, None, Some("prior_decade")),
        ViewerTarget::Account {
            code: "1000".into(),
            start: Some("2026-12-31".into()),
            end: Some("2026-01-01".into()),
        },
        ViewerTarget::Account {
            code: "1000".into(),
            start: Some("2027-01-01".into()),
            end: None,
        },
    ] {
        apply_show(&view, cx, target.clone());
        assert_eq!(
            gpui_support::route(&view, cx),
            Route::Overview,
            "{target:?}"
        );
        view.read_with(cx, |app, _| {
            let pages = &app.tab().unwrap().pages;
            assert_eq!(pages.report_range, Range::LastMonth, "{target:?}");
            assert_eq!(pages.reports.columns, Columns::Quarter, "{target:?}");
            assert_eq!(pages.reports.compare, Compare::None, "{target:?}");
            assert_eq!(pages.account_range, RegisterRange::All, "{target:?}");
        });
    }
}

/// Defect 16, repro 1.1.4 (BS-period-3): a report target with only an
/// end covers that end's fiscal year to it (2025-01-01 to 2025-06-30, not
/// the swapped 2025-06-30 to 2026-01-01); with no dates, the default (the
/// fiscal year to date, named "Year to date"); dates that are a preset's
/// show under its name; an account target with no dates opens the
/// register on the default.
#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn show_report_with_only_end_uses_that_years_start_defect_16(cx: &mut gpui::TestAppContext) {
    let today = day(2026, 10, 20);
    let (_dir, books) = demo_books_at(today);
    let (view, cx) = gpui_support::open_app(
        cx,
        books.clone(),
        gpui::size(gpui::px(1440.0), gpui::px(920.0)),
    );
    let report = |start: Option<&str>, end: Option<&str>| ViewerTarget::Report {
        report: "profit_and_loss".into(),
        start: start.map(Into::into),
        end: end.map(Into::into),
        columns: None,
        compare: None,
    };

    apply_show(&view, cx, report(None, Some("2025-06-30")));
    view.read_with(cx, |app, _| {
        assert_eq!(
            app.tab().unwrap().pages.report_range,
            Range::Custom(day(2025, 1, 1), day(2025, 6, 30))
        );
    });

    view.update(cx, |app, _| {
        app.tab_mut().unwrap().pages.report_range = Range::LastMonth;
    });
    apply_show(&view, cx, report(None, None));
    view.read_with(cx, |app, _| {
        assert_eq!(app.tab().unwrap().pages.report_range, Range::YearToDate);
    });
    assert_eq!(Range::YearToDate.dates(&books), (day(2026, 1, 1), today));

    // What books.show sends for no dates: the same, by name.
    apply_show(&view, cx, report(Some("2026-01-01"), Some("2026-10-20")));
    view.read_with(cx, |app, _| {
        assert_eq!(app.tab().unwrap().pages.report_range, Range::YearToDate);
    });

    apply_show(&view, cx, report(Some("2026-09-01"), Some("2026-09-30")));
    view.read_with(cx, |app, _| {
        assert_eq!(app.tab().unwrap().pages.report_range, Range::LastMonth);
    });

    // Only a start: through today.
    apply_show(&view, cx, report(Some("2026-03-15"), None));
    view.read_with(cx, |app, _| {
        assert_eq!(
            app.tab().unwrap().pages.report_range,
            Range::Custom(day(2026, 3, 15), today)
        );
    });

    // An account with no dates (an earlier writer's): the default.
    view.update(cx, |app, _| {
        app.tab_mut().unwrap().pages.account_range = RegisterRange::All;
    });
    apply_show(
        &view,
        cx,
        ViewerTarget::Account {
            code: "1000".into(),
            start: None,
            end: None,
        },
    );
    view.read_with(cx, |app, _| {
        assert_eq!(
            app.tab().unwrap().pages.account_range,
            RegisterRange::Default
        );
    });
    assert_eq!(
        RegisterRange::Default.dates(&books),
        (day(2026, 1, 1), today)
    );
}

/// Settled in design (P3, defect 16): an account's register opens on the
/// fiscal year to date with "Show all dates" one click away: after
/// books.show of an account (which sends the resolved dates), the button
/// shows every date, the books' first entry through today; from there,
/// "Fiscal year to date" goes back.
#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn show_all_dates_is_one_click_from_a_shown_register(cx: &mut gpui::TestAppContext) {
    let today = day(2026, 10, 20);
    let (_dir, books) = demo_books_at(today);
    let id = books.ledger.chart().find_by_code("1000").unwrap().id;
    let (view, cx) = gpui_support::open_app(
        cx,
        books.clone(),
        gpui::size(gpui::px(1440.0), gpui::px(3000.0)),
    );
    apply_show(
        &view,
        cx,
        ViewerTarget::Account {
            code: "1000".into(),
            start: Some("2026-01-01".into()),
            end: Some("2026-10-20".into()),
        },
    );
    assert_eq!(gpui_support::route(&view, cx), Route::Account(id));
    view.read_with(cx, |app, _| {
        assert_eq!(
            app.tab().unwrap().pages.account_range,
            RegisterRange::Dates(day(2026, 1, 1), today)
        );
    });

    assert_eq!(
        gpui_support::a11y_tree(cx)
            .by_element_id("register-range-toggle")
            .and_then(|n| n.label.as_deref()),
        Some("Show all dates")
    );
    gpui_support::click(cx, "register-range-toggle");
    view.read_with(cx, |app, _| {
        assert_eq!(app.tab().unwrap().pages.account_range, RegisterRange::All);
    });
    let first = books.kpis.first_entry.unwrap();
    assert_eq!(RegisterRange::All.dates(&books), (first.min(today), today));
    assert!(
        first < day(2026, 1, 1),
        "the demo's books began before this year"
    );

    assert_eq!(
        gpui_support::a11y_tree(cx)
            .by_element_id("register-range-toggle")
            .and_then(|n| n.label.as_deref()),
        Some("Fiscal year to date")
    );
    gpui_support::click(cx, "register-range-toggle");
    view.read_with(cx, |app, _| {
        assert_eq!(
            app.tab().unwrap().pages.account_range,
            RegisterRange::Default
        );
    });
}
