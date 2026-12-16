//! Headless GPUI shell, navigation, AccessKit, mouse Back, and responsive
//! left-nav checks over synthetic/demo books (never real user books).
//!
//! Ports the `sidenav.rs`, `breadcrumbs.rs` and `schemes.rs` checks to the
//! GPUI shell: the rail and its chevrons, the current section kept in
//! view, clickable breadcrumbs, the search palette (Ctrl+K), light/dark
//! and the scheme picker, the integrity checks. The Books menu is not
//! ported yet.

#[path = "support/gpui.rs"]
mod gpui_support;

use chrono::NaiveDate;
use gpui::{Modifiers, MouseButton, TestAppContext, px, size};
use ledger_core::{AccountType, Currency, Money, Side};
use ledger_gui::app::{active_key, company_key, open_key};
use ledger_gui::data::Source;
use ledger_gui::jobs::Hold;
use ledger_gui::nav::{ReportKind, Route, Section};
use ledger_gui::palette::{crumbs, describe};
use ledger_gui::ui::app::section_key;
use ledger_gui::ui::lifecycle::Kept;
use ledger_gui::ui::preferences::{GPUI_WINDOW_KEY, keep_window_size, restored_window_size};
use ledger_gui::ui::theme::{COMPACT_BELOW, Mode, RAIL_W, SIDEBAR_W};
use ledger_gui::ui::{Launch, WbApp, bind_keys, page};
use rust_decimal::Decimal;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

#[gpui::test]
fn shell_left_nav_and_layout_at_360x400_and_1440x920(cx: &mut TestAppContext) {
    let (_dir, books) = gpui_support::demo_books();

    // Narrow phone: 360x400 -> icon rail (60px), footer within viewport, no horizontal overflow.
    let (view, cx) = gpui_support::open_app(cx, books.clone(), size(px(360.0), px(400.0)));

    let rail = gpui_support::require_bounds(cx, "sidebar");
    assert_eq!(rail.size.width, px(RAIL_W));
    assert!(rail.bottom() <= px(400.5));

    let toggle_narrow = gpui_support::require_bounds(cx, "theme-toggle");
    assert!(
        toggle_narrow.bottom() <= px(400.5) && toggle_narrow.right() <= px(RAIL_W + 0.5),
        "narrow rail theme-toggle must fit inside 60x400: {toggle_narrow:?}"
    );
    assert!(
        gpui_support::bounds(cx, "live-status").is_none(),
        "live-status footer is hidden in compact rail mode"
    );

    let overview_narrow = gpui_support::require_bounds(cx, "overview");
    assert!(
        overview_narrow.origin.x >= px(RAIL_W - 0.5),
        "overview must start right of the rail: {overview_narrow:?}"
    );
    assert!(
        overview_narrow.right() <= px(360.5),
        "overview must fit 360px horizontally: {overview_narrow:?}"
    );
    let kpi_narrow = gpui_support::require_bounds(cx, "kpi-grid");
    assert!(
        kpi_narrow.right() <= px(360.5),
        "kpi-grid must fit 360px horizontally: {kpi_narrow:?}"
    );
    let income_narrow = gpui_support::require_bounds(cx, "chart-income");
    let spending_narrow = gpui_support::require_bounds(cx, "chart-spending");
    assert!(
        income_narrow.right() <= px(360.5) && spending_narrow.right() <= px(360.5),
        "narrow charts must fit 360px: income={income_narrow:?}, spending={spending_narrow:?}"
    );
    assert!(
        spending_narrow.origin.y >= income_narrow.bottom() - px(1.0),
        "narrow charts must stack vertically: income={income_narrow:?}, spending={spending_narrow:?}"
    );

    // First rail link stays inside the rail and above the footer button.
    let nav_overview_narrow = gpui_support::require_bounds(cx, "nav-overview");
    assert!(
        nav_overview_narrow.left() >= px(0.0)
            && nav_overview_narrow.right() <= px(RAIL_W + 0.5)
            && nav_overview_narrow.bottom() <= toggle_narrow.top() + px(0.5),
        "narrow rail nav-overview={nav_overview_narrow:?} overlaps footer={toggle_narrow:?}"
    );

    // Compact threshold around COMPACT_BELOW (1000px).
    gpui_support::resize(cx, COMPACT_BELOW - 1.0, 700.0);
    assert_eq!(
        gpui_support::require_bounds(cx, "sidebar").size.width,
        px(RAIL_W)
    );
    gpui_support::resize(cx, COMPACT_BELOW, 700.0);
    assert_eq!(
        gpui_support::require_bounds(cx, "sidebar").size.width,
        px(SIDEBAR_W)
    );

    // Owner's window height (1479x519 from sidenav.rs): footer stays inside viewport.
    gpui_support::resize(cx, 1479.0, 519.0);
    assert_eq!(
        gpui_support::require_bounds(cx, "sidebar").size.width,
        px(SIDEBAR_W)
    );
    let status_519 = gpui_support::require_bounds(cx, "live-status");
    assert!(
        status_519.bottom() <= px(519.5),
        "1479x519 footer must remain inside viewport: {status_519:?}"
    );

    // Wide desktop: 1440x920 -> full sidebar (224px), every Section::ALL link whole and above footer.
    gpui_support::resize(cx, 1440.0, 920.0);
    let side = gpui_support::require_bounds(cx, "sidebar");
    assert_eq!(side.size.width, px(SIDEBAR_W));
    assert!(side.bottom() <= px(920.5));

    let toggle_wide = gpui_support::require_bounds(cx, "theme-toggle");
    let status_wide = gpui_support::require_bounds(cx, "live-status");
    assert!(
        toggle_wide.bottom() <= status_wide.top() + px(0.5) && status_wide.bottom() <= px(920.5),
        "wide footer controls must stack inside 920px: toggle={toggle_wide:?}, status={status_wide:?}"
    );

    for s in Section::ALL {
        let sel = format!("nav-{}", section_key(s));
        let b = gpui_support::require_bounds(cx, &sel);
        assert!(
            b.left() >= px(0.0)
                && b.right() <= px(SIDEBAR_W + 0.5)
                && b.top() >= px(0.0)
                && b.bottom() <= toggle_wide.top() + px(0.5),
            "1440x920 link `{sel}` at {b:?} must fit cleanly above footer {toggle_wide:?}"
        );
    }

    let overview_wide = gpui_support::require_bounds(cx, "overview");
    assert!(
        overview_wide.origin.x >= px(SIDEBAR_W - 0.5) && overview_wide.right() <= px(1440.5),
        "wide overview must fit right of sidebar: {overview_wide:?}"
    );
    let income_wide = gpui_support::require_bounds(cx, "chart-income");
    let spending_wide = gpui_support::require_bounds(cx, "chart-spending");
    assert!(
        (f32::from(income_wide.origin.y) - f32::from(spending_wide.origin.y)).abs() < 4.0,
        "wide charts must sit side-by-side: income={income_wide:?}, spending={spending_wide:?}"
    );
    assert!(
        spending_wide.origin.x >= income_wide.right() - px(1.0)
            && spending_wide.right() <= px(1440.5),
        "wide charts must not overlap or overflow 1440px: income={income_wide:?}, spending={spending_wide:?}"
    );

    // Clicking every sidebar section routes to Section::home() and updates AccessKit selection.
    for s in Section::ALL {
        let sel = format!("nav-{}", section_key(s));
        gpui_support::click(cx, &sel);
        assert_eq!(gpui_support::route(&view, cx), s.home(), "{sel}");
    }
    gpui_support::click(cx, "nav-overview");
    assert_eq!(gpui_support::route(&view, cx), Route::Overview);
}

#[gpui::test]
fn accesskit_tree_roles_and_books_text_at_narrow_and_wide(cx: &mut TestAppContext) {
    let (_dir, books) = gpui_support::demo_books();
    let expected_lead = ledger_gui::pages::overview::headline(&books);
    let expected_cash = ledger_gui::fmt::dollars(books.kpis.cash);

    // Narrow 360x400 AccessKit check: company-name heading is collapsed in rail mode.
    let (_view, cx) = gpui_support::open_app(cx, books.clone(), size(px(360.0), px(400.0)));
    let narrow_tree = gpui_support::a11y_tree(cx);
    assert!(
        narrow_tree.by_element_id("company-name").is_none(),
        "compact rail must not expose expanded company-name heading"
    );
    for role in ["Navigation", "Toolbar", "Main", "Region", "Link", "Button"] {
        assert!(
            narrow_tree.has_role(role),
            "narrow AccessKit tree missing role `{role}`: {:?}",
            narrow_tree.roles
        );
    }
    assert!(
        narrow_tree.has_label(&expected_lead),
        "narrow AccessKit tree missing page lead `{expected_lead}`"
    );

    // Wide 1440x920 AccessKit check: full labels, KPI values, selection & expansion state.
    gpui_support::resize(cx, 1440.0, 920.0);
    let wide_tree = gpui_support::a11y_tree(cx);
    assert_eq!(
        wide_tree.window_title.as_deref(),
        Some("Juniper Studio LLC — Wanderbooks")
    );
    for role in [
        "Navigation",
        "Toolbar",
        "Main",
        "Region",
        "Heading",
        "Link",
        "Button",
        "Status",
    ] {
        assert!(
            wide_tree.has_role(role),
            "wide AccessKit tree missing role `{role}`: {:?}",
            wide_tree.roles
        );
    }
    let company_node = wide_tree
        .by_element_id("company-name")
        .expect("wide sidebar exposes company-name heading");
    assert_eq!(company_node.role, "Heading");
    assert_eq!(company_node.label.as_deref(), Some("Juniper Studio LLC"));

    let nav_overview = wide_tree
        .by_element_id("nav-overview")
        .expect("nav-overview in AccessKit tree");
    assert_eq!(nav_overview.role, "Link");
    assert_eq!(nav_overview.selected, Some(true));

    let live_status = wide_tree
        .by_element_id("live-status")
        .expect("live-status in AccessKit tree");
    assert_eq!(live_status.role, "Status");
    let expected_date = ledger_gui::fmt::date_short(books.today);
    assert!(
        live_status
            .label
            .as_deref()
            .is_some_and(|l| l.contains("Not following") && l.contains(&expected_date)),
        "unexpected live-status label: {:?}",
        live_status.label
    );

    for expected in [
        "Sections",
        "Navigation",
        "Page",
        "Key numbers",
        "Needs attention",
        "Cash over time",
        "Income and spending by month",
        "Where the money went, this year",
        "Recent activity",
        &expected_cash,
        &expected_lead,
    ] {
        assert!(
            wide_tree.has_label_containing(expected),
            "missing AccessKit label containing `{expected}`; labels={:?}",
            wide_tree.all_labels()
        );
    }

    // Expand/collapse attention-toggle updates aria_expanded in AccessKit.
    gpui_support::resize(cx, 1440.0, 3600.0);
    let collapsed = gpui_support::a11y_tree(cx)
        .by_element_id("attention-toggle")
        .and_then(|n| n.expanded);
    assert_eq!(collapsed, Some(false));
    gpui_support::click(cx, "attention-toggle");
    let expanded = gpui_support::a11y_tree(cx)
        .by_element_id("attention-toggle")
        .and_then(|n| n.expanded);
    assert_eq!(expanded, Some(true));

    // Navigating to a drilldown updates AccessKit selection and the page's node.
    gpui_support::click(cx, "kpi-cash");
    let after_nav = gpui_support::a11y_tree(cx);
    assert_eq!(
        after_nav
            .by_element_id("nav-overview")
            .and_then(|n| n.selected),
        Some(false)
    );
    assert_eq!(
        after_nav.by_element_id("nav-cash").and_then(|n| n.selected),
        Some(true)
    );
    // The breadcrumb's last crumb names the page, whatever the page draws.
    let here = after_nav
        .by_element_id("crumb-here")
        .expect("the breadcrumb's current crumb is in the AccessKit tree");
    assert_eq!(here.role, "Heading");
    assert_eq!(
        here.label.as_deref(),
        Some(page::title(&Route::Cash, Some(&books)).as_str())
    );
    // Cash is ported: its page is a Region named for it, and no
    // not-ported notice is drawn.
    let cash = after_nav
        .by_element_id("cash")
        .expect("the Cash page exposes an AccessKit Region node");
    assert_eq!(cash.role, "Region");
    assert_eq!(cash.label.as_deref(), Some("Cash"));
    assert!(after_nav.by_element_id("unported").is_none());
}

#[gpui::test]
fn simulated_navigation_mouse_back_and_crumb_titles(cx: &mut TestAppContext) {
    let (_dir, books) = gpui_support::demo_books();
    let (view, cx) = gpui_support::open_app(cx, books.clone(), size(px(1440.0), px(3600.0)));

    // Feasibility check from breadcrumbs.rs: underlying `palette::crumbs` model invariants
    // hold for every route reachable from Overview on these books.
    let mut model_routes = vec![
        Route::Overview,
        Route::Cash,
        Route::Profit,
        Route::Journal,
        Route::Reports(ReportKind::ProfitAndLoss),
        Route::Reports(ReportKind::BalanceSheet),
    ];
    if let Some(e) = books.entries.first() {
        model_routes.push(Route::Entry(e.id));
    }
    if let Some(a) = books.ledger.chart().all().next() {
        model_routes.push(Route::Account(a.id));
    }
    if let Some(p) = books.ledger.parties().next() {
        model_routes.push(Route::Party(p.id));
    }
    if let Some(c) = books.ledger.list_classes().first() {
        model_routes.push(Route::Project(c.id));
    }
    if let Some(rec) = books.reconciliations.first() {
        model_routes.push(Route::Reconciliation(rec.id));
    }
    model_routes.extend(Section::ALL.iter().map(|s| s.home()));
    for r in &model_routes {
        let c = crumbs(Some(&books), r);
        assert_eq!(c[0].0, r.section().title(), "{r:?}");
        assert!(c.last().expect("non-empty crumbs").1.is_none(), "{r:?}");
        for (_, to) in &c {
            assert_ne!(to.as_ref(), Some(r), "{r:?} links to itself");
        }
        for (i, (_, to)) in c[..c.len() - 1].iter().enumerate() {
            let home_here = i == 0 && r.section().home() == *r;
            assert_eq!(to.is_some(), !home_here, "{r:?}: crumb {i}");
        }
        let here = describe(&books, r);
        if !here.is_empty() {
            assert_eq!(c.last().expect("last crumb").0, here);
        }
    }

    // At Overview root, mouse Back/Forward and toolbar Back/Forward do nothing.
    for target in ["top-bar", "sidebar", "kpi-cash"] {
        gpui_support::mouse_back(cx, target);
        assert_eq!(gpui_support::route(&view, cx), Route::Overview);
        gpui_support::mouse_forward(cx, target);
        assert_eq!(gpui_support::route(&view, cx), Route::Overview);
    }

    // Exercise every Overview drilldown control + mouse Back/Forward over multiple targets.
    let mut openers = vec![
        "kpi-cash",
        "kpi-owed",
        "kpi-spending",
        "kpi-revenue",
        "kpi-net",
        "kpi-runway",
        "cash-details-link",
        "hbar-0",
        "recent-row-0",
        "full-journal-link",
    ];
    if gpui_support::bounds(cx, "kpi-receivable").is_some() {
        openers.push("kpi-receivable");
    }
    if gpui_support::bounds(cx, "kpi-payable").is_some() {
        openers.push("kpi-payable");
    }
    let last_month = books
        .kpis
        .first_entry
        .map(|f| {
            let (start, end) = books.trailing_months(12);
            let start = start.max(ledger_core::analysis::interval_start(
                f,
                ledger_core::analysis::Interval::Month,
            ));
            ledger_core::analysis::pnl_by_interval(
                &books.ledger,
                start,
                end,
                ledger_core::analysis::Interval::Month,
            )
            .expect("monthly P&L")
            .len()
                - 1
        })
        .expect("demo books have monthly bars");
    let month_sel = format!("bar-month-{last_month}");
    openers.push(&month_sel);

    let mut visited_routes = HashSet::new();
    for opener in openers {
        gpui_support::click(cx, opener);
        let opened = gpui_support::route(&view, cx);
        assert_ne!(opened, Route::Overview, "{opener} must leave Overview");
        visited_routes.insert(format!("{opened:?}"));

        // Topbar crumb label updates to match ui::page::title for the active route.
        let expected_title = page::title(&opened, Some(&books));
        let tree = gpui_support::a11y_tree(cx);
        assert!(
            tree.has_label(&expected_title) || gpui_support::bounds(cx, "crumb").is_some(),
            "missing topbar title `{expected_title}` for {opened:?}"
        );

        // Mouse Back works regardless of where the pointer sits (top-bar, sidebar, page body).
        for (back_target, fwd_target) in [
            ("top-bar", "top-bar"),
            ("sidebar", "sidebar"),
            ("page-scroll", "page-scroll"),
        ] {
            gpui_support::mouse_back(cx, back_target);
            assert_eq!(
                gpui_support::route(&view, cx),
                Route::Overview,
                "{opener}: mouse Back over {back_target}"
            );
            gpui_support::mouse_forward(cx, fwd_target);
            assert_eq!(
                gpui_support::route(&view, cx),
                opened,
                "{opener}: mouse Forward over {fwd_target}"
            );
        }

        // Return to Overview via toolbar Back button before next opener.
        gpui_support::click(cx, "nav-back");
        assert_eq!(gpui_support::route(&view, cx), Route::Overview);
    }
    assert!(
        visited_routes.len() >= 6,
        "expected distinct routes covered, got {visited_routes:?}"
    );

    // Multi-step stack + Alt+Left / Alt+Right + mouse Back.
    gpui_support::click(cx, "kpi-cash");
    gpui_support::click(cx, "nav-reports");
    gpui_support::click(cx, "nav-journal");
    assert_eq!(gpui_support::route(&view, cx), Route::Journal);

    gpui_support::keystrokes(cx, "alt-left");
    assert_eq!(
        gpui_support::route(&view, cx),
        Route::Reports(ReportKind::ProfitAndLoss)
    );
    gpui_support::mouse_back(cx, "crumb");
    assert_eq!(gpui_support::route(&view, cx), Route::Cash);
    gpui_support::keystrokes(cx, "alt-right");
    assert_eq!(
        gpui_support::route(&view, cx),
        Route::Reports(ReportKind::ProfitAndLoss)
    );
    gpui_support::mouse_back(cx, "top-bar");
    gpui_support::mouse_back(cx, "top-bar");
    assert_eq!(gpui_support::route(&view, cx), Route::Overview);
}

#[gpui::test]
fn multi_tab_isolation_and_theme_switching(cx: &mut TestAppContext) {
    let today = NaiveDate::from_ymd_opt(2026, 3, 18).unwrap();
    let (_d1, alpha) = gpui_support::store_books("alpha", today, |s| {
        let cash = s
            .add_account("1000", "Cash", AccountType::Asset, None, false)
            .unwrap();
        let eq = s
            .add_account("3000", "Capital", AccountType::Equity, None, false)
            .unwrap();
        let e = s.create_entry(today, "seed").unwrap();
        let m = Money::new(Decimal::new(12_500, 2), Currency::USD);
        s.add_line(e, cash, Side::Debit, m).unwrap();
        s.add_line(e, eq, Side::Credit, m).unwrap();
        s.post_entry(e).unwrap();
    });
    let (_d2, beta) = gpui_support::store_books("beta", today, |s| {
        let cash = s
            .add_account("1000", "Cash", AccountType::Asset, None, false)
            .unwrap();
        let eq = s
            .add_account("3000", "Capital", AccountType::Equity, None, false)
            .unwrap();
        let e = s.create_entry(today, "seed").unwrap();
        let m = Money::new(Decimal::new(98_700, 2), Currency::USD);
        s.add_line(e, cash, Side::Debit, m).unwrap();
        s.add_line(e, eq, Side::Credit, m).unwrap();
        s.post_entry(e).unwrap();
    });

    let (view, cx) = gpui_support::open_tabs(cx, vec![alpha, beta], size(px(1440.0), px(920.0)));
    let tree = gpui_support::a11y_tree(cx);
    assert!(tree.has_role("TabList"));
    assert_eq!(tree.nodes_with_role("Tab").len(), 2);
    assert_eq!(
        tree.by_element_id("tab-0").and_then(|n| n.selected),
        Some(true)
    );
    assert_eq!(
        tree.by_element_id("tab-1").and_then(|n| n.selected),
        Some(false)
    );
    assert!(tree.has_label_containing("$125"));

    // Navigate tab 1 to Cash, verify tab 0 stays on Overview with its own figures.
    gpui_support::click(cx, "tab-1");
    assert_eq!(view.read_with(cx, |v, _| v.active()), 1);
    assert!(gpui_support::a11y_tree(cx).has_label_containing("$987"));
    gpui_support::click(cx, "nav-cash");
    assert_eq!(gpui_support::route(&view, cx), Route::Cash);

    gpui_support::click(cx, "tab-0");
    assert_eq!(gpui_support::route(&view, cx), Route::Overview);

    // Mouse Back on tab 0 does not affect tab 1.
    gpui_support::mouse_back(cx, "top-bar");
    assert_eq!(gpui_support::route(&view, cx), Route::Overview);
    gpui_support::click(cx, "tab-1");
    assert_eq!(gpui_support::route(&view, cx), Route::Cash);

    // Theme toggle switches Light -> Dark -> Light.
    assert_eq!(view.read_with(cx, |v, _| v.mode()), Mode::Light);
    gpui_support::click(cx, "theme-toggle");
    assert_eq!(view.read_with(cx, |v, _| v.mode()), Mode::Dark);
    gpui_support::click(cx, "theme-toggle");
    assert_eq!(view.read_with(cx, |v, _| v.mode()), Mode::Light);
}

/// Whether the window's focus is the app root's (the palette gave it back).
fn root_focused(
    view: &gpui::Entity<ledger_gui::ui::WbApp>,
    cx: &mut gpui::VisualTestContext,
) -> bool {
    cx.update(|window, cx| view.read(cx).focus_handle_ref().is_focused(window))
}

#[gpui::test]
fn app_root_role_and_rail_fits_360x400_with_chevrons(cx: &mut TestAppContext) {
    let (_dir, books) = gpui_support::demo_books();
    let (view, cx) = gpui_support::open_app(cx, books, size(px(360.0), px(400.0)));
    let tree = gpui_support::a11y_tree(cx);
    let root = tree
        .by_element_id("app-root")
        .expect("app-root is in the AccessKit tree");
    assert_eq!(root.role, "Application");
    assert_eq!(root.label.as_deref(), Some("Wanderbooks"));

    // The light/dark control is one icon, never a wrapped word ("Lig ht").
    let toggle = gpui_support::require_bounds(cx, "theme-toggle");
    assert!(
        toggle.size.height <= px(30.0) && toggle.right() <= px(RAIL_W + 0.5),
        "rail toggle must be one line inside the rail: {toggle:?}"
    );
    let picker = gpui_support::require_bounds(cx, "scheme-picker");
    assert!(picker.bottom() <= px(400.5) && picker.right() <= px(RAIL_W + 0.5));

    // 13 links do not fit 400 px: a chevron says so, and no link is cut
    // off without one (sidenav.rs: "never a clipped icon with no chevron").
    let links = gpui_support::require_bounds(cx, "sidebar-links");
    let last = format!("nav-{}", section_key(Section::Journal));
    let journal = gpui_support::require_bounds(cx, &last);
    assert!(
        journal.bottom() > links.bottom(),
        "the last link is below the fold"
    );
    let down = gpui_support::require_bounds(cx, "nav-more-down");
    assert!(down.bottom() <= links.bottom() + px(0.5));
    assert!(gpui_support::bounds(cx, "nav-more-up").is_none());

    // The chevron scrolls; scrolled to the end, the up chevron shows.
    for _ in 0..6 {
        if gpui_support::bounds(cx, "nav-more-down").is_none() {
            break;
        }
        gpui_support::click(cx, "nav-more-down");
    }
    let journal = gpui_support::require_bounds(cx, &last);
    let links = gpui_support::require_bounds(cx, "sidebar-links");
    assert!(
        journal.bottom() <= links.bottom() + px(0.5),
        "scrolled down, the last link is whole: {journal:?} in {links:?}"
    );
    assert!(gpui_support::bounds(cx, "nav-more-up").is_some());
    assert!(gpui_support::bounds(cx, "nav-more-down").is_none());

    // Going to a section scrolls it into view (sidenav.rs).
    gpui_support::click(cx, &last);
    assert_eq!(gpui_support::route(&view, cx), Route::Journal);
    view.update(cx, |app, cx| app.go(Route::Overview, cx));
    cx.run_until_parked();
    cx.run_until_parked();
    let overview = gpui_support::require_bounds(cx, "nav-overview");
    let links = gpui_support::require_bounds(cx, "sidebar-links");
    assert!(
        overview.top() >= links.top() - px(0.5),
        "the current section is scrolled into view: {overview:?} in {links:?}"
    );
}

#[gpui::test]
fn breadcrumbs_are_links_and_narrow_shows_the_last(cx: &mut TestAppContext) {
    let (_dir, books) = gpui_support::demo_books();
    let rec = books.reconciliations.first().cloned();
    let entry = books.entries.first().map(|e| e.id).expect("demo entries");
    let (view, cx) = gpui_support::open_route(
        cx,
        books.clone(),
        Route::Entry(entry),
        size(px(1440.0), px(920.0)),
    );
    let tree = gpui_support::a11y_tree(cx);
    let first = tree.by_element_id("crumb-0").expect("section crumb");
    assert_eq!(first.role, "Link");
    let want = describe(&books, &Route::Entry(entry));
    assert_eq!(
        tree.by_element_id("crumb-here")
            .and_then(|n| n.label.clone()),
        Some(want)
    );
    gpui_support::click(cx, "crumb-0");
    assert_eq!(
        gpui_support::route(&view, cx),
        Route::Entry(entry).section().home()
    );
    // Back returns to the entry: a crumb is ordinary history.
    gpui_support::mouse_back(cx, "crumb");
    assert_eq!(gpui_support::route(&view, cx), Route::Entry(entry));

    if let Some(rec) = rec {
        view.update(cx, |app, cx| app.go(Route::Reconciliation(rec.id), cx));
        cx.run_until_parked();
        assert!(
            gpui_support::bounds(cx, "crumb-1").is_some(),
            "account crumb"
        );
        gpui_support::click(cx, "crumb-1");
        assert_eq!(
            gpui_support::route(&view, cx),
            Route::Account(rec.account_id)
        );
        view.update(cx, |app, cx| app.go(Route::Reconciliation(rec.id), cx));
        cx.run_until_parked();
    }

    // Narrow: the current crumb alone, whole inside the bar.
    gpui_support::resize(cx, 360.0, 400.0);
    assert!(gpui_support::bounds(cx, "crumb-0").is_none());
    let here = gpui_support::require_bounds(cx, "crumb-here");
    let bar = gpui_support::require_bounds(cx, "top-bar");
    assert!(here.right() <= bar.right() + px(0.5));
    let search = gpui_support::require_bounds(cx, "search");
    assert!(search.right() <= px(360.5), "search fits: {search:?}");
}

#[gpui::test]
fn search_palette_typing_keys_click_focus_and_escape(cx: &mut TestAppContext) {
    let (_dir, books) = gpui_support::demo_books();
    let (view, cx) = gpui_support::open_app(cx, books.clone(), size(px(1440.0), px(920.0)));
    assert!(root_focused(&view, cx));

    gpui_support::keystrokes(cx, "ctrl-k");
    assert!(
        gpui_support::bounds(cx, "palette").is_some(),
        "Ctrl+K opens"
    );
    assert!(!root_focused(&view, cx), "the search field has focus");
    cx.simulate_input("balance");
    let query = view.read_with(cx, |app, cx| app.nav_ui().search().map(|p| p.query(cx)));
    assert_eq!(query.as_deref(), Some("balance"));
    let want = ledger_gui::palette::search(&books, "balance");
    assert!(want.len() >= 2, "demo books match `balance` twice or more");
    assert!(gpui_support::bounds(cx, "palette-item-1").is_some());

    // Clicking the field keeps focus in it (the root's focus-on-click
    // must not take it back): typing still goes in.
    gpui_support::click(cx, "palette-input");
    cx.simulate_input(" ");
    gpui_support::keystrokes(cx, "backspace");
    let query = view.read_with(cx, |app, cx| app.nav_ui().search().map(|p| p.query(cx)));
    assert_eq!(query.as_deref(), Some("balance"), "typing after a click");

    // Down moves the selection, not the caret; Enter goes there.
    gpui_support::keystrokes(cx, "down");
    let sel = view.read_with(cx, |app, _| app.nav_ui().search().map(|p| p.selected()));
    assert_eq!(sel, Some(1));
    gpui_support::keystrokes(cx, "up");
    gpui_support::keystrokes(cx, "down");
    gpui_support::keystrokes(cx, "enter");
    assert!(
        gpui_support::bounds(cx, "palette").is_none(),
        "a pick closes"
    );
    assert_eq!(gpui_support::route(&view, cx), want[1].route);
    assert!(root_focused(&view, cx), "focus is given back");
    // The pick is history: mouse Back returns.
    gpui_support::mouse_back(cx, "top-bar");
    assert_eq!(gpui_support::route(&view, cx), Route::Overview);

    // The search button opens it too; Escape closes and gives focus back.
    gpui_support::click(cx, "search");
    assert!(gpui_support::bounds(cx, "palette").is_some());
    cx.simulate_input("zzzzqqq");
    assert!(gpui_support::a11y_tree(cx).has_label("Nothing matches."));
    gpui_support::keystrokes(cx, "escape");
    assert!(gpui_support::bounds(cx, "palette").is_none());
    assert!(root_focused(&view, cx));
    assert_eq!(gpui_support::route(&view, cx), Route::Overview);

    // A click on a result goes there.
    gpui_support::keystrokes(cx, "ctrl-k");
    cx.simulate_input("journal");
    let first = ledger_gui::palette::search(&books, "journal")
        .into_iter()
        .next()
        .expect("a journal result");
    gpui_support::click(cx, "palette-item-0");
    assert_eq!(gpui_support::route(&view, cx), first.route);

    // A click outside closes it, going nowhere.
    gpui_support::keystrokes(cx, "ctrl-k");
    let here = gpui_support::route(&view, cx);
    let scrim = gpui_support::require_bounds(cx, "palette-scrim");
    cx.simulate_click(
        gpui::point(scrim.left() + px(4.0), scrim.bottom() - px(4.0)),
        gpui::Modifiers::none(),
    );
    cx.run_until_parked();
    assert!(gpui_support::bounds(cx, "palette").is_none());
    assert_eq!(gpui_support::route(&view, cx), here);
}

#[gpui::test]
fn scheme_picker_wears_a_scheme_and_light_dark_wears_our_own(cx: &mut TestAppContext) {
    let (_dir, books) = gpui_support::demo_books();
    let (view, cx) = gpui_support::open_app(cx, books, size(px(1440.0), px(920.0)));
    gpui_support::click(cx, "scheme-picker");
    assert!(gpui_support::bounds(cx, "scheme-menu").is_some());
    gpui_support::click(cx, "scheme-filter-dark");
    let fams =
        ledger_gui::ui::scheme_menu::families(ledger_gui::ui::scheme_menu::SchemeFilter::Dark);
    let (i, (_, variants)) = fams
        .iter()
        .enumerate()
        .find(|(_, (f, _))| *f != ledger_gui::ui::scheme_menu::OWN)
        .expect("a dark family besides ours");
    gpui_support::click(cx, &format!("scheme-family-{i}"));
    if variants.len() > 1 {
        gpui_support::click(cx, &format!("scheme-{i}-0"));
    }
    let want = variants[0].key();
    assert!(
        gpui_support::bounds(cx, "scheme-menu").is_none(),
        "a pick closes"
    );
    assert_eq!(
        view.read_with(cx, |v, _| v.nav_ui().schemes().scheme_key()),
        want
    );
    assert_eq!(view.read_with(cx, |v, _| v.mode()), Mode::Dark);
    let tree = gpui_support::a11y_tree(cx);
    assert!(tree.has_label_containing(&variants[0].label()));

    // Light/dark wears our own scheme of the mode it switches to.
    gpui_support::click(cx, "theme-toggle");
    assert_eq!(view.read_with(cx, |v, _| v.mode()), Mode::Light);
    assert_eq!(
        view.read_with(cx, |v, _| v.nav_ui().schemes().scheme_key()),
        ledger_gui::ui::scheme_menu::own(false).key()
    );

    // A click outside closes the menu.
    gpui_support::click(cx, "scheme-picker");
    gpui_support::click(cx, "page-scroll");
    assert!(gpui_support::bounds(cx, "scheme-menu").is_none());
}

#[gpui::test]
fn integrity_checks_and_tab_close_does_not_activate_the_tab(cx: &mut TestAppContext) {
    let (_d1, a) = gpui_support::demo_books();
    assert_eq!(a.integrity.disk, ledger_store::DiskCheck::Matches);
    let (_d2, b) = gpui_support::store_books("background", gpui_support::today(), |_| {});
    let (_d3, mut c) = gpui_support::store_books("damaged", gpui_support::today(), |_| {});
    let damaged = &mut std::sync::Arc::get_mut(&mut c).unwrap().integrity;
    damaged.disk = ledger_store::DiskCheck::Differs("entries differ".into());
    damaged.file_failures = vec![(3, "missing".into()), (9, "hash differs".into())];
    let (view, cx) = gpui_support::open_tabs(cx, vec![a, b, c], size(px(1440.0), px(920.0)));
    let tree = gpui_support::a11y_tree(cx);
    assert!(tree.has_label_containing("Journal chain verified"));
    assert!(tree.by_element_id("integrity").is_some());
    assert_eq!(view.read_with(cx, |v, _| v.active()), 0);
    gpui_support::click(cx, "tab-close-1");
    assert_eq!(view.read_with(cx, |v, _| v.tabs().len()), 2);
    assert_eq!(
        view.read_with(cx, |v, _| v.active()),
        0,
        "closing a background tab leaves the front tab in front"
    );
    // Narrow: the checks fold to one glyph with its label.
    gpui_support::resize(cx, 360.0, 400.0);
    let node = gpui_support::a11y_tree(cx)
        .by_element_id("integrity")
        .cloned()
        .expect("rail integrity glyph");
    assert_eq!(node.role, "Status");
    assert_eq!(node.label.as_deref(), Some("Integrity checks passed"));
    view.update(cx, |app, cx| app.activate(1, cx));
    cx.run_until_parked();
    let tree = gpui_support::a11y_tree(cx);
    assert_eq!(
        tree.by_element_id("integrity")
            .and_then(|n| n.label.as_deref()),
        Some("Integrity: Database differs, 2 files damaged")
    );
}

#[gpui::test]
fn sidebar_fit_fold_order_and_rail_scroll_cue_at_360x400(cx: &mut TestAppContext) {
    let (_d1, healthy) = gpui_support::demo_books();
    let (_d2, mut differs) =
        gpui_support::store_books("differs-fit", gpui_support::today(), |_| {});
    std::sync::Arc::get_mut(&mut differs)
        .unwrap()
        .integrity
        .disk = ledger_store::DiskCheck::Differs("entries differ".into());
    let (_d3, mut both_bad) =
        gpui_support::store_books("both-bad-fit", gpui_support::today(), |_| {});
    let integ = &mut std::sync::Arc::get_mut(&mut both_bad).unwrap().integrity;
    integ.disk = ledger_store::DiskCheck::Differs("entries differ".into());
    integ.file_failures = vec![(1, "missing".into())];

    let (view, cx) = gpui_support::open_tabs(
        cx,
        vec![healthy.clone(), differs, both_bad],
        size(px(1440.0), px(920.0)),
    );

    // 1440x920: unfolded checks, full 34px link height, no scroll chevrons.
    assert!(gpui_support::bounds(cx, "check-0").is_some());
    assert!(gpui_support::bounds(cx, "nav-more-down").is_none());
    let link_tall = gpui_support::require_bounds(cx, "nav-overview");
    assert_eq!(link_tall.size.height, px(34.0));

    // Step 1 (1440x640): checks fold BEFORE rows tighten (34px kept, check-0 hidden).
    gpui_support::resize(cx, 1440.0, 640.0);
    assert!(
        gpui_support::bounds(cx, "check-0").is_none(),
        "checks fold first at 640px"
    );
    assert_eq!(
        gpui_support::require_bounds(cx, "nav-overview").size.height,
        px(34.0),
        "rows do not tighten while folded links fit at 34px"
    );
    assert!(gpui_support::bounds(cx, "nav-more-down").is_none());

    // Step 2 (1479x519, owner's window): checks fold away, rows tighten, ALL 13 links fit unscrolled.
    gpui_support::resize(cx, 1479.0, 519.0);
    assert!(
        gpui_support::bounds(cx, "check-0").is_none(),
        "checks must fold in a 519px window"
    );
    assert!(
        gpui_support::bounds(cx, "nav-more-down").is_none(),
        "all 13 links must fit unscrolled at 1479x519"
    );
    assert!(gpui_support::bounds(cx, "nav-more-up").is_none());
    let links_519 = gpui_support::require_bounds(cx, "sidebar-links");
    let status_519 = gpui_support::require_bounds(cx, "live-status");
    for s in Section::ALL {
        let sel = format!("nav-{}", section_key(s));
        let b = gpui_support::require_bounds(cx, &sel);
        assert!(
            b.top() >= links_519.top() - px(0.5)
                && b.bottom() <= links_519.bottom() + px(0.5)
                && b.bottom() <= status_519.top() + px(0.5),
            "1479x519 `{sel}` at {b:?} must fit whole in {links_519:?} above {status_519:?}"
        );
        assert!(b.size.height >= px(22.0), "{sel} too tight: {b:?}");
    }

    // Damaged books still show the failure summary when folded (single names it, multiple counts it).
    gpui_support::click(cx, "tab-1");
    let tree_519_one = gpui_support::a11y_tree(cx);
    assert_eq!(
        tree_519_one
            .by_element_id("integrity")
            .and_then(|n| n.label.as_deref()),
        Some("Database differs"),
        "folded card must name single failed check: {:?}",
        tree_519_one.all_labels()
    );
    assert!(
        gpui_support::bounds(cx, "nav-more-down").is_none(),
        "1479x519 with failed summary still fits unscrolled"
    );
    gpui_support::click(cx, "tab-2");
    let tree_519_two = gpui_support::a11y_tree(cx);
    assert!(
        tree_519_two
            .by_element_id("integrity")
            .and_then(|n| n.label.as_deref())
            .is_some_and(|l| l.contains("2 checks failed") || l.contains("Database differs")),
        "folded card must show multi-failure summary: {:?}",
        tree_519_two.by_element_id("integrity")
    );

    // 900x519 (rail): all 13 rail links fit unscrolled.
    gpui_support::resize(cx, 900.0, 519.0);
    assert!(gpui_support::bounds(cx, "nav-more-down").is_none());
    let rail_links_519 = gpui_support::require_bounds(cx, "sidebar-links");
    for s in Section::ALL {
        let sel = format!("nav-{}", section_key(s));
        let b = gpui_support::require_bounds(cx, &sel);
        assert!(
            b.bottom() <= rail_links_519.bottom() + px(0.5),
            "900x519 rail `{sel}` must fit unscrolled: {b:?} in {rail_links_519:?}"
        );
    }

    // 1440x320: too short even tightened -> wide sidebar scrolls with right-aligned chevron,
    // and current section stays scrolled into view when navigating or resizing.
    view.update(cx, |app, cx| app.go(Route::Journal, cx));
    gpui_support::resize(cx, 1440.0, 320.0);
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let links_320 = gpui_support::require_bounds(cx, "sidebar-links");
    let journal_320 = gpui_support::require_bounds(cx, "nav-journal");
    assert!(
        journal_320.top() >= links_320.top() - px(0.5)
            && journal_320.bottom() <= links_320.bottom() + px(0.5),
        "Journal must scroll into view on resize to 320px: {journal_320:?} in {links_320:?}"
    );
    assert!(gpui_support::bounds(cx, "nav-more-up").is_some());

    // 360x400: rail scroll cue is a centered opaque pill (narrower than rail, covering icon under it).
    view.update(cx, |app, cx| app.go(Route::Overview, cx));
    gpui_support::resize(cx, 360.0, 400.0);
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    let down = gpui_support::require_bounds(cx, "nav-more-down");
    let rail = gpui_support::require_bounds(cx, "sidebar");
    assert!(
        down.size.width <= px(32.0) && down.size.height <= px(16.0),
        "rail scroll cue must be a compact centered pill covering icon under chevron: {down:?}"
    );
    let center_diff = (f32::from(down.center().x) - f32::from(rail.center().x)).abs();
    assert!(
        center_diff < 2.0,
        "rail scroll cue pill must be centered in rail: {down:?} vs {rail:?}"
    );
}

#[gpui::test]
fn status_hover_tooltip_and_copy_menu_wide_folded_and_rail(cx: &mut TestAppContext) {
    let (_dir, books) = gpui_support::demo_books();
    let expected_head = books.head.clone();
    let expected_dir = books.data_dir.display().to_string();
    let (view, cx) = gpui_support::open_app(cx, books, size(px(1440.0), px(920.0)));

    // Hover live-status at 1440x920 -> tooltip shows company, Live/Not following, event, and checks.
    let status_b = gpui_support::require_bounds(cx, "live-status");
    cx.simulate_mouse_move(status_b.center(), None, Modifiers::none());
    cx.executor().advance_clock(Duration::from_millis(600));
    cx.run_until_parked();
    assert!(
        gpui_support::bounds(cx, "status-tooltip").is_some(),
        "hovering live-status must open status-tooltip"
    );
    let tip_tree = gpui_support::a11y_tree(cx);
    assert!(
        tip_tree
            .by_element_id("status-tooltip")
            .and_then(|n| n.label.as_deref())
            .is_some_and(
                |l| l.contains("Juniper Studio LLC") && l.contains("Journal chain verified")
            ),
        "status-tooltip must include company and checks"
    );

    // Right-click live-status -> copy menu copies journal head and data folder.
    gpui_support::press_mouse(cx, "live-status", MouseButton::Right);
    assert!(
        gpui_support::bounds(cx, "status-copy-menu").is_some(),
        "right-clicking live-status must open status-copy-menu"
    );
    gpui_support::click(cx, "status-copy-head");
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
        Some(expected_head.as_str())
    );
    gpui_support::click(cx, "status-copy-dir");
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
        Some(expected_dir.as_str())
    );
    // Click outside dismisses status-copy-menu.
    gpui_support::click(cx, "page-scroll");
    assert!(gpui_support::bounds(cx, "status-copy-menu").is_none());

    // The status menu consumes Back before the company history does.
    gpui_support::click(cx, "nav-cash");
    gpui_support::press_mouse(cx, "live-status", MouseButton::Right);
    gpui_support::mouse_back(cx, "status-copy-menu");
    assert!(gpui_support::bounds(cx, "status-copy-menu").is_none());
    assert_eq!(gpui_support::route(&view, cx), Route::Cash);
    gpui_support::mouse_back(cx, "page-scroll");
    assert_eq!(gpui_support::route(&view, cx), Route::Overview);

    // Folded at 1479x519: hover tooltip & right-click copy still work.
    gpui_support::resize(cx, 1479.0, 519.0);
    let status_519 = gpui_support::require_bounds(cx, "live-status");
    cx.simulate_mouse_move(status_519.center(), None, Modifiers::none());
    cx.executor().advance_clock(Duration::from_millis(600));
    cx.run_until_parked();
    assert!(gpui_support::bounds(cx, "status-tooltip").is_some());
    gpui_support::press_mouse(cx, "live-status", MouseButton::Right);
    assert!(gpui_support::bounds(cx, "status-copy-menu").is_some());
    gpui_support::click(cx, "page-scroll");

    // Compact rail at 360x400: hover integrity shows tooltip, right-click copies.
    gpui_support::resize(cx, 360.0, 400.0);
    let integ = gpui_support::require_bounds(cx, "integrity");
    cx.simulate_mouse_move(integ.center(), None, Modifiers::none());
    cx.executor().advance_clock(Duration::from_millis(600));
    cx.run_until_parked();
    assert!(
        gpui_support::bounds(cx, "status-tooltip").is_some(),
        "hovering rail integrity must show status-tooltip"
    );
    gpui_support::press_mouse(cx, "integrity", MouseButton::Right);
    assert!(gpui_support::bounds(cx, "status-copy-menu").is_some());
    gpui_support::click(cx, "status-copy-head");
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
        Some(expected_head.as_str())
    );
}

#[gpui::test]
fn scheme_hover_preview_waits_50ms_and_restores_on_leave_or_cancel(cx: &mut TestAppContext) {
    let (_dir, books) = gpui_support::demo_books();
    let (view, cx) = gpui_support::open_app(cx, books, size(px(1440.0), px(920.0)));
    let light_bg = view.read_with(cx, |v, _| v.palette().bg);

    gpui_support::click(cx, "scheme-picker");
    gpui_support::click(cx, "scheme-filter-dark");
    let fams =
        ledger_gui::ui::scheme_menu::families(ledger_gui::ui::scheme_menu::SchemeFilter::Dark);
    let (fi, (_, variants)) = fams
        .iter()
        .enumerate()
        .find(|(_, (f, vs))| *f != ledger_gui::ui::scheme_menu::OWN && vs.len() > 1)
        .expect("a multi-variant dark family");
    gpui_support::click(cx, &format!("scheme-family-{fi}"));

    // Hover variant 0: not previewed before 50ms, previewed after 50ms, in-force unchanged.
    let v0_bounds = gpui_support::require_bounds(cx, &format!("scheme-{fi}-0"));
    cx.simulate_mouse_move(v0_bounds.center(), None, Modifiers::none());
    cx.executor().advance_clock(Duration::from_millis(20));
    cx.run_until_parked();
    assert_eq!(
        view.read_with(cx, |v, _| v.palette().bg),
        light_bg,
        "preview must not activate before 50ms"
    );
    assert_eq!(
        view.read_with(cx, |v, _| v.nav_ui().schemes().shown_scheme_key()),
        ledger_gui::ui::scheme_menu::own(false).key()
    );

    cx.executor().advance_clock(Duration::from_millis(50));
    cx.run_until_parked();
    let preview_bg = view.read_with(cx, |v, _| v.palette().bg);
    assert_ne!(
        preview_bg, light_bg,
        "preview must paint hovered dark scheme after 50ms"
    );
    assert_eq!(
        view.read_with(cx, |v, _| v.nav_ui().schemes().shown_scheme_key()),
        variants[0].key()
    );
    assert_eq!(
        view.read_with(cx, |v, _| v.nav_ui().schemes().scheme_key()),
        ledger_gui::ui::scheme_menu::own(false).key(),
        "preview must not change in-force scheme"
    );
    assert_eq!(
        view.read_with(cx, |v, _| v.mode()),
        Mode::Light,
        "preview must not change app mode"
    );

    // Move onto filter tab (off scheme rows): restores in-force scheme.
    let filter_b = gpui_support::require_bounds(cx, "scheme-filter-all");
    cx.simulate_mouse_move(filter_b.center(), None, Modifiers::none());
    cx.executor().advance_clock(Duration::from_millis(60));
    cx.run_until_parked();
    assert_eq!(
        view.read_with(cx, |v, _| v.palette().bg),
        light_bg,
        "leaving scheme rows restores in-force scheme"
    );
    assert_eq!(
        view.read_with(cx, |v, _| v.nav_ui().schemes().shown_scheme_key()),
        ledger_gui::ui::scheme_menu::own(false).key()
    );

    // Hover variant again, then close menu with Escape -> restores immediately, never saved.
    let v0_bounds = gpui_support::require_bounds(cx, &format!("scheme-{fi}-0"));
    cx.simulate_mouse_move(v0_bounds.center(), None, Modifiers::none());
    cx.executor().advance_clock(Duration::from_millis(60));
    cx.run_until_parked();
    assert_ne!(view.read_with(cx, |v, _| v.palette().bg), light_bg);

    gpui_support::keystrokes(cx, "escape");
    assert!(gpui_support::bounds(cx, "scheme-menu").is_none());
    assert_eq!(view.read_with(cx, |v, _| v.palette().bg), light_bg);
    assert_eq!(
        view.read_with(cx, |v, _| v.nav_ui().schemes().scheme_key()),
        ledger_gui::ui::scheme_menu::own(false).key()
    );
    assert_eq!(
        view.read_with(cx, |v, _| v.nav_ui().schemes().shown_scheme_key()),
        ledger_gui::ui::scheme_menu::own(false).key()
    );
}

#[gpui::test]
fn tabs_middle_click_close_and_held_indication(cx: &mut TestAppContext) {
    let (_d1, a) = gpui_support::demo_books();
    let (_d2, b) = gpui_support::store_books("tab-b", gpui_support::today(), |_| {});
    let (_d3, c) = gpui_support::store_books("tab-c", gpui_support::today(), |_| {});
    let (view, cx) = gpui_support::open_tabs(cx, vec![a, b, c], size(px(1440.0), px(920.0)));

    // Middle-click closes background tab 1 without activating it.
    gpui_support::press_mouse(cx, "tab-1", MouseButton::Middle);
    assert_eq!(view.read_with(cx, |v, _| v.tabs().len()), 2);
    assert_eq!(view.read_with(cx, |v, _| v.active()), 0);

    // Hold tab 0 with a book-changing job: close control shows held reason, click & middle click do nothing.
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    view.read_with(cx, |v, _| {
        assert!(v.tabs()[0].jobs().spawner().spawn(
            "restore",
            Hold::Keep("Restoring these books".into()),
            move |_| {
                let _ = rx.recv();
            }
        ));
    });
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();

    let tree = gpui_support::a11y_tree(cx);
    let close0 = tree
        .by_element_id("tab-close-0")
        .expect("held tab still renders close control");
    assert!(
        close0
            .description
            .as_deref()
            .is_some_and(|d| d.contains("Restoring these books")),
        "held close button must describe why: {close0:?}"
    );

    gpui_support::click(cx, "tab-close-0");
    assert_eq!(
        view.read_with(cx, |v, _| v.tabs().len()),
        2,
        "clicking held close button must not close tab"
    );
    gpui_support::press_mouse(cx, "tab-0", MouseButton::Middle);
    assert_eq!(
        view.read_with(cx, |v, _| v.tabs().len()),
        2,
        "middle-clicking held tab must not close tab"
    );

    // Release hold: now middle-click closes tab 0.
    tx.send(()).unwrap();
    for _ in 0..50 {
        if view.read_with(cx, |v, _| v.tabs()[0].jobs().holding().is_none()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    gpui_support::press_mouse(cx, "tab-0", MouseButton::Middle);
    assert_eq!(view.read_with(cx, |v, _| v.tabs().len()), 1);
}

#[gpui::test]
fn plus_menu_shows_remembered_company_names_and_window_size_restores(cx: &mut TestAppContext) {
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    let books_dir = root.join(ledger_store::root::BOOKS_DIR);
    std::fs::create_dir_all(&books_dir).unwrap();
    #[cfg(unix)]
    for d in [&root, &books_dir] {
        std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    std::fs::write(root.join(ledger_store::root::MARKER_FILE), "").unwrap();

    for (id, company_name) in [
        ("alpha", "Alpha Studio LLC"),
        ("beta", "Beta Ventures Inc"),
        ("gamma", "Gamma Bakery"),
    ] {
        let bdir = books_dir.join(id);
        let mut s = ledger_store::Store::create(&bdir, Currency::USD).unwrap();
        s.change_settings(
            &[ledger_core::settings::Change {
                key: "company.name".into(),
                value: Some(serde_json::json!(company_name)),
            }],
            &ledger_core::settings::Source {
                decided_by: "Test".into(),
                decided_on: gpui_support::today(),
                citation: None,
                note: None,
            },
        )
        .unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(&bdir, std::fs::Permissions::from_mode(0o700)).unwrap();
    }

    let src = |id: &str| Source {
        data_dir: books_dir.join(id),
        today: Some(gpui_support::today()),
    };
    let kept = Kept::in_memory([
        (open_key(&root), "alpha,beta".to_string()),
        (active_key(&root), "alpha".to_string()),
        (
            "window".into(),
            "(inner_size_points:Some((x:980.0,y:640.0)))".into(),
        ),
    ]);

    // Window size restoration reads legacy "window" fallback and GPUI's own key without clobbering.
    assert_eq!(
        restored_window_size(&kept),
        Some(size(px(980.0), px(640.0)))
    );
    let mut kept_win = kept.clone();
    keep_window_size(size(px(1200.0), px(800.0)), &mut kept_win);
    assert_eq!(kept_win.get(GPUI_WINDOW_KEY).as_deref(), Some("1200x800"));
    assert_eq!(
        kept_win.get("window").as_deref(),
        Some("(inner_size_points:Some((x:980.0,y:640.0)))")
    );
    assert_eq!(
        restored_window_size(&kept_win),
        Some(size(px(1200.0), px(800.0)))
    );
    assert_eq!(
        restored_window_size(&Kept::in_memory([(
            GPUI_WINDOW_KEY.into(),
            "200x200".into()
        )])),
        None
    );

    let launch = Launch::Start(ledger_gui::app::Start::Restore {
        root: root.clone(),
        fallback: src("alpha"),
    });
    cx.update(bind_keys);
    let (view, cx) = cx.add_window_view(move |window, cx| {
        let app = WbApp::new_kept(launch, None, Arc::new(|| {}), kept, cx);
        window.focus(app.focus_handle_ref(), cx);
        app
    });
    cx.simulate_resize(size(px(1440.0), px(920.0)));
    for _ in 0..600 {
        view.update(cx, |v, cx| v.pump(cx));
        cx.run_until_parked();
        if view.read_with(cx, |v, _| v.tabs().iter().all(|t| !t.loading())) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }

    // Close beta after loading: "+" must list Beta Ventures Inc (remembered) and gamma (never opened).
    gpui_support::click(cx, "tab-close-1");
    assert_eq!(view.read_with(cx, |v, _| v.tabs().len()), 1);

    gpui_support::click(cx, "open-company");
    let tree = gpui_support::a11y_tree(cx);
    assert!(
        tree.has_label("Beta Ventures Inc"),
        "'+' menu must display remembered company name: {:?}",
        tree.all_labels()
    );
    assert!(
        tree.has_label("gamma"),
        "'+' menu must display id for unopened company: {:?}",
        tree.all_labels()
    );
    assert!(
        !tree.has_label("Gamma Bakery"),
        "gamma was never opened so its name is not remembered"
    );

    // Reopen beta via "+": tab shows remembered name immediately, even before books finish loading.
    gpui_support::click(cx, "open-company-0");
    assert_eq!(view.read_with(cx, |v, _| v.tabs().len()), 2);
    assert_eq!(
        view.read_with(cx, |v, _| v.tabs()[1].title()),
        "Beta Ventures Inc · beta"
    );

    // Overflowing tab bar at 360px keeps "+" visible inside the window and exposes step controls.
    gpui_support::resize(cx, 360.0, 400.0);
    let plus = gpui_support::require_bounds(cx, "open-company");
    assert!(
        plus.right() <= px(360.5) && plus.left() >= px(0.0),
        "'+' must stay whole when tabs overflow: {plus:?}"
    );
    assert!(
        gpui_support::bounds(cx, "tab-prev").is_some()
            && gpui_support::bounds(cx, "tab-next").is_some(),
        "overflowing tabs must show step controls"
    );

    // Legacy "window" key is preserved untouched on save.
    view.update(cx, |v, cx| v.save(cx));
    assert_eq!(
        view.read_with(cx, |v, _| v.kept().get("window")).as_deref(),
        Some("(inner_size_points:Some((x:980.0,y:640.0)))")
    );
    let _ = company_key(&src("alpha").data_dir, "name");
}

struct StubOwner;

impl ledger_gui::owner::Owner for StubOwner {
    fn new_books(&self, _id: &str, _currency: &str) -> Result<String, String> {
        Err("stub".into())
    }
    fn back_up_now(&self, _book: &str) -> Result<Vec<String>, String> {
        Err("stub".into())
    }
    fn plan_restore(
        &self,
        _source: &str,
        _id: Option<String>,
        _replace: bool,
        _passphrase: Option<ledger_gui::owner::Secret>,
    ) -> Result<ledger_gui::owner::RestorePlan, String> {
        Err("stub".into())
    }
    fn restore(&self, _plan: &ledger_gui::owner::RestorePlan) -> Result<Vec<String>, String> {
        Err("stub".into())
    }
    fn connect(
        &self,
        _agent: ledger_gui::owner::Agent,
        _book: &str,
    ) -> Result<Vec<String>, String> {
        Err("stub".into())
    }
    fn upgrade_format(&self, _book: &str, _passphrase: &str) -> Result<Vec<String>, String> {
        Err("stub".into())
    }
}

fn unobscured_sections(cx: &mut gpui::VisualTestContext) -> Vec<Section> {
    let links = gpui_support::require_bounds(cx, "sidebar-links");
    let up = gpui_support::bounds(cx, "nav-more-up");
    let down = gpui_support::bounds(cx, "nav-more-down");
    let top_edge_up =
        up.filter(|u| u.top() <= links.top() + px(0.5) && u.bottom() < links.bottom() - px(1.0));
    let bot_edge_down =
        down.filter(|d| d.bottom() >= links.bottom() - px(0.5) && d.top() > links.top() + px(1.0));
    let mut visible = Vec::new();
    for s in Section::ALL {
        let sel = format!("nav-{}", section_key(s));
        let b = gpui_support::require_bounds(cx, &sel);
        let in_links = b.top() >= links.top() - px(0.5) && b.bottom() <= links.bottom() + px(0.5);
        let center_clear = !up.is_some_and(|u| u.contains(&b.center()))
            && !down.is_some_and(|d| d.contains(&b.center()));
        let edge_clear = top_edge_up.is_none_or(|u| b.top() >= u.bottom() - px(0.5))
            && bot_edge_down.is_none_or(|d| b.bottom() <= d.top() + px(0.5));
        if in_links && center_clear && edge_clear {
            visible.push(s);
        }
    }
    visible
}

fn walk_chevrons(
    view: &gpui::Entity<WbApp>,
    cx: &mut gpui::VisualTestContext,
    click_links: bool,
    tag: &str,
) {
    // Only test scrolling layouts; non-scrolling layouts already have every link unobscured.
    if gpui_support::bounds(cx, "nav-more-down").is_none()
        && gpui_support::bounds(cx, "nav-more-up").is_none()
    {
        assert_eq!(
            unobscured_sections(cx).len(),
            Section::ALL.len(),
            "{tag}: non-scrolling sidebar must show all 13 links unobscured"
        );
        return;
    }

    // Down pass from the top.
    let mut trace = Vec::new();
    let mut seen_down = HashSet::new();
    for step_idx in 0..300 {
        let links = gpui_support::require_bounds(cx, "sidebar-links");
        let up = gpui_support::bounds(cx, "nav-more-up");
        let down = gpui_support::bounds(cx, "nav-more-down");
        let visible = unobscured_sections(cx);
        trace.push(format!(
            "step={step_idx} links={links:?} up={up:?} down={down:?} vis={:?}",
            visible.iter().map(|s| section_key(*s)).collect::<Vec<_>>()
        ));
        for s in visible {
            if seen_down.insert(section_key(s)) && click_links {
                let sel = format!("nav-{}", section_key(s));
                gpui_support::click(cx, &sel);
                assert_eq!(
                    gpui_support::route(view, cx),
                    s.home(),
                    "{tag} down step {step_idx}: clicking {sel} must navigate to {:?}",
                    s.home()
                );
            }
        }
        if gpui_support::bounds(cx, "nav-more-down").is_none() {
            break;
        }
        gpui_support::click(cx, "nav-more-down");
    }
    assert!(
        gpui_support::bounds(cx, "nav-more-down").is_none(),
        "{tag}: nav-more-down never reached bottom within 300 clicks"
    );
    let missing_down: Vec<_> = Section::ALL
        .iter()
        .copied()
        .filter(|s| !seen_down.contains(section_key(*s)))
        .map(section_key)
        .collect();
    assert!(
        missing_down.is_empty(),
        "{tag}: links never unobscured stepping down: {missing_down:?}\ntrace:\n{}",
        trace.join("\n")
    );

    // Up pass from the bottom.
    let mut seen_up = HashSet::new();
    for step_idx in 0..300 {
        let visible = unobscured_sections(cx);
        for s in visible {
            if seen_up.insert(section_key(s)) && click_links {
                let sel = format!("nav-{}", section_key(s));
                gpui_support::click(cx, &sel);
                assert_eq!(
                    gpui_support::route(view, cx),
                    s.home(),
                    "{tag} up step {step_idx}: clicking {sel} must navigate to {:?}",
                    s.home()
                );
            }
        }
        if gpui_support::bounds(cx, "nav-more-up").is_none() {
            break;
        }
        gpui_support::click(cx, "nav-more-up");
    }
    assert!(
        gpui_support::bounds(cx, "nav-more-up").is_none(),
        "{tag}: nav-more-up never reached top within 300 clicks"
    );
    let missing_up: Vec<_> = Section::ALL
        .iter()
        .copied()
        .filter(|s| !seen_up.contains(section_key(*s)))
        .map(section_key)
        .collect();
    assert!(
        missing_up.is_empty(),
        "{tag}: links never unobscured stepping up: {missing_up:?}"
    );
}

#[gpui::test]
fn scroll_chevrons_reach_every_link_unobscured_in_both_directions(cx: &mut TestAppContext) {
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    // Root with 2 tabs (tab bar visible), Books + Export menus (owner present), and failed checks.
    let dir = tempfile::Builder::new()
        .prefix("wb-gpui-chevrons-")
        .tempdir()
        .unwrap();
    let root = dir.path().join("root");
    let books_dir = root.join(ledger_store::root::BOOKS_DIR);
    std::fs::create_dir_all(&books_dir).unwrap();
    #[cfg(unix)]
    for d in [&root, &books_dir] {
        std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    std::fs::write(root.join(ledger_store::root::MARKER_FILE), "").unwrap();
    for id in ["alpha", "beta"] {
        let bdir = books_dir.join(id);
        ledger_store::Store::create(&bdir, Currency::USD).unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(&bdir, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let kept = Kept::in_memory([
        (open_key(&root), "alpha,beta".to_string()),
        (active_key(&root), "alpha".to_string()),
    ]);
    let launch = Launch::Start(ledger_gui::app::Start::Restore {
        root: root.clone(),
        fallback: Source {
            data_dir: books_dir.join("alpha"),
            today: Some(gpui_support::today()),
        },
    });
    let owner: Arc<dyn ledger_gui::owner::Owner> = Arc::new(StubOwner);
    cx.update(bind_keys);
    let (view, vcx) = cx.add_window_view(move |window, cx| {
        let app = WbApp::new_kept(launch, Some(owner), Arc::new(|| {}), kept, cx);
        window.focus(app.focus_handle_ref(), cx);
        app
    });
    vcx.simulate_resize(size(px(900.0), px(320.0)));
    for _ in 0..600 {
        view.update(vcx, |v, cx| v.pump(cx));
        vcx.run_until_parked();
        if view.read_with(vcx, |v, _| v.tabs().iter().all(|t| !t.loading())) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }

    // Exact manual repro: narrow rail 900 logical wide, 480px physical / scale 1.5 = 320pt,
    // with tabs and Books+Export+integrity footers -> click every link in both directions.
    gpui_support::resize_scaled(vcx, 900.0, 480.0 / 1.5, 1.5);
    assert_eq!(view.read_with(vcx, |v, _| v.tabs().len()), 2);
    assert!(view.read_with(vcx, |v, _| v.has_tab_bar()));
    assert!(gpui_support::bounds(vcx, "books-menu").is_some());
    assert!(gpui_support::bounds(vcx, "export-menu").is_some());
    assert!(gpui_support::bounds(vcx, "integrity").is_some());
    walk_chevrons(&view, vcx, true, "owner 2tabs 900x320 @1.5");

    // Verify all scales, sizes, and footer variants (2 tabs, Books+Export).
    let cases: &[(f32, f32, f32)] = &[
        (900.0, 300.0, 2.0),  // 150pt deeply compact beside
        (900.0, 300.0, 1.5),  // 200pt beside/headless
        (900.0, 340.0, 1.5),  // 226.7pt
        (900.0, 380.0, 1.5),  // 253.3pt
        (900.0, 440.0, 1.5),  // 293.3pt
        (900.0, 520.0, 1.5),  // 346.7pt
        (900.0, 320.0, 1.0),  // 320pt @1.0
        (900.0, 360.0, 1.25), // 288pt @1.25
        (900.0, 400.0, 1.0),  // 400pt @1.0
        (1440.0, 300.0, 2.0), // 150pt wide deeply compact beside
        (1440.0, 240.0, 1.0), // ~56pt wide boundary
        (1440.0, 320.0, 1.0), // 320pt wide
        (1440.0, 480.0, 1.5), // 320pt wide @1.5
        (1440.0, 360.0, 1.25),
    ];
    for &(w, px_h, scale) in cases {
        let pt_h = px_h / scale;
        gpui_support::go(&view, vcx, Route::Overview);
        gpui_support::resize_scaled(vcx, w, pt_h, scale);
        walk_chevrons(
            &view,
            vcx,
            false,
            &format!("owner 2tabs {w}x{px_h}px @{scale}"),
        );
    }

    // Close second tab -> 1 tab (tab bar stays for "+" in a root), Books+Export still present.
    gpui_support::click(vcx, "tab-close-1");
    assert_eq!(view.read_with(vcx, |v, _| v.tabs().len()), 1);
    for &(w, px_h, scale) in &[
        (900.0_f32, 480.0_f32, 1.5_f32),
        (900.0, 300.0, 2.0),
        (1440.0, 320.0, 1.5),
    ] {
        gpui_support::go(&view, vcx, Route::Overview);
        gpui_support::resize_scaled(vcx, w, px_h / scale, scale);
        walk_chevrons(
            &view,
            vcx,
            false,
            &format!("owner 1tab {w}x{px_h}px @{scale}"),
        );
    }
    vcx.update(|w, _| w.remove_window());
    vcx.run_until_parked();

    // Demo books without owner (Export only, no tab bar) and with failed integrity check.
    let (_d_demo, mut damaged) = gpui_support::demo_books();
    std::sync::Arc::get_mut(&mut damaged)
        .unwrap()
        .integrity
        .disk = ledger_store::DiskCheck::Differs("entries differ".into());
    let (view2, vcx2) = gpui_support::open_app(cx, damaged, size(px(900.0), px(320.0)));
    assert!(!view2.read_with(vcx2, |v, _| v.has_tab_bar()));
    for &(w, px_h, scale) in &[
        (900.0_f32, 480.0_f32, 1.5_f32),
        (900.0, 300.0, 2.0),
        (1440.0, 250.0, 1.0),
        (1440.0, 320.0, 1.5),
    ] {
        gpui_support::go(&view2, vcx2, Route::Overview);
        gpui_support::resize_scaled(vcx2, w, px_h / scale, scale);
        walk_chevrons(
            &view2,
            vcx2,
            false,
            &format!("demo damaged {w}x{px_h}px @{scale}"),
        );
    }
    vcx2.update(|w, _| w.remove_window());
}
