use chrono::Datelike;
use gpui::prelude::*;
use gpui::{
    HeadlessAppContext, Modifiers, MouseButton, NavigationDirection, TestAppContext,
    VisualTestContext, px, size,
};
use ledger_core::analysis::{Interval, balance_series, pnl_by_interval};
use ledger_core::reports::{balance_sheet_as_of, profit_and_loss_for_period};
use rust_decimal::Decimal;
use std::collections::HashSet;
use std::sync::Arc;
use wanderbooks_gpui_prototype::demo::{build_demo_books, default_today};
use wanderbooks_gpui_prototype::model::{OverviewModel, Route, fmt_dollars};
use wanderbooks_gpui_prototype::overview::OverviewApp;
use wanderbooks_gpui_prototype::theme::{self, ThemeMode};

fn click_selector(cx: &mut VisualTestContext, selector: &'static str) {
    cx.run_until_parked();
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing debug_bounds for selector `{selector}`"));
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
}

#[test]
fn demo_ledger_matches_public_ledger_core_reports() {
    let today = default_today();
    let books = build_demo_books(today);
    let bs = balance_sheet_as_of(&books.ledger, today).expect("balance sheet computes");
    assert!(bs.balanced(), "demo balance sheet must balance exactly");
    assert!(bs.total_assets > Decimal::ZERO);
    assert!(bs.total_liabilities > Decimal::ZERO);

    let cash_series = balance_series(&books.ledger, &books.cash_accounts, &[today]);
    let ytd_start = chrono::NaiveDate::from_ymd_opt(today.year(), 1, 1).expect("valid");
    let ytd = profit_and_loss_for_period(&books.ledger, ytd_start, today, None)
        .expect("YTD P&L computes");
    let months = pnl_by_interval(
        &books.ledger,
        chrono::NaiveDate::from_ymd_opt(today.year() - 1, 11, 1).expect("valid"),
        today,
        Interval::Month,
    )
    .expect("monthly P&L computes");

    let model = OverviewModel::from_demo(books);
    assert_eq!(model.cash_on_hand, cash_series[0]);
    assert_eq!(model.liabilities, bs.total_liabilities);
    assert_eq!(model.net_ytd, ytd.total_revenue - ytd.total_expenses);
    assert_eq!(model.monthly_bars.len(), months.len());
    assert!(model.monthly_bars.len() >= 12);
    assert_eq!(
        model.kpis.len(),
        8,
        "6 core KPIs + Owed to you + You owe on bills"
    );
    assert!(
        model.attention.len() > 6,
        "demo should exceed FIRST=6 to exercise expand/collapse"
    );
    assert_eq!(model.recent.len(), 12);
    assert!(model.headline.contains(&fmt_dollars(model.cash_on_hand)));
    assert!(model.headline.contains(&fmt_dollars(model.liabilities)));
}

#[gpui::test]
fn headless_overview_interactions_and_drilldowns(cx: &mut TestAppContext) {
    let model = OverviewModel::from_demo(build_demo_books(default_today()));
    let expected_prompt = model.attention[0].prompt.clone();
    let expected_first_expense = model.top_expenses[0].account_id;
    let expected_first_entry = model.recent[0].entry_id;
    let last_month_idx = model.monthly_bars.len() - 1;
    let expected_month_range = (
        model.monthly_bars[last_month_idx].start,
        model.monthly_bars[last_month_idx].end,
    );

    let (view, cx) = cx.add_window_view(|_window, cx| OverviewApp::new(model, cx));
    cx.simulate_resize(size(px(1440.0), px(2800.0)));
    cx.run_until_parked();

    // 1. Click Cash KPI tile -> Route::Cash -> Back to Overview.
    click_selector(cx, "kpi-cash");
    assert_eq!(view.read_with(cx, |v, _| v.route().clone()), Route::Cash);
    assert!(cx.debug_bounds("drilldown-panel").is_some());

    click_selector(cx, "drilldown-back");
    assert_eq!(
        view.read_with(cx, |v, _| v.route().clone()),
        Route::Overview
    );

    // 2. Click grouped bar chart month -> drills down into that exact month's P&L.
    let month_sel: &'static str = Box::leak(format!("bar-month-{last_month_idx}").into_boxed_str());
    click_selector(cx, month_sel);
    assert!(matches!(
        view.read_with(cx, |v, _| v.route().clone()),
        Route::ProfitAndLoss {
            range: Some(r),
            ..
        } if r == expected_month_range
    ));

    // 3. Click horizontal expense bar -> drills down into that account.
    click_selector(cx, "expense-bar-0");
    assert_eq!(
        view.read_with(cx, |v, _| v.route().clone()),
        Route::Account(expected_first_expense)
    );

    // 4. Attention expand/collapse & copy prompt to clipboard.
    assert!(!view.read_with(cx, |v, _| v.attention_expanded()));
    click_selector(cx, "attention-toggle");
    assert!(view.read_with(cx, |v, _| v.attention_expanded()));
    click_selector(cx, "attention-toggle");
    assert!(!view.read_with(cx, |v, _| v.attention_expanded()));

    click_selector(cx, "copy-prompt-0");
    let copied = cx
        .read_from_clipboard()
        .and_then(|item| item.text())
        .expect("clipboard populated by Copy prompt");
    assert_eq!(copied, expected_prompt);

    // 5. Recent activity row click -> drills down into entry.
    click_selector(cx, "recent-row-0");
    assert_eq!(
        view.read_with(cx, |v, _| v.route().clone()),
        Route::Entry(expected_first_entry)
    );

    // 6. Theme toggle Light <-> Dark.
    assert_eq!(view.read_with(cx, |v, _| v.theme_mode()), ThemeMode::Light);
    click_selector(cx, "theme-toggle");
    assert_eq!(view.read_with(cx, |v, _| v.theme_mode()), ThemeMode::Dark);
    click_selector(cx, "theme-toggle");
    assert_eq!(view.read_with(cx, |v, _| v.theme_mode()), ThemeMode::Light);
}

#[gpui::test]
fn headless_terminal_rendering_and_keyboard_focus_routing(cx: &mut TestAppContext) {
    let model = OverviewModel::from_demo(build_demo_books(default_today()));
    let expected_cash = fmt_dollars(model.cash_on_hand);

    let (view, cx) = cx.add_window_view(|_window, cx| OverviewApp::new(model, cx));
    cx.simulate_resize(size(px(1280.0), px(900.0)));
    cx.run_until_parked();

    // Focus Overview root: `t` shortcut toggles theme without entering terminal.
    let root_focus = view.read_with(cx, |v, _| v.focus_handle().clone());
    cx.update(|window, cx| window.focus(&root_focus, cx));
    cx.run_until_parked();

    cx.simulate_keystrokes("t");
    assert_eq!(view.read_with(cx, |v, _| v.theme_mode()), ThemeMode::Dark);

    // Click terminal dock to route keyboard input to `alacritty_terminal`.
    click_selector(cx, "terminal-dock");

    // Type `summary` + Enter (contains no accidental theme toggle even if we type `t` in `status`!).
    cx.simulate_keystrokes("s t a t u s enter");
    assert_eq!(
        view.read_with(cx, |v, _| v.theme_mode()),
        ThemeMode::Dark,
        "typing `t` inside focused terminal must NOT trigger Overview theme shortcut"
    );
    let screen_after_status = view.read_with(cx, |v, cx| v.terminal().read(cx).visible_text());
    assert!(
        screen_after_status.contains("Juniper Studio LLC"),
        "terminal should render status output:\n{screen_after_status}"
    );

    // Run `summary` and verify real `ledger-core` cash number renders in `alacritty_terminal`.
    cx.simulate_keystrokes("s u m m a r y enter");
    let screen_after_summary = view.read_with(cx, |v, cx| v.terminal().read(cx).visible_text());
    assert!(
        screen_after_summary.contains(&expected_cash),
        "terminal summary should show real cash {expected_cash}:\n{screen_after_summary}"
    );

    // Test local echo + Ctrl-C interrupt.
    cx.simulate_keystrokes("e c h o space o k ctrl-c");
    let screen_after_ctrl_c = view.read_with(cx, |v, cx| v.terminal().read(cx).visible_text());
    assert!(
        screen_after_ctrl_c.contains("^C"),
        "Ctrl-C should interrupt terminal line:\n{screen_after_ctrl_c}"
    );

    // Escape releases terminal focus; focusing Overview restores `t` shortcut.
    cx.simulate_keystrokes("escape");
    cx.update(|window, cx| window.focus(&root_focus, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("t");
    assert_eq!(view.read_with(cx, |v, _| v.theme_mode()), ThemeMode::Light);
}

#[gpui::test]
fn headless_accessibility_semantics_tree(cx: &mut TestAppContext) {
    let model = OverviewModel::from_demo(build_demo_books(default_today()));
    let (_view, cx) = cx.add_window_view(|_window, cx| OverviewApp::new(model, cx));
    cx.simulate_resize(size(px(1440.0), px(1200.0)));
    cx.simulate_accessibility_activation();
    cx.run_until_parked();

    let json_str = cx
        .update(|window, _cx| window.debug_a11y_tree_json())
        .expect("AccessKit debug tree must be populated once a11y is active");
    let parsed: serde_json::Value =
        serde_json::from_str(&json_str).expect("debug_a11y_tree_json is valid JSON");

    let mut roles = HashSet::new();
    let mut labels = Vec::new();
    fn walk(node: &serde_json::Value, roles: &mut HashSet<String>, labels: &mut Vec<String>) {
        if let Some(r) = node.get("role").and_then(|v| v.as_str()) {
            roles.insert(r.to_string());
        }
        if let Some(l) = node.get("label").and_then(|v| v.as_str()) {
            labels.push(l.to_string());
        }
        if let Some(name) = node.get("name").and_then(|v| v.as_str()) {
            labels.push(name.to_string());
        }
        if let Some(obj) = node.as_object() {
            for v in obj.values() {
                walk(v, roles, labels);
            }
        } else if let Some(arr) = node.as_array() {
            for v in arr {
                walk(v, roles, labels);
            }
        }
    }
    walk(&parsed, &mut roles, &mut labels);

    for required_role in ["Main", "Banner", "Region", "Button", "Link", "Terminal"] {
        assert!(
            roles.contains(required_role),
            "missing AccessKit role {required_role}; got roles={roles:?}"
        );
    }
    let joined = labels.join(" | ");
    for expected in [
        "Wanderbooks Overview",
        "Cash on hand",
        "Needs attention",
        "Income and spending by month",
        "Where the money went, this year",
        "Assistant terminal sandbox",
    ] {
        assert!(
            joined.contains(expected),
            "missing AccessKit label `{expected}` in tree:\n{joined}"
        );
    }
}

#[gpui::test]
fn headless_responsive_layout_narrow_360x400_and_wide_1440x920(cx: &mut TestAppContext) {
    let model = OverviewModel::from_demo(build_demo_books(default_today()));
    let (_view, cx) = cx.add_window_view(|_window, cx| OverviewApp::new(model, cx));

    // Wide desktop: 1440x920 -> side-by-side charts, zero horizontal overflow.
    cx.simulate_resize(size(px(1440.0), px(2200.0)));
    cx.run_until_parked();

    let wide_income = cx.debug_bounds("chart-income").expect("chart-income wide");
    let wide_spending = cx
        .debug_bounds("chart-spending")
        .expect("chart-spending wide");
    assert!(
        (f32::from(wide_income.origin.y) - f32::from(wide_spending.origin.y)).abs() < 4.0,
        "desktop charts must be side-by-side: income={wide_income:?}, spending={wide_spending:?}"
    );
    assert!(
        f32::from(wide_spending.origin.x) >= f32::from(wide_income.right()) - 1.0,
        "desktop charts must not overlap horizontally"
    );
    assert!(
        f32::from(wide_spending.right()) <= 1440.5,
        "desktop right edge must fit inside 1440px"
    );

    // Narrow phone: 360x400 viewport (measured with tall scroll content bounds via window resize).
    cx.simulate_resize(size(px(360.0), px(400.0)));
    cx.run_until_parked();

    assert!(
        cx.debug_bounds("terminal-dock").unwrap().bottom() <= px(400.0),
        "terminal prompt must fit on screen"
    );
    let narrow_root = cx.debug_bounds("page-root").expect("page-root narrow");
    let narrow_kpi = cx.debug_bounds("kpi-grid").expect("kpi-grid narrow");
    let narrow_income = cx
        .debug_bounds("chart-income")
        .expect("chart-income narrow");
    let narrow_spending = cx
        .debug_bounds("chart-spending")
        .expect("chart-spending narrow");

    assert!(
        f32::from(narrow_root.right()) <= 360.5,
        "narrow root must fit 360px: {narrow_root:?}"
    );
    assert!(
        f32::from(narrow_kpi.right()) <= 360.5,
        "narrow KPI grid must fit 360px without horizontal overflow: {narrow_kpi:?}"
    );
    assert!(
        f32::from(narrow_income.right()) <= 360.5 && f32::from(narrow_spending.right()) <= 360.5,
        "narrow charts must fit 360px: income={narrow_income:?}, spending={narrow_spending:?}"
    );
    assert!(
        f32::from(narrow_spending.origin.y) >= f32::from(narrow_income.bottom()) - 1.0,
        "narrow charts must stack vertically: income={narrow_income:?}, spending={narrow_spending:?}"
    );
}

#[test]
fn headless_offscreen_fonts_and_phone_width_screenshot() {
    let platform = gpui_platform::current_platform(true);
    let text_system = platform.text_system();

    let mut cx = HeadlessAppContext::with_platform(text_system, Arc::new(()), || {
        gpui_platform::current_headless_renderer()
    });

    // Verify existing bundled InterTab + Hack fonts register cleanly on the real CosmicTextSystem.
    cx.update(|app| {
        theme::install_fonts(app).expect("bundled Wanderbooks fonts register on GPUI text system");
    });

    // Render 360x400 phone-width control frame completely offscreen via WGPU HeadlessRenderer.
    let phone_size = size(px(360.0), px(400.0));
    let window = cx
        .open_window(phone_size, |_window, cx| {
            let model = OverviewModel::from_demo(build_demo_books(default_today()));
            cx.new(|cx| OverviewApp::new(model, cx))
        })
        .expect("open offscreen headless window");

    // Force a full layout/paint cycle.
    cx.update_window(window.into(), |_view, window, _cx| {
        window.refresh();
    })
    .expect("refresh headless window");
    cx.run_until_parked();

    // TestWindow defaults to 2x HiDPI scale factor (360x400 logical -> 720x800 physical).
    match cx.capture_screenshot(window.into()) {
        Ok(img) => {
            let (w, h) = img.dimensions();
            assert!(
                (w, h) == (360, 400) || (w, h) == (720, 800),
                "unexpected phone screenshot dimensions: ({w}, {h})"
            );
            let distinct: HashSet<[u8; 4]> = img.pixels().map(|p| p.0).collect();
            assert!(
                distinct.len() >= 10,
                "offscreen phone screenshot should contain rendered UI pixels, got {} distinct colors",
                distinct.len()
            );
            if let Ok(dir) = std::env::var("WB_GPUI_SCREENSHOT_DIR") {
                let out = std::path::Path::new(&dir).join("overview-360x400.png");
                img.save(&out).expect("save 360x400 control screenshot");
            }
        }
        Err(err) => {
            panic!("offscreen WGPU headless screenshot failed: {err:#}");
        }
    }

    // Desktop 1440x920 offscreen screenshot as well.
    let desktop_window = cx
        .open_window(size(px(1440.0), px(920.0)), |_window, cx| {
            let model = OverviewModel::from_demo(build_demo_books(default_today()));
            cx.new(|cx| OverviewApp::new(model, cx))
        })
        .expect("open desktop offscreen window");
    cx.run_until_parked();
    let desktop_img = cx
        .capture_screenshot(desktop_window.into())
        .expect("desktop offscreen screenshot succeeds");
    let (dw, dh) = desktop_img.dimensions();
    assert!(
        (dw, dh) == (1440, 920) || (dw, dh) == (2880, 1840),
        "unexpected desktop screenshot dimensions: ({dw}, {dh})"
    );
    let distinct_desktop: HashSet<[u8; 4]> = desktop_img.pixels().map(|p| p.0).collect();
    assert!(distinct_desktop.len() >= 10);
    if let Ok(dir) = std::env::var("WB_GPUI_SCREENSHOT_DIR") {
        let out = std::path::Path::new(&dir).join("overview-1440x920.png");
        desktop_img
            .save(&out)
            .expect("save 1440x920 control screenshot");
    }
}

fn press_button(cx: &mut VisualTestContext, selector: &'static str, button: MouseButton) {
    cx.run_until_parked();
    let at = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing debug_bounds for selector `{selector}`"))
        .center();
    cx.simulate_mouse_down(at, button, Modifiers::none());
    cx.simulate_mouse_up(at, button, Modifiers::none());
    cx.run_until_parked();
}

/// One slot per drilldown; a new `Route` variant fails to compile here.
fn drilldown_slot(route: &Route) -> Option<usize> {
    match route {
        Route::Overview => None,
        Route::Cash => Some(0),
        Route::Profit => Some(1),
        Route::BalanceSheet => Some(2),
        Route::ProfitAndLoss { .. } => Some(3),
        Route::Receivables => Some(4),
        Route::Payables => Some(5),
        Route::Account(_) => Some(6),
        Route::Entry(_) => Some(7),
        Route::Journal => Some(8),
    }
}

#[gpui::test]
fn mouse_back_button_leaves_every_drilldown(cx: &mut TestAppContext) {
    let model = OverviewModel::from_demo(build_demo_books(default_today()));
    let month = model.monthly_bars.len() - 1;
    let mut openers: Vec<&'static str> = model.kpis.iter().map(|k| k.id).collect();
    openers.extend([
        &*Box::leak(format!("bar-month-{month}").into_boxed_str()),
        "expense-bar-0",
        "cash-details-link",
        "recent-row-0",
        "full-journal-link",
    ]);

    let (view, cx) = cx.add_window_view(|_window, cx| OverviewApp::new(model, cx));
    cx.simulate_resize(size(px(1440.0), px(2800.0)));
    cx.run_until_parked();

    let back = MouseButton::Navigate(NavigationDirection::Back);
    let forward = MouseButton::Navigate(NavigationDirection::Forward);
    let route = |cx: &mut VisualTestContext| view.read_with(cx, |v, _| v.route().clone());
    let terminal_focused = |cx: &mut VisualTestContext| {
        let handle = view.read_with(cx, |v, cx| v.terminal().read(cx).focus_handle().clone());
        cx.update(|window, _| handle.is_focused(window))
    };

    // At the Overview, Back does nothing.
    for target in ["top-bar", "kpi-cash", "terminal-dock"] {
        press_button(cx, target, back);
        assert_eq!(route(cx), Route::Overview, "Back at root over {target}");
    }

    let mut seen = HashSet::new();
    for opener in openers {
        for target in ["top-bar", "drilldown-panel", opener, "terminal-dock"] {
            click_selector(cx, opener);
            let opened = route(cx);
            seen.insert(drilldown_slot(&opened).expect("opener drills down"));

            // Terminal holds keyboard focus, wherever the pointer then is.
            click_selector(cx, "terminal-dock");
            assert!(terminal_focused(cx));

            press_button(cx, target, forward);
            assert_eq!(route(cx), opened, "Forward over {target} is left alone");

            press_button(cx, target, back);
            assert_eq!(route(cx), Route::Overview, "{opener}: Back over {target}");
        }
        // Over the terminal the press leaves its focus and input intact.
        assert!(terminal_focused(cx));
    }
    assert_eq!(seen.len(), 9, "every drilldown was covered");
}
