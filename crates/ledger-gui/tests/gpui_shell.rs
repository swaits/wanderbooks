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
use gpui::{TestAppContext, px, size};
use ledger_core::{AccountType, Currency, Money, Side};
use ledger_gui::nav::{ReportKind, Route, Section};
use ledger_gui::palette::{crumbs, describe};
use ledger_gui::ui::app::section_key;
use ledger_gui::ui::page;
use ledger_gui::ui::theme::{COMPACT_BELOW, Mode, RAIL_W, SIDEBAR_W};
use rust_decimal::Decimal;
use std::collections::HashSet;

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
