//! Tabs (`ui/app.rs`, `app.rs`, `company.rs`; plan/p15-app-and-relay.md 3.2, D-78):
//! one window with a tab per open company, each tab a window on that
//! company alone.
//!
//! ```text
//! GOAL: several companies open at once, each in its own tab, none
//!       disturbing another: not its page, its filters, its periods, its
//!       scroll state, its loader, its dock, or its books.
//! SOURCE: plan/p15-app-and-relay.md 3.2 (a `CompanyView` per tab; tests
//!         look for state shared between tabs); D-78 (one top-level tab
//!         per open company).
//! ```
//!
//! Pure preference-key scoping checks run by default; full GPUI multi-tab
//! integration tests run under `gpui-tests` (`tests/gpui_shell.rs`,
//! `src/ui/lifecycle_tests.rs`, `src/ui/preferences_tests.rs`, and
//! `src/ui/tests.rs` also exercise tab isolation, close guards, and scroll).

use ledger_gui::app::{active_key, company_key, open_key};
use std::path::Path;

#[test]
fn preference_keys_are_scoped_to_their_root_and_folder() {
    let r1 = Path::new("/tmp/wb-root-a");
    let r2 = Path::new("/tmp/wb-root-b");
    assert_ne!(open_key(r1), open_key(r2));
    assert_ne!(active_key(r1), active_key(r2));
    assert_ne!(
        company_key(&r1.join("books").join("alpha"), "page"),
        company_key(&r2.join("books").join("alpha"), "page"),
    );
    let standalone = Path::new("/tmp/standalone/books-data");
    assert!(company_key(standalone, "page").starts_with("company.dir."));
}

#[cfg(feature = "gpui-tests")]
#[path = "support/gpui_tabs.rs"]
mod gpui_tabs_support;

#[cfg(all(unix, feature = "gpui-tests"))]
#[path = "support/read_only.rs"]
mod read_only;

#[cfg(feature = "gpui-tests")]
mod gpui_tests {
    use super::gpui_tabs_support as support;

    use gpui::{ScrollDelta, ScrollEvent, TestAppContext, point, px, size};
    use ledger_core::{AccountType, Currency};
    use ledger_gui::app::Start;
    use ledger_gui::data::{self, Source};
    use ledger_gui::nav::{ReportKind, Route};
    use ledger_gui::owner::Owner;
    use ledger_gui::pages::reports::{Columns, Compare, Range};
    use ledger_gui::ui::lifecycle::Kept;
    use ledger_gui::ui::scheme_menu;
    use ledger_gui::ui::{Launch, WbApp, bind_keys};
    use ledger_store::Store;
    use ledger_store::root::{BookId, Root};
    use rust_decimal::Decimal;
    use std::path::Path;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};
    use support::gpui_support;
    use support::{
        Gated, Latch, World, Writable, agent_script, alive, close_tab, close_window, d, loaded,
        next_second, post, prefs, pump_until, set_read_only, show_tab, shown, shows, start,
        start_as_is, start_no_wait, start_with_prefs, three, titles, today, tree,
    };

    // ---- 1: each tab its own figures ----------------------------------------

    #[gpui::test]
    fn each_tab_shows_its_own_company_and_figures(cx: &mut TestAppContext) {
        let (w, a, b, _) = three();
        let (view, cx) = start_with_prefs(cx, &w, &[("open_companies", "alpha,beta")]);
        assert_eq!(titles(&view, cx), ["Alpha Co · alpha", "Beta Co · beta"]);
        assert_eq!(view.read_with(cx, |v, _| v.active()), 0);
        assert_eq!(
            view.read_with(cx, |v, _| v.window_title()),
            "Alpha Co · alpha — Wanderbooks"
        );

        // Alpha: cash 10,000.00 less 1,234.56 rent is 8,765.44.
        assert!(shows(cx, "8,765.44"));
        assert!(!shows(cx, "24,222.23"));
        gpui_support::go(&view, cx, Route::Reports(ReportKind::ProfitAndLoss));
        assert!(shows(cx, "1,234.56"));
        assert!(!shows(cx, "777.77"));
        gpui_support::go(&view, cx, Route::Account(a.rent));
        assert!(shows(cx, "1,234.56"));
        assert!(!shows(cx, "777.77"));

        // Beta: cash 25,000.00 less 777.77 is 24,222.23.
        show_tab(&view, cx, "Beta Co");
        assert_eq!(view.read_with(cx, |v, _| v.active()), 1);
        assert_eq!(
            view.read_with(cx, |v, _| v.window_title()),
            "Beta Co · beta — Wanderbooks"
        );
        assert_eq!(gpui_support::route(&view, cx), Route::Overview);
        assert!(shows(cx, "24,222.23"));
        assert!(!shows(cx, "8,765.44"));
        gpui_support::go(&view, cx, Route::Reports(ReportKind::ProfitAndLoss));
        assert!(shows(cx, "777.77"));
        assert!(!shows(cx, "1,234.56"));
        gpui_support::go(&view, cx, Route::Account(b.rent));
        assert!(shows(cx, "777.77"));
        assert!(!shows(cx, "1,234.56"));
        let _ = (a.cash, a.capital, b.cash, b.capital);
    }

    // ---- 2: what is done in one tab leaves the other alone --------------------

    #[gpui::test]
    fn what_is_done_in_one_tab_changes_nothing_in_another(cx: &mut TestAppContext) {
        let (w, _, _, _) = three();
        let (view, cx) = start_with_prefs(cx, &w, &[("open_companies", "alpha,beta")]);

        // Beta as it is, before anything is done in alpha.
        show_tab(&view, cx, "Beta Co");
        let beta_before: Vec<String> = gpui_support::a11y_tree(cx)
            .all_labels()
            .into_iter()
            .map(str::to_string)
            .collect();
        assert_eq!(gpui_support::route(&view, cx), Route::Overview);

        // In alpha: a page, a search, a period, columns, a comparison.
        show_tab(&view, cx, "Alpha Co");
        gpui_support::go(&view, cx, Route::Transactions);
        view.update(cx, |app, cx| {
            let p = &mut app.tab_mut().unwrap().pages;
            p.report_range = Range::LastMonth;
            p.reports.columns = Columns::Month;
            p.reports.compare = Compare::PriorYear;
            cx.notify();
        });
        cx.run_until_parked();
        let search_entity = view.read_with(cx, |app, _| {
            app.tab().unwrap().pages.transactions.search.clone()
        });
        let f = search_entity.expect("transactions-search TextField after rendering Transactions");
        f.update(cx, |field, cx| field.set_text("rent", cx));
        cx.run_until_parked();
        assert!(shows(cx, "Office rent"));

        // Beta: nothing of that reached it, in its state or in what it draws.
        show_tab(&view, cx, "Beta Co");
        assert_eq!(gpui_support::route(&view, cx), Route::Overview);
        view.read_with(cx, |app, cx| {
            let p = &app.tab().unwrap().pages;
            let q = p
                .transactions
                .search
                .as_ref()
                .map(|f| f.read(cx).text().to_string())
                .unwrap_or_default();
            assert_eq!(q, "");
            assert_eq!(p.reports.columns, Columns::Total);
            assert_eq!(p.reports.compare, Compare::None);
            assert_eq!(p.report_range, Range::YearToDate);
        });
        let beta_after: Vec<String> = gpui_support::a11y_tree(cx)
            .all_labels()
            .into_iter()
            .map(str::to_string)
            .collect();
        assert_eq!(beta_after, beta_before);

        // And the other way: beta's doings leave alpha's as they were.
        gpui_support::go(&view, cx, Route::Transactions);
        let beta_search = view
            .read_with(cx, |app, _| {
                app.tab().unwrap().pages.transactions.search.clone()
            })
            .expect("beta transactions-search TextField");
        beta_search.update(cx, |field, cx| field.set_text("other", cx));
        cx.run_until_parked();
        gpui_support::go(&view, cx, Route::Reports(ReportKind::BalanceSheet));
        show_tab(&view, cx, "Alpha Co");
        assert_eq!(gpui_support::route(&view, cx), Route::Transactions);
        view.read_with(cx, |app, cx| {
            let p = &app.tab().unwrap().pages;
            let q = p
                .transactions
                .search
                .as_ref()
                .map(|f| f.read(cx).text().to_string())
                .unwrap_or_default();
            assert_eq!(q, "rent");
            assert_eq!(p.reports.columns, Columns::Month);
        });
    }

    #[gpui::test]
    fn a_scrolled_page_in_one_tab_is_not_scrolled_in_another(cx: &mut TestAppContext) {
        let (w, a, _, _) = three();
        let (view, cx) = start(
            cx,
            &w,
            w.filed(prefs(&[("open_companies", "alpha,beta")])),
            size(px(1024.0), px(480.0)),
        );
        let top =
            |cx: &mut gpui::VisualTestContext| gpui_support::require_bounds(cx, "overview").top();
        let initial = top(cx);
        cx.simulate_event(ScrollEvent {
            position: point(px(520.0), px(310.0)),
            delta: ScrollDelta::Pixels(point(px(0.0), px(-120.0))),
            modifiers: Default::default(),
            touch_phase: gpui::TouchPhase::Moved,
            source: gpui::ScrollSource::Pointer,
        });
        cx.run_until_parked();
        let scrolled = top(cx);
        assert!(scrolled < initial, "alpha's page did not scroll");

        ledger_store::ops::request(
            &a.data,
            ledger_store::ops::ViewerTarget::Search {
                query: "rent".into(),
            },
        )
        .unwrap();
        pump_until(&view, cx, "the search is offered", |app| {
            app.tabs()[0].offered_view().is_some()
        });
        assert_eq!(top(cx), scrolled, "a suggestion reset the scroll");
        gpui_support::click(cx, "view-dismiss");
        assert_eq!(top(cx), scrolled, "dismiss reset the scroll");
        assert!(!view.read_with(cx, |v, _| v.tabs()[0].nav.can_back()));
        gpui_support::go(&view, cx, Route::Transactions);
        gpui_support::mouse_back(cx, "page-scroll");
        assert_eq!(top(cx), scrolled, "Back lost the review position");
        gpui_support::mouse_forward(cx, "page-scroll");
        assert_eq!(gpui_support::route(&view, cx), Route::Transactions);
        gpui_support::click(cx, "nav-back");
        assert_eq!(top(cx), scrolled, "Back button lost the review position");
        assert!(gpui_support::bounds(cx, "view-offer").is_none());
        let before = view.read_with(cx, |app, _| app.tabs()[0].updates);
        view.update(cx, |app, cx| app.reload(cx));
        pump_until(&view, cx, "reload finishes", |app| {
            app.tabs()[0].updates > before
        });
        assert!(
            gpui_support::bounds(cx, "view-offer").is_none(),
            "reload revived a dismissed suggestion"
        );
        assert_eq!(top(cx), scrolled);

        show_tab(&view, cx, "Beta Co");
        assert_eq!(top(cx), initial, "beta inherited alpha's page scroll");

        show_tab(&view, cx, "Alpha Co");
        assert_eq!(top(cx), scrolled, "alpha's page scroll was lost");
    }

    #[gpui::test]
    fn no_two_views_have_the_same_id_or_key(cx: &mut TestAppContext) {
        let (w, _, _, _) = three();
        let (view, cx) = start_with_prefs(cx, &w, &[("open_companies", "alpha,beta,gamma")]);
        view.read_with(cx, |app, _| {
            let tabs = app.tabs();
            assert_eq!(tabs.len(), 3);
            for i in 0..tabs.len() {
                for j in i + 1..tabs.len() {
                    assert_ne!(tabs[i].source.data_dir, tabs[j].source.data_dir);
                    assert_ne!(
                        ledger_gui::app::company_key(&tabs[i].source.data_dir, "page"),
                        ledger_gui::app::company_key(&tabs[j].source.data_dir, "page")
                    );
                }
            }
        });
    }

    // ---- 3: a background tab follows its journal ------------------------------

    #[gpui::test]
    fn a_background_tab_follows_its_journal_and_is_current_when_shown(cx: &mut TestAppContext) {
        let (w, _, b, _) = three();
        let (view, cx) = start_with_prefs(cx, &w, &[("open_companies", "alpha,beta")]);
        assert_eq!(view.read_with(cx, |v, _| v.active()), 0);
        let beta_cash = view.read_with(cx, |v, _| v.tabs()[1].books.as_ref().unwrap().kpis.cash);

        // Beta's journal changes while alpha is in front: 100.00 more cash.
        let mut s = Store::open(&b.data).unwrap();
        post(
            &mut s,
            "Late contribution",
            d(2026, 10, 10),
            b.cash,
            b.capital,
            10_000,
        );
        drop(s);
        let beta_cash_after = beta_cash + Decimal::new(10_000, 2);
        pump_until(&view, cx, "the background tab reads the new entry", |app| {
            app.tabs()[1].books.as_ref().unwrap().kpis.cash == beta_cash_after
        });
        assert_eq!(
            view.read_with(cx, |v, _| v.active()),
            0,
            "nothing brought beta forward"
        );

        // Shown, it is current at once: no reload, no waiting for a load.
        show_tab(&view, cx, "Beta Co");
        assert!(shows(cx, "24,322.23"));
        assert!(!shows(cx, "24,222.23"));
    }

    #[gpui::test]
    fn books_show_waits_for_view_in_the_right_tab(cx: &mut TestAppContext) {
        let (w, a, b, _) = three();
        ledger_store::ops::prepare(&a.data).unwrap();
        ledger_store::ops::prepare(&b.data).unwrap();
        let (view, cx) = start_with_prefs(cx, &w, &[("open_companies", "alpha,beta")]);
        assert_eq!(
            view.read_with(cx, |v, _| v.tabs()[0].nav.current.clone()),
            Route::Overview
        );
        ledger_store::ops::request(
            &b.data,
            ledger_store::ops::ViewerTarget::Page {
                page: "journal".into(),
            },
        )
        .unwrap();
        // A write in the same burst gives us a visible refresh to wait for.
        let mut store = Store::open(&b.data).unwrap();
        post(
            &mut store,
            "Owner contribution",
            today(),
            b.cash,
            b.capital,
            10_000,
        );
        drop(store);
        pump_until(&view, cx, "beta's cash updates in place", |app| {
            assert_eq!(app.tabs()[1].nav.current, Route::Overview);
            app.tabs()[1].books.as_ref().unwrap().kpis.cash == Decimal::new(2_432_223, 2)
                && app.tabs()[1].offered_view().as_deref() == Some("Journal")
        });
        assert_eq!(
            view.read_with(cx, |v, _| v.tabs()[0].nav.current.clone()),
            Route::Overview,
            "the tab in front stayed where it was"
        );
        assert_eq!(
            view.read_with(cx, |v, _| v.active()),
            0,
            "no tab was brought forward"
        );
        assert!(gpui_support::bounds(cx, "view-offer").is_none());
        show_tab(&view, cx, "Beta Co");
        assert!(shows(cx, "24,322.23"));
        assert_eq!(gpui_support::route(&view, cx), Route::Overview);
        gpui_support::click(cx, "view-offer");
        assert_eq!(gpui_support::route(&view, cx), Route::Journal);
        assert!(gpui_support::bounds(cx, "view-offer").is_none());
        gpui_support::mouse_back(cx, "page-scroll");
        assert_eq!(gpui_support::route(&view, cx), Route::Overview);
    }

    // ---- 4: closing a tab ends what it started ---------------------------------

    struct Agentic {
        pidfile: std::path::PathBuf,
        dir: std::path::PathBuf,
        asked: Mutex<Vec<String>>,
    }

    impl Owner for Agentic {
        fn new_books(&self, _: &str, _: &str) -> Result<String, String> {
            Err("not here".into())
        }
        fn back_up_now(&self, _: &str) -> Result<Vec<String>, String> {
            Err("not here".into())
        }
        fn plan_restore(
            &self,
            _: &str,
            _: Option<String>,
            _: bool,
            _: Option<ledger_gui::owner::Secret>,
        ) -> Result<ledger_gui::owner::RestorePlan, String> {
            Err("not here".into())
        }
        fn restore(&self, _: &ledger_gui::owner::RestorePlan) -> Result<Vec<String>, String> {
            Err("not here".into())
        }
        fn connect(&self, _: ledger_gui::owner::Agent, _: &str) -> Result<Vec<String>, String> {
            Err("not here".into())
        }
        fn upgrade_format(&self, _: &str, _: &str) -> Result<Vec<String>, String> {
            Err("not here".into())
        }
        fn agent_start(
            &self,
            _: ledger_gui::owner::Agent,
            book: &str,
        ) -> Result<ledger_gui::owner::AgentStart, String> {
            self.asked.lock().unwrap().push(book.to_string());
            Ok(ledger_gui::owner::AgentStart::Ready {
                label: "Claude Code".into(),
                program: std::path::PathBuf::from("/bin/sh"),
                args: vec![
                    "-c".into(),
                    format!("echo $$ > '{}'; exec sleep 600", self.pidfile.display()),
                ],
                dir: self.dir.clone(),
                env: vec![("TERM".into(), "xterm-256color".into())],
            })
        }
    }

    #[cfg(unix)]
    #[test]
    fn closing_a_tab_releases_its_lock_its_threads_and_its_agent() {
        let mut app = TestAppContext::single();
        let cx = &mut app;
        let (w, a, b, _) = three();
        ledger_store::ops::prepare(&a.data).unwrap();
        ledger_store::ops::prepare(&b.data).unwrap();
        let work = tempfile::tempdir().unwrap();
        let owner = Arc::new(Agentic {
            pidfile: work.path().join("agent.pid"),
            dir: work.path().to_path_buf(),
            asked: Mutex::new(Vec::new()),
        });
        let (view, vcx) = start_no_wait(
            cx,
            &w,
            prefs(&[("open_companies", "alpha,beta")]),
            size(px(1280.0), px(800.0)),
            Some(owner.clone()),
        );
        loaded(&view, vcx);
        pump_until(&view, vcx, "both viewers hold their books", |_| {
            ledger_store::ops::viewer_open(&a.data) && ledger_store::ops::viewer_open(&b.data)
        });
        let beta_threads = view.read_with(vcx, |app, _| app.tabs()[1].jobs().watch());
        let alpha_threads = view.read_with(vcx, |app, _| app.tabs()[0].jobs().watch());
        assert!(!beta_threads.ended());

        // Beta in front, visit Documents so receipt/thumb workers start, and open its dock.
        show_tab(&view, vcx, "Beta Co");
        gpui_support::go(&view, vcx, Route::Documents);
        gpui_support::click(vcx, "dock-toggle");
        let pid = {
            let end = Instant::now() + Duration::from_secs(20);
            loop {
                vcx.update(|win, _| win.refresh());
                vcx.run_until_parked();
                if let Ok(text) = std::fs::read_to_string(&owner.pidfile)
                    && let Ok(pid) = text.trim().parse::<u32>()
                {
                    break pid;
                }
                assert!(Instant::now() < end, "the agent never started");
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        assert!(alive(pid), "the agent runs");
        assert_eq!(*owner.asked.lock().unwrap(), ["beta"]);

        let running = beta_threads.running();
        for name in [
            "books-loader",
            "receipt-render-0",
            "thumb-render-0",
            "dock agent",
        ] {
            assert!(
                running.iter().any(|n| n == name),
                "{name} isn't counted among beta's threads: {running:?}"
            );
        }

        close_tab(&view, vcx, "Beta Co");
        assert_eq!(titles(&view, vcx), ["Alpha Co · alpha"]);
        assert_eq!(view.read_with(vcx, |v, _| v.active()), 0);
        assert!(
            beta_threads.wait_ended(Duration::from_secs(120)),
            "a closed tab's threads run on: {:?}",
            beta_threads.running()
        );
        assert!(
            !ledger_store::ops::viewer_open(&b.data),
            "a closed tab still holds its books' viewer lock"
        );
        assert!(!alive(pid), "a closed tab's agent still runs");
        assert!(ledger_store::ops::viewer_open(&a.data), "alpha's lock held");
        assert!(!alpha_threads.ended(), "alpha's threads run on");

        // Beta can be opened again: a new tab, a new lock.
        gpui_support::click(vcx, "open-company");
        gpui_support::click(vcx, "open-company-0");
        assert_eq!(titles(&view, vcx).len(), 2);
        pump_until(&view, vcx, "beta's lock is taken again", |_| {
            ledger_store::ops::viewer_open(&b.data)
        });
        close_window(vcx);
    }

    // ---- 5: a company is never open twice ---------------------------------------

    #[gpui::test]
    fn plus_lists_only_the_companies_not_open_and_none_opens_twice(cx: &mut TestAppContext) {
        let (w, _, _, _) = three();
        let (view, cx) = start_with_prefs(cx, &w, &[("open_companies", "alpha,beta")]);
        gpui_support::click(cx, "open-company");
        let tree = gpui_support::a11y_tree(cx);
        assert!(tree.has_label("gamma"), "gamma is offered");
        assert!(!tree.has_label("alpha"), "alpha is open");
        assert!(!tree.has_label("beta"), "beta is open");
        gpui_support::click(cx, "open-company-0");
        loaded(&view, cx);
        assert_eq!(
            titles(&view, cx),
            ["Alpha Co · alpha", "Beta Co · beta", "Gamma Co · gamma"]
        );
        assert_eq!(
            view.read_with(cx, |v, _| v.active()),
            2,
            "the new tab comes forward"
        );

        // Every one is open: the list says so (no open-company-* items).
        gpui_support::click(cx, "open-company");
        gpui_support::require_bounds(cx, "menu-popover");
        assert!(gpui_support::bounds(cx, "open-company-0").is_none());
        view.read_with(cx, |v, _| {
            assert!(v.companies_not_open().is_empty());
            assert_eq!(
                v.menu_open(),
                &ledger_gui::ui::menu::Open::Companies(vec![])
            );
        });

        // Opening an open company by other means shows its tab, never a second.
        let n = view.update(cx, |app, cx| app.open(w.source("beta"), cx));
        cx.run_until_parked();
        assert_eq!(n, 1);
        assert_eq!(view.read_with(cx, |v, _| v.tabs().len()), 3);
        assert_eq!(view.read_with(cx, |v, _| v.active()), 1);
    }

    // ---- 6: start-up -------------------------------------------------------------

    #[gpui::test]
    fn start_up_restores_the_open_tabs_their_order_and_the_one_in_front(cx: &mut TestAppContext) {
        let (w, _, _, _) = three();
        let (view, vcx) = start_with_prefs(
            cx,
            &w,
            &[
                ("open_companies", "gamma,gone,alpha,gamma,not a book!,beta"),
                ("active_company", "alpha"),
            ],
        );
        assert_eq!(
            titles(&view, vcx),
            ["Gamma Co · gamma", "Alpha Co · alpha", "Beta Co · beta"]
        );
        assert_eq!(
            view.read_with(vcx, |v, _| v.active()),
            1,
            "the same one in front"
        );
        assert!(view.read_with(vcx, |v, _| v.tabs().iter().all(|t| t.error.is_none())));
        assert_eq!(
            view.read_with(vcx, |v, _| v.window_title()),
            "Alpha Co · alpha — Wanderbooks"
        );
        close_window(vcx);

        // No record: the data root's first, alone.
        let (v2, cx2) = start_with_prefs(cx, &w, &[]);
        assert_eq!(v2.read_with(cx2, |v, _| v.tabs().len()), 1);
        assert_eq!(
            v2.read_with(cx2, |v, _| ledger_gui::owner::book_id_of_dir(
                &v.tabs()[0].source.data_dir
            )),
            Some("alpha".to_string())
        );
        close_window(cx2);

        // A record of none that exists any more: the same.
        let (v3, cx3) = start_with_prefs(cx, &w, &[("open_companies", "gone,vanished")]);
        assert_eq!(v3.read_with(cx3, |v, _| v.tabs().len()), 1);
        assert_eq!(
            v3.read_with(cx3, |v, _| ledger_gui::owner::book_id_of_dir(
                &v.tabs()[0].source.data_dir
            )),
            Some("alpha".to_string())
        );
        close_window(cx3);

        // A front one that isn't among them is ignored: the first is in front.
        let (v4, cx4) = start_with_prefs(
            cx,
            &w,
            &[
                ("open_companies", "beta,gamma"),
                ("active_company", "alpha"),
            ],
        );
        assert_eq!(v4.read_with(cx4, |v, _| v.active()), 0);
        close_window(cx4);

        // The company named on the command line is the only tab, whatever was kept.
        let src = w.source("gamma");
        cx.update(bind_keys);
        let launch = Launch::Start(Start::Only(src));
        let (v5, cx5) = cx.add_window_view(move |window, cx| {
            let app = WbApp::new_kept(launch, None, Arc::new(|| {}), Kept::default(), cx);
            window.focus(app.focus_handle_ref(), cx);
            app
        });
        cx5.run_until_parked();
        assert_eq!(v5.read_with(cx5, |v, _| v.tabs().len()), 1);
        assert_eq!(
            v5.read_with(cx5, |v, _| ledger_gui::owner::book_id_of_dir(
                &v.tabs()[0].source.data_dir
            )),
            Some("gamma".to_string())
        );
        close_window(cx5);
    }

    #[gpui::test]
    fn the_open_tabs_and_each_ones_page_and_period_are_kept_and_come_back(cx: &mut TestAppContext) {
        let (w, _, _, _) = three();
        let (view, vcx) = start_with_prefs(cx, &w, &[("open_companies", "alpha,beta,gamma")]);
        view.update(vcx, |app, cx| {
            app.activate(0, cx);
            app.go(Route::Reports(ReportKind::BalanceSheet), cx);
            let p = &mut app.tab_mut().unwrap().pages;
            p.report_range = Range::Custom(d(2026, 1, 1), d(2026, 6, 30));
            p.reports.columns = Columns::Quarter;
            p.reports.compare = Compare::PriorYear;
            app.activate(1, cx);
            app.go(Route::Transactions, cx);
            app.activate(2, cx);
            app.go(Route::Accounts, cx);
            app.save(cx);
        });
        vcx.run_until_parked();
        let kept = view.read_with(vcx, |v, _| v.kept().clone());
        assert_eq!(kept.get(&w.open_key()).as_deref(), Some("alpha,beta,gamma"));
        assert_eq!(kept.get(&w.active_key()).as_deref(), Some("gamma"));
        for key in [
            "scheme",
            "scheme_filter",
            "dark",
            "dock_agent",
            "dock_height",
        ] {
            assert!(kept.get(key).is_some(), "{key} not kept");
        }
        close_window(vcx);

        // Next time: the same tabs, order, front tab, pages and periods.
        cx.update(bind_keys);
        let launch = Launch::Start(Start::Restore {
            root: w.root.clone(),
            fallback: w.source("alpha"),
        });
        let (view, vcx) = cx.add_window_view(move |window, cx| {
            let app = WbApp::new_kept(launch, None, Arc::new(|| {}), kept, cx);
            window.focus(app.focus_handle_ref(), cx);
            app
        });
        vcx.simulate_resize(size(px(1280.0), px(800.0)));
        loaded(&view, vcx);
        assert_eq!(
            titles(&view, vcx),
            ["Alpha Co · alpha", "Beta Co · beta", "Gamma Co · gamma"]
        );
        assert_eq!(view.read_with(vcx, |v, _| v.active()), 2);
        view.read_with(vcx, |app, _| {
            let tabs = app.tabs();
            assert_eq!(
                tabs[0].nav.current,
                Route::Reports(ReportKind::BalanceSheet)
            );
            assert_eq!(tabs[1].nav.current, Route::Transactions);
            assert_eq!(tabs[2].nav.current, Route::Accounts);
            assert_eq!(
                tabs[0].pages.report_range,
                Range::Custom(d(2026, 1, 1), d(2026, 6, 30))
            );
            assert_eq!(tabs[0].pages.reports.columns, Columns::Quarter);
            assert_eq!(tabs[0].pages.reports.compare, Compare::PriorYear);
            assert_eq!(tabs[1].pages.report_range, Range::YearToDate);
        });

        // A tab closed in the run is remembered as it was left, and comes back
        // as it was when opened again.
        close_tab(&view, vcx, "Alpha Co");
        gpui_support::click(vcx, "open-company");
        gpui_support::click(vcx, "open-company-0");
        loaded(&view, vcx);
        view.update(vcx, |app, cx| {
            let last = app.tabs().len() - 1;
            assert_eq!(
                app.tabs()[last].nav.current,
                Route::Reports(ReportKind::BalanceSheet)
            );
            app.save(cx);
            assert_eq!(
                app.kept().get(&w.open_key()).as_deref(),
                Some("beta,gamma,alpha")
            );
            assert_eq!(app.kept().get(&w.active_key()).as_deref(), Some("alpha"));
        });

        // Closing the last tab keeps an empty open list, and the next start
        // opens the data root's first.
        for _ in 0..3 {
            gpui_support::click(vcx, "tab-close-0");
        }
        assert!(view.read_with(vcx, |v, _| v.tabs().is_empty()));
        let none = view.update(vcx, |app, cx| {
            app.save(cx);
            app.kept().clone()
        });
        assert_eq!(none.get(&w.open_key()).as_deref(), Some(""));
        close_window(vcx);

        cx.update(bind_keys);
        let launch = Launch::Start(Start::Restore {
            root: w.root.clone(),
            fallback: w.source("alpha"),
        });
        let (view, vcx) = cx.add_window_view(move |window, cx| {
            let app = WbApp::new_kept(launch, None, Arc::new(|| {}), none, cx);
            window.focus(app.focus_handle_ref(), cx);
            app
        });
        vcx.run_until_parked();
        assert_eq!(v_tabs_len(&view, vcx), 1);
        assert_eq!(
            view.read_with(vcx, |v, _| ledger_gui::owner::book_id_of_dir(
                &v.tabs()[0].source.data_dir
            )),
            Some("alpha".to_string())
        );
        close_window(vcx);
    }

    fn v_tabs_len(view: &gpui::Entity<WbApp>, cx: &mut gpui::VisualTestContext) -> usize {
        view.read_with(cx, |v, _| v.tabs().len())
    }

    // ---- closing and the empty state ---------------------------------------------

    #[gpui::test]
    fn closing_the_front_tab_shows_a_neighbour_and_the_last_leaves_an_empty_window(
        cx: &mut TestAppContext,
    ) {
        let (w, _, _, _) = three();
        let (view, cx) = start_with_prefs(cx, &w, &[("open_companies", "alpha,beta,gamma")]);
        show_tab(&view, cx, "Beta Co");
        close_tab(&view, cx, "Beta Co");
        assert_eq!(titles(&view, cx), ["Alpha Co · alpha", "Gamma Co · gamma"]);
        assert_eq!(
            view.read_with(cx, |v, _| v.window_title()),
            "Gamma Co · gamma — Wanderbooks"
        );
        // A tab behind the front one closing leaves the front one in front.
        close_tab(&view, cx, "Alpha Co");
        assert_eq!(titles(&view, cx), ["Gamma Co · gamma"]);
        assert_eq!(
            view.read_with(cx, |v, _| v.window_title()),
            "Gamma Co · gamma — Wanderbooks"
        );
        // The last one.
        close_tab(&view, cx, "Gamma Co");
        assert!(view.read_with(cx, |v, _| v.tabs().is_empty() && v.tab().is_none()));
        assert_eq!(view.read_with(cx, |v, _| v.window_title()), "Wanderbooks");
        assert!(gpui_support::bounds(cx, "tab-0").is_none());
        assert!(gpui_support::bounds(cx, "overview").is_none());
        assert!(gpui_support::bounds(cx, "loading").is_none());
        gpui_support::require_bounds(cx, "open-company");

        // The bar is still there, and "+" opens a company from the empty window.
        gpui_support::click(cx, "open-company");
        let beta_idx = gpui_support::a11y_tree(cx)
            .nodes
            .iter()
            .position(|n| n.label.as_deref() == Some("Beta Co"))
            .expect("Beta Co in + list");
        let _ = beta_idx;
        // Companies are listed alphabetically: alpha=0, beta=1, gamma=2.
        gpui_support::click(cx, "open-company-1");
        loaded(&view, cx);
        assert_eq!(titles(&view, cx), ["Beta Co · beta"]);
        assert!(!shows(cx, "No company is open"));
    }

    #[gpui::test]
    fn the_tab_in_front_is_marked_by_more_than_colour(cx: &mut TestAppContext) {
        let (w, _, _, _) = three();
        let (view, cx) = start_with_prefs(cx, &w, &[("open_companies", "alpha,beta")]);
        let tree = gpui_support::a11y_tree(cx);
        assert_eq!(
            tree.by_element_id("tab-0").and_then(|n| n.selected),
            Some(true)
        );
        assert_eq!(
            tree.by_element_id("tab-1").and_then(|n| n.selected),
            Some(false)
        );

        show_tab(&view, cx, "Beta Co");
        let tree = gpui_support::a11y_tree(cx);
        assert_eq!(
            tree.by_element_id("tab-0").and_then(|n| n.selected),
            Some(false)
        );
        assert_eq!(
            tree.by_element_id("tab-1").and_then(|n| n.selected),
            Some(true)
        );

        // A close control on each, named for its company.
        assert_eq!(
            tree.by_element_id("tab-close-0")
                .and_then(|n| n.label.as_deref()),
            Some("Close Alpha Co · alpha")
        );
        assert_eq!(
            tree.by_element_id("tab-close-1")
                .and_then(|n| n.label.as_deref()),
            Some("Close Beta Co · beta")
        );
    }

    // ---- 9: the bar's place --------------------------------------------------------

    #[gpui::test]
    fn the_bar_spans_the_window_above_the_sidebar(cx: &mut TestAppContext) {
        let win_size = size(px(1280.0), px(600.0));
        let w = World::new();
        let (_view, cx) = shown(
            cx,
            &w,
            &["Wanderland Labs LLC", "Fernhill Studio"],
            false,
            win_size,
        );
        let bar = gpui_support::require_bounds(cx, "tab-bar");
        assert_eq!(bar.left(), px(0.0));
        assert_eq!(bar.top(), px(0.0));
        assert!(bar.right() >= px(1280.0 - 0.5), "{bar:?}");
        assert!((f32::from(bar.size.height) - 36.0).abs() < 0.5, "{bar:?}");

        for sel in ["tab-0", "tab-1"] {
            let tab = gpui_support::require_bounds(cx, sel);
            assert!(
                tab.left() >= bar.left()
                    && tab.right() <= bar.right()
                    && tab.top() >= bar.top()
                    && tab.bottom() <= bar.bottom() + px(0.5),
                "{sel}: {tab:?} is not in {bar:?}"
            );
        }
        let first = gpui_support::require_bounds(cx, "tab-0");
        assert!(
            first.left() < px(224.0),
            "the first tab is above the sidebar"
        );

        let sidebar = gpui_support::require_bounds(cx, "sidebar");
        assert!(
            sidebar.top() >= bar.bottom() - px(0.5),
            "sidebar {sidebar:?} must start below {bar:?}"
        );
        for sel in ["nav-overview", "nav-journal"] {
            let r = gpui_support::require_bounds(cx, sel);
            assert!(
                r.top() >= bar.bottom() - px(0.5),
                "{sel} {r:?} under {bar:?}"
            );
        }
    }

    #[gpui::test]
    fn the_plus_follows_the_last_tab_and_stays_whole_when_the_tabs_overflow(
        cx: &mut TestAppContext,
    ) {
        let win_size = size(px(1100.0), px(200.0));
        let w1 = World::new();
        let (_v1, cx1) = shown(
            cx,
            &w1,
            &["Wanderland Labs LLC", "Fernhill Studio"],
            false,
            win_size,
        );
        let last = gpui_support::require_bounds(cx1, "tab-1");
        let plus = gpui_support::require_bounds(cx1, "open-company");
        assert!(
            plus.left() >= last.right() && plus.left() - last.right() < px(16.0),
            "the + at {plus:?} is not just after the last tab {last:?}"
        );
        assert!(plus.right() < px(550.0), "few tabs: + is not at far right");
        close_window(cx1);

        // Many: the "+" is at the right edge, whole; step controls appear; active tab revealed.
        let names: Vec<String> = (0..9).map(|i| format!("Company number {i}")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let w2 = World::new();
        let (v2, cx2) = shown(cx, &w2, &refs, false, win_size);
        v2.update(cx2, |app, cx| app.activate(8, cx));
        cx2.run_until_parked();
        let plus = gpui_support::require_bounds(cx2, "open-company");
        assert!(
            plus.right() <= px(1100.5) && plus.right() > px(1100.0 - 24.0),
            "the + at {plus:?} is not at the right edge"
        );
        assert!(
            plus.left() >= px(0.0) && plus.size.width >= px(20.0),
            "{plus:?} is whole"
        );
        gpui_support::require_bounds(cx2, "tab-prev");
        gpui_support::require_bounds(cx2, "tab-next");
        let front = gpui_support::require_bounds(cx2, "tab-8");
        assert!(
            front.right() <= plus.left() + px(0.5),
            "{front:?} under the + {plus:?}"
        );
    }

    // ---- 10: names remembered ---------------------------------------------------------

    #[gpui::test]
    fn a_name_is_remembered_and_shown_in_the_plus_list_and_on_a_loading_tab(
        cx: &mut TestAppContext,
    ) {
        let (w, _, _, _) = three();
        let (view, vcx) = start_with_prefs(cx, &w, &[("open_companies", "alpha,beta")]);
        view.read_with(vcx, |app, _| {
            assert_eq!(app.remembered_name("beta"), Some("Beta Co"));
            assert_eq!(app.remembered_name("gamma"), None);
        });

        // Beta closed: "+" offers it by name with its id beside, and gamma,
        // never opened here, by its id alone.
        close_tab(&view, vcx, "Beta Co");
        gpui_support::click(vcx, "open-company");
        let tree = gpui_support::a11y_tree(vcx);
        assert!(tree.has_label_containing("Open a company"));
        assert!(tree.has_label("Beta Co"));
        gpui_support::require_bounds(vcx, "open-company-0");
        gpui_support::require_bounds(vcx, "open-company-1");
        view.read_with(vcx, |app, _| {
            assert_eq!(app.companies_not_open(), vec!["beta", "gamma"]);
        });
        assert!(tree.has_label("gamma"));
        assert!(!tree.has_label("Gamma Co"), "gamma's name was never read");

        gpui_support::click(vcx, "open-company-0");
        loaded(&view, vcx);
        view.update(vcx, |app, cx| app.save(cx));
        let kept = view.read_with(vcx, |app, _| app.kept().clone());
        assert_eq!(
            kept.get(&w.kept_key("beta", "name")).as_deref(),
            Some("Beta Co")
        );
        close_window(vcx);

        // Start a window with alpha's remembered name removed, before books load:
        // alpha shows its id, beta shows its remembered name.
        let mut map = std::collections::BTreeMap::new();
        for (k, v) in [
            (w.open_key(), "alpha,beta".to_string()),
            (w.kept_key("beta", "name"), "Beta Co".to_string()),
        ] {
            map.insert(k, v);
        }
        let _ = kept.get("scheme");
        let fresh_kept = Kept::in_memory(map);
        cx.update(bind_keys);
        let launch = Launch::Start(Start::Restore {
            root: w.root.clone(),
            fallback: w.source("alpha"),
        });
        let (loading_view, lcx) = cx.add_window_view(move |window, cx| {
            let app = WbApp::new_kept(launch, None, Arc::new(|| {}), fresh_kept, cx);
            window.focus(app.focus_handle_ref(), cx);
            app
        });
        loading_view.read_with(lcx, |app, _| {
            assert_eq!(app.remembered_name("alpha"), None);
            assert_eq!(app.tabs()[0].title(), "alpha");
            assert_eq!(app.tabs()[1].title(), "Beta Co · beta");
        });
    }

    #[gpui::test]
    fn the_plus_list_says_so_when_every_company_is_open(cx: &mut TestAppContext) {
        let w = World::new();
        w.company("alpha", "Alpha Co", 1_000_000, 100);
        let (view, cx) = start_with_prefs(cx, &w, &[("open_companies", "alpha")]);
        gpui_support::click(cx, "open-company");
        gpui_support::require_bounds(cx, "menu-popover");
        assert!(gpui_support::bounds(cx, "open-company-0").is_none());
        view.read_with(cx, |v, _| {
            assert!(v.companies_not_open().is_empty());
            assert_eq!(
                v.menu_open(),
                &ledger_gui::ui::menu::Open::Companies(vec![])
            );
        });
    }

    // ---- 7: read-only, in a tab that is not in front -----------------------------

    #[cfg(unix)]
    #[gpui::test]
    fn every_tab_never_writes_into_its_books_in_front_or_not(cx: &mut TestAppContext) {
        let dir = std::env::temp_dir().join(format!("ledger-gui-tabs-ro-{}", std::process::id()));
        if dir.exists() {
            set_read_only(&dir, false);
            std::fs::remove_dir_all(&dir).unwrap();
        }
        let _restore = Writable(dir.clone());
        let t = d(2026, 10, 12);
        ledger_gui::demo::build(&dir.join("one"), t).unwrap();
        ledger_gui::demo::build(&dir.join("two"), t).unwrap();
        let source = |n: &str| Source {
            data_dir: dir.join(n).join("books-data"),
            today: Some(t),
        };
        set_read_only(&dir, true);
        let before = tree(&dir);

        let books = data::load_once(&source("two")).unwrap();
        let entry = books.entries.last().map(|e| e.id).unwrap();
        let cash = books.cash_accounts[0];
        let doc = books.attachments.last().map(|a| a.id).unwrap();
        let asset = books
            .ledger
            .registered_assets()
            .next()
            .map(|a| a.id)
            .unwrap();
        let party = books.ledger.parties().next().map(|p| p.id).unwrap();
        let projects: Vec<u32> = books.ledger.list_classes().iter().map(|c| c.id).collect();
        drop(books);

        let (one, two) = (source("one"), source("two"));
        cx.update(bind_keys);
        let launch = Launch::Start(Start::Only(one));
        let (view, vcx) = cx.add_window_view(move |window, cx| {
            let mut app = WbApp::new_kept(launch, None, Arc::new(|| {}), Kept::default(), cx);
            app.open(two, cx);
            // Integration tests link the normal library. Keep both caches in
            // memory so a warm developer cache cannot hide cold render time.
            for tab in app.tabs() {
                tab.pages.receipts.attach(tab.jobs().spawner(), None, None);
            }
            app.activate(0, cx);
            window.focus(app.focus_handle_ref(), cx);
            app
        });
        vcx.simulate_resize(size(px(1280.0), px(800.0)));
        loaded(&view, vcx);
        assert_eq!(view.read_with(vcx, |v, _| v.active()), 0);

        // Background tab follows live unseen.
        for _ in 0..5 {
            view.update(vcx, |app, cx| app.pump(cx));
            vcx.run_until_parked();
            std::thread::sleep(Duration::from_millis(20));
        }

        // Switch to tab 1 and render every page.
        view.update(vcx, |app, cx| app.activate(1, cx));
        vcx.run_until_parked();
        let mut routes = vec![
            Route::Overview,
            Route::Transactions,
            Route::Entry(entry),
            Route::Cash,
            Route::Profit,
            Route::Reports(ReportKind::ProfitAndLoss),
            Route::Reports(ReportKind::BalanceSheet),
            Route::Reports(ReportKind::CashFlow),
            Route::Reports(ReportKind::TrialBalance),
            Route::Reports(ReportKind::GeneralLedger),
            Route::Reports(ReportKind::TaxSummary),
            Route::Reports(ReportKind::Vendor1099),
            Route::Reports(ReportKind::ArAging),
            Route::Reports(ReportKind::ApAging),
            Route::Reports(ReportKind::MembersEquity),
            Route::Reports(ReportKind::FixedAssetRegister),
            Route::Accounts,
            Route::Account(cash),
            Route::Assets,
            Route::Asset(asset),
            Route::Parties,
            Route::Party(party),
            Route::Projects,
            Route::Document(doc),
            Route::Documents,
            Route::Company,
            Route::Journal,
        ];
        routes.extend(projects.into_iter().map(Route::Project));
        for route in routes {
            gpui_support::go(&view, vcx, route);
            super::read_only::settle(&view, vcx);
        }
        for i in [0, 1, 0, 1] {
            view.update(vcx, |app, cx| app.activate(i, cx));
            vcx.run_until_parked();
        }
        close_window(vcx);
        drop(view);

        let after = tree(&dir);
        set_read_only(&dir, false);
        let changed: Vec<_> = before
            .keys()
            .chain(after.keys())
            .filter(|k| before.get(*k) != after.get(*k))
            .collect();
        assert!(changed.is_empty(), "the viewer changed {changed:?}");
    }

    // ---- 8: how the bar looks & folder-name independence ---------------------

    #[gpui::test]
    fn the_tab_bar_with_one_two_and_many_tabs(cx: &mut TestAppContext) {
        let bar_size = size(px(900.0), px(160.0));
        for dark in [false, true] {
            let w1 = World::new();
            let (v1, cx1) = shown(cx, &w1, &["Wanderland Labs LLC"], dark, bar_size);
            let bar = gpui_support::require_bounds(cx1, "tab-bar");
            let t0 = gpui_support::require_bounds(cx1, "tab-0");
            let plus = gpui_support::require_bounds(cx1, "open-company");
            assert!(t0.right() <= plus.left() && plus.right() <= bar.right());
            assert_eq!(v1.read_with(cx1, |v, _| v.tabs().len()), 1);
            close_window(cx1);

            let w2 = World::new();
            let (v2, cx2) = shown(
                cx,
                &w2,
                &["Wanderland Labs LLC", "Fernhill Studio"],
                dark,
                bar_size,
            );
            let t0 = gpui_support::require_bounds(cx2, "tab-0");
            let t1 = gpui_support::require_bounds(cx2, "tab-1");
            assert!(t0.right() <= t1.left());
            assert_eq!(
                titles(&v2, cx2),
                ["Wanderland Labs LLC · co-0", "Fernhill Studio · co-1"]
            );
            close_window(cx2);

            let names = [
                "Wanderland Labs LLC",
                "Fernhill Studio",
                "Northgate Holdings Incorporated",
                "Oak & Ash Carpentry",
                "Harbor Lane Books",
                "Quill and Compass",
                "Mossy Rock Farm",
                "Lantern Works",
                "Birch Street Bakery",
                "Tidewater Consulting Group",
            ];
            let w3 = World::new();
            let (v3, cx3) = shown(cx, &w3, &names, dark, bar_size);
            v3.update(cx3, |app, cx| app.activate(9, cx));
            cx3.run_until_parked();
            let bar = gpui_support::require_bounds(cx3, "tab-bar");
            let plus = gpui_support::require_bounds(cx3, "open-company");
            assert!(
                plus.top() >= bar.top()
                    && plus.bottom() <= bar.bottom() + px(0.5)
                    && plus.right() <= bar.right() + px(0.5),
                "dark={dark}: + {plus:?} must sit inside {bar:?}"
            );
            gpui_support::require_bounds(cx3, "tab-prev");
            gpui_support::require_bounds(cx3, "tab-next");
            close_window(cx3);
        }
    }

    #[gpui::test]
    fn the_bar_is_the_same_from_differently_named_folders(cx: &mut TestAppContext) {
        let bar_size = size(px(900.0), px(160.0));
        let names = ["Wanderland Labs LLC", "Fernhill Studio"];
        let mut seen = Vec::new();
        for (prefix, dark) in [
            ("a-", false),
            ("zzzz-a-much-longer-name-", false),
            ("a-", true),
            ("zzzz-a-much-longer-name-", true),
        ] {
            let w = World::named(prefix);
            let (view, vcx) = shown(cx, &w, &names, dark, bar_size);
            let ids: Vec<_> = view.read_with(vcx, |app, _| {
                app.tabs()
                    .iter()
                    .map(|t| ledger_gui::owner::book_id_of_dir(&t.source.data_dir).unwrap())
                    .collect()
            });
            let t0 = gpui_support::require_bounds(vcx, "tab-0");
            let t1 = gpui_support::require_bounds(vcx, "tab-1");
            let plus = gpui_support::require_bounds(vcx, "open-company");
            seen.push((ids, titles(&view, vcx), t0, t1, plus));
            close_window(vcx);
        }
        for (i, j) in [(0, 1), (2, 3)] {
            assert_eq!(seen[i].0, vec!["co-0", "co-1"]);
            assert_eq!(seen[i], seen[j]);
        }
    }

    #[gpui::test]
    fn the_empty_window_and_the_plus_list(cx: &mut TestAppContext) {
        for dark in [false, true] {
            let w = World::new();
            let (view, vcx) = shown(
                cx,
                &w,
                &["Wanderland Labs LLC"],
                dark,
                size(px(900.0), px(420.0)),
            );
            close_tab(&view, vcx, "Wanderland Labs LLC");
            assert!(view.read_with(vcx, |v, _| v.tabs().is_empty() && v.tab().is_none()));
            assert!(gpui_support::bounds(vcx, "tab-0").is_none());
            assert!(gpui_support::bounds(vcx, "overview").is_none());
            assert!(gpui_support::bounds(vcx, "loading").is_none());
            gpui_support::require_bounds(vcx, "tab-bar");
            gpui_support::require_bounds(vcx, "open-company");
            close_window(vcx);

            let w = World::new();
            w.company("alpha", "Alpha Co", 1_000_000, 100);
            w.company("beta", "Beta Co", 1_000_000, 100);
            w.company("gamma", "Gamma Co", 1_000_000, 100);
            let mode = if dark { "true" } else { "false" };
            let (_view, vcx) = start(
                cx,
                &w,
                w.filed(prefs(&[("open_companies", "alpha"), ("dark", mode)])),
                size(px(900.0), px(420.0)),
            );
            gpui_support::click(vcx, "open-company");
            gpui_support::require_bounds(vcx, "menu-popover");
            gpui_support::require_bounds(vcx, "open-company-0");
            gpui_support::require_bounds(vcx, "open-company-1");
            assert!(shows(vcx, "beta"));
            assert!(shows(vcx, "gamma"));
            close_window(vcx);
        }
    }

    // ---- 11-13: the company's name and status card ---------------------------

    #[gpui::test]
    fn nothing_in_the_top_bar_or_page_shows_the_company_name(cx: &mut TestAppContext) {
        for dark in [false, true] {
            for route in [Route::Overview, Route::Cash, Route::Journal] {
                let w = World::new();
                let (view, vcx) = shown(
                    cx,
                    &w,
                    &["Wanderland Labs LLC", "Fernhill Studio"],
                    dark,
                    size(px(1280.0), px(700.0)),
                );
                gpui_support::go(&view, vcx, route.clone());
                let tree = gpui_support::a11y_tree(vcx);
                assert_eq!(
                    tree.by_element_id("company-name")
                        .and_then(|n| n.label.as_deref()),
                    Some("Wanderland Labs LLC · co-0")
                );
                assert_ne!(
                    tree.by_element_id("crumb-here")
                        .and_then(|n| n.label.as_deref()),
                    Some("Wanderland Labs LLC · co-0")
                );
                assert!(
                    !tree
                        .by_element_id("page-scroll")
                        .and_then(|n| n.label.as_deref())
                        .is_some_and(|l| l.contains("Wanderland")),
                    "{route:?} dark={dark}"
                );
                close_window(vcx);
            }
        }
    }

    #[gpui::test]
    fn the_status_card_shows_the_company_in_front_and_follows_the_tab(cx: &mut TestAppContext) {
        for dark in [false, true] {
            let (w, _, _, _) = three();
            let mode = if dark { "true" } else { "false" };
            let (view, vcx) = start(
                cx,
                &w,
                w.filed(prefs(&[("open_companies", "alpha,beta"), ("dark", mode)])),
                size(px(1280.0), px(900.0)),
            );
            let tree = gpui_support::a11y_tree(vcx);
            assert_eq!(
                tree.by_element_id("company-name")
                    .and_then(|n| n.label.as_deref()),
                Some("Alpha Co · alpha")
            );
            assert!(tree.has_label_containing("Journal chain verified"));
            let status_b = gpui_support::require_bounds(vcx, "live-status");
            vcx.simulate_mouse_move(status_b.center(), None, gpui::Modifiers::none());
            vcx.executor().advance_clock(Duration::from_millis(600));
            vcx.run_until_parked();
            let tip = gpui_support::a11y_tree(vcx)
                .by_element_id("status-tooltip")
                .and_then(|n| n.label.clone())
                .unwrap_or_default();
            assert!(
                tip.contains("Alpha Co") && tip.contains("Live · event "),
                "{tip:?}"
            );

            show_tab(&view, vcx, "Beta Co");
            let tree = gpui_support::a11y_tree(vcx);
            assert_eq!(
                tree.by_element_id("company-name")
                    .and_then(|n| n.label.as_deref()),
                Some("Beta Co · beta")
            );
            assert_eq!(
                view.read_with(vcx, |v, _| v.window_title()),
                "Beta Co · beta — Wanderbooks"
            );
            close_window(vcx);
        }
    }

    #[gpui::test]
    fn the_rail_shows_the_badge_alone_with_the_name_on_hover(cx: &mut TestAppContext) {
        let (w, _, _, _) = three();
        let (_view, cx) = start(
            cx,
            &w,
            w.filed(prefs(&[
                ("open_companies", "alpha,beta"),
                ("dark", "false"),
            ])),
            size(px(900.0), px(700.0)),
        );
        let tree = gpui_support::a11y_tree(cx);
        assert!(
            tree.by_element_id("company-name").is_none(),
            "the rail has no room for the name"
        );
        let integ = gpui_support::require_bounds(cx, "integrity");
        cx.simulate_mouse_move(integ.center(), None, gpui::Modifiers::none());
        cx.executor().advance_clock(Duration::from_millis(600));
        cx.run_until_parked();
        let tip = gpui_support::a11y_tree(cx)
            .by_element_id("status-tooltip")
            .and_then(|n| n.label.clone())
            .unwrap_or_default();
        assert!(
            tip.starts_with("Alpha Co · alpha\n"),
            "the name leads: {tip:?}"
        );
        assert!(tip.contains("· event "), "{tip:?}");
        assert!(
            tip.contains("Live") || tip.contains("Not following"),
            "{tip:?}"
        );
        assert!(tip.contains("Journal chain verified"), "{tip:?}");
    }

    #[gpui::test]
    fn the_overview_opens_with_its_summary_sentence_and_never_names_the_company(
        cx: &mut TestAppContext,
    ) {
        for dark in [false, true] {
            let w = World::new();
            let (_view, vcx) = shown(cx, &w, &["Alpha Co"], dark, size(px(1280.0), px(800.0)));
            let tree = gpui_support::a11y_tree(vcx);
            let lead = tree
                .by_element_id("page-lead")
                .and_then(|n| n.label.as_deref())
                .expect("page-lead");
            assert!(
                lead.starts_with("You have $8,765.44 in cash and owe $0.00."),
                "dark {dark}: the page opens with {lead:?}"
            );
            let lead_b = gpui_support::require_bounds(vcx, "page-lead");
            let kpi_b = gpui_support::require_bounds(vcx, "kpi-grid");
            assert!(lead_b.bottom() <= kpi_b.top() + px(1.0));
            assert!(lead_b.size.height > px(20.0));
            close_window(vcx);
        }
    }

    #[gpui::test]
    fn the_overview_of_books_with_no_transactions_opens_the_same_way(cx: &mut TestAppContext) {
        let w = World::new();
        let id = "empty-co";
        let root = Root::find(Some(&w.root)).unwrap();
        let mut s = root
            .create_book(&BookId::parse(id).unwrap(), Currency::USD)
            .unwrap();
        s.add_account("1000", "Cash", AccountType::Asset, None, false)
            .unwrap();
        drop(s);
        let source = w.source(id);
        let books = Arc::new(data::load_once(&source).unwrap());
        let (_view, cx) = gpui_support::open_app(cx, books, size(px(1280.0), px(800.0)));
        let tree = gpui_support::a11y_tree(cx);
        let lead = tree
            .by_element_id("page-lead")
            .and_then(|n| n.label.as_deref())
            .expect("page-lead");
        assert!(
            lead.starts_with("No transactions yet."),
            "opens with {lead:?}"
        );
    }

    // ---- 14: threads, held jobs and the window's close ---------------------------

    fn ask_for_a_restore(view: &gpui::Entity<WbApp>, cx: &mut gpui::VisualTestContext) {
        gpui_support::click(cx, "books-menu");
        gpui_support::click(cx, "owner-restore");
        let source = view.read_with(cx, |app, _| match &app.tab().unwrap().owner.dialog {
            ledger_gui::ui::owner_dialogs::OwnerDialog::Restore(f) => f.source.clone(),
            _ => unreachable!("restore dialog"),
        });
        source.update(cx, |f, cx| f.set_text("/media/disk/alpha.git", cx));
        cx.run_until_parked();
        gpui_support::click(cx, "restore-check");
        pump_until(view, cx, "restore plan checked", |app| {
            matches!(
                &app.tab().unwrap().owner.dialog,
                ledger_gui::ui::owner_dialogs::OwnerDialog::Restore(f) if f.plan.is_some()
            )
        });
        gpui_support::click(cx, "restore-do");
    }

    #[gpui::test]
    fn a_restore_under_way_holds_its_tab_and_the_window_open(cx: &mut TestAppContext) {
        let (w, _, _, _) = three();
        let owner = Gated::new();
        let (view, cx) = start_no_wait(
            cx,
            &w,
            prefs(&[("open_companies", "alpha,beta")]),
            size(px(1280.0), px(800.0)),
            Some(owner.clone()),
        );
        loaded(&view, cx);
        assert!(view.read_with(cx, |v, _| v.holding().is_empty()));

        ask_for_a_restore(&view, cx);
        pump_until(&view, cx, "owner asked to restore", |_| {
            owner.entered.is_open()
        });
        let words = "Restoring these books: wait for it to finish".to_string();
        assert_eq!(
            view.read_with(cx, |v, _| v.holding()),
            [("Alpha Co · alpha".to_string(), words.clone())]
        );

        // Held tab's close control describes the hold and does nothing on click.
        let tree = gpui_support::a11y_tree(cx);
        let close0 = tree.by_element_id("tab-close-0").expect("tab-close-0");
        assert!(
            close0
                .description
                .as_deref()
                .is_some_and(|d| d.contains(&words)),
            "{close0:?}"
        );
        gpui_support::click(cx, "tab-close-0");
        assert_eq!(titles(&view, cx), ["Alpha Co · alpha", "Beta Co · beta"]);
        view.update(cx, |app, cx| app.close(0, cx));
        assert_eq!(titles(&view, cx), ["Alpha Co · alpha", "Beta Co · beta"]);

        // Window close is cancelled and shows Dialog::Held with "Wait for it to finish".
        assert!(!cx.simulate_close());
        cx.run_until_parked();
        gpui_support::require_bounds(cx, "dialog");
        assert!(shows(cx, "The books are being changed"));
        assert!(shows(cx, &format!("Alpha Co · alpha: {words}")));
        gpui_support::require_bounds(cx, "dialog-wait");

        owner.release.open();
        pump_until(&view, cx, "the restore ends", |app| {
            app.holding().is_empty() && app.tab().is_some_and(|t| t.owner.done.is_some())
        });
        cx.update(|win, _| win.refresh());
        cx.run_until_parked();
        assert!(shows(cx, "Restored as"));
        close_tab(&view, cx, "Alpha Co");
        assert_eq!(titles(&view, cx), ["Beta Co · beta"]);
    }

    #[gpui::test]
    fn a_backup_only_reads_so_its_tab_closes_and_its_thread_ends(cx: &mut TestAppContext) {
        let (w, _, _, _) = three();
        let owner = Gated::new();
        let (view, cx) = start_no_wait(
            cx,
            &w,
            prefs(&[("open_companies", "alpha,beta")]),
            size(px(1280.0), px(800.0)),
            Some(owner.clone()),
        );
        loaded(&view, cx);
        gpui_support::click(cx, "books-menu");
        gpui_support::click(cx, "owner-back-up-now");
        pump_until(&view, cx, "owner asked to back up", |_| {
            owner.entered.is_open()
        });
        let watch = view.read_with(cx, |v, _| v.tabs()[0].jobs().watch());
        assert!(
            watch.running().iter().any(|n| n == "Back up now"),
            "{:?}",
            watch.running()
        );
        assert!(view.read_with(cx, |v, _| v.holding().is_empty()));
        close_tab(&view, cx, "Alpha Co");
        assert_eq!(titles(&view, cx), ["Beta Co · beta"]);
        owner.release.open();
        assert!(
            watch.wait_ended(Duration::from_secs(60)),
            "{:?}",
            watch.running()
        );
    }

    #[gpui::test]
    fn an_export_is_stopped_when_its_tab_closes(cx: &mut TestAppContext) {
        let (w, _, _, _) = three();
        let (view, cx) = start_with_prefs(cx, &w, &[("open_companies", "alpha,beta")]);
        let go = Arc::new(Latch::default());
        let told = Arc::new(Mutex::new(None::<bool>));
        let (go2, told2) = (go.clone(), told.clone());
        let wake = view.read_with(cx, |app, _| app.waker());
        view.update(cx, |app, cx| {
            app.activate(1, cx);
            let t = app.tab_mut().unwrap();
            let jobs = t.jobs().spawner();
            t.owner.start_export(
                &jobs,
                wake,
                "A file".into(),
                Box::new(move |stop| {
                    assert!(go2.wait());
                    *told2.lock().unwrap() = Some(stop.requested());
                    Err("stopped".into())
                }),
            );
            app.activate(0, cx);
        });
        cx.run_until_parked();
        let watch = view.read_with(cx, |v, _| v.tabs()[1].jobs().watch());
        assert!(watch.running().iter().any(|n| n == "export"));
        assert!(view.read_with(cx, |v, _| v.holding().is_empty()));
        close_tab(&view, cx, "Beta Co");
        go.open();
        assert!(
            watch.wait_ended(Duration::from_secs(60)),
            "{:?}",
            watch.running()
        );
        assert_eq!(*told.lock().unwrap(), Some(true));
    }

    // ---- 14b: the dock's agent and its tab ---------------------------------------

    #[cfg(unix)]
    #[test]
    fn a_tab_closed_while_its_agent_is_starting_leaves_no_child_and_no_thread() {
        let mut app = TestAppContext::single();
        let cx = &mut app;
        let (w, _, _, _) = three();
        let work = tempfile::tempdir().unwrap();
        let pidfile = work.path().join("agent.pid");
        let owner = Gated::new();
        *owner.start.lock().unwrap() = Some(agent_script(&pidfile, ""));
        let (view, cx) = start_no_wait(
            cx,
            &w,
            prefs(&[("open_companies", "alpha,beta")]),
            size(px(1280.0), px(800.0)),
            Some(owner.clone()),
        );
        loaded(&view, cx);
        show_tab(&view, cx, "Beta Co");
        gpui_support::click(vcx_or(cx), "dock-toggle");
        pump_until(&view, cx, "owner asked to start agent", |_| {
            owner.entered.is_open()
        });
        let watch = view.read_with(cx, |v, _| v.tabs()[1].jobs().watch());
        assert!(
            watch.running().iter().any(|n| n == "agent start"),
            "{:?}",
            watch.running()
        );
        close_tab(&view, cx, "Beta Co");
        owner.release.open();
        assert!(
            watch.wait_ended(Duration::from_secs(60)),
            "{:?}",
            watch.running()
        );
        cx.run_until_parked();
        assert!(
            !pidfile.exists(),
            "a child was started for a tab that had closed"
        );
    }

    fn vcx_or(cx: &mut gpui::VisualTestContext) -> &mut gpui::VisualTestContext {
        cx
    }

    #[cfg(unix)]
    #[test]
    fn a_tab_closed_with_its_agent_running_ends_the_child_even_if_it_ignores_the_hangup() {
        let mut app = TestAppContext::single();
        let cx = &mut app;
        let (w, _, _, _) = three();
        let work = tempfile::tempdir().unwrap();
        let pidfile = work.path().join("agent.pid");
        let owner = Gated::new();
        owner.release.open();
        *owner.start.lock().unwrap() = Some(agent_script(&pidfile, "trap '' HUP;"));
        let (view, cx) = start_no_wait(
            cx,
            &w,
            prefs(&[("open_companies", "alpha,beta")]),
            size(px(1280.0), px(800.0)),
            Some(owner),
        );
        loaded(&view, cx);
        show_tab(&view, cx, "Beta Co");
        gpui_support::click(cx, "dock-toggle");
        let pid = {
            let end = Instant::now() + Duration::from_secs(60);
            loop {
                cx.update(|win, _| win.refresh());
                cx.run_until_parked();
                if let Ok(text) = std::fs::read_to_string(&pidfile)
                    && let Ok(pid) = text.trim().parse::<u32>()
                {
                    break pid;
                }
                assert!(Instant::now() < end, "the agent never started");
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        assert!(alive(pid));
        let watch = view.read_with(cx, |v, _| v.tabs()[1].jobs().watch());
        assert!(
            watch.running().iter().any(|n| n == "dock agent"),
            "{:?}",
            watch.running()
        );
        close_tab(&view, cx, "Beta Co");
        assert!(
            watch.wait_ended(Duration::from_secs(120)),
            "{:?}",
            watch.running()
        );
        assert!(!alive(pid), "a closed tab's agent survived it");
    }

    // ---- 15: what is kept belongs to the books it was kept for -------------------

    #[gpui::test]
    fn another_data_root_with_a_company_of_the_same_id_inherits_nothing(cx: &mut TestAppContext) {
        let a = World::new();
        a.company("alpha", "Alpha One", 1_000_000, 100);
        a.company("beta", "Beta One", 500_000, 100);
        let (view, vcx) = start_with_prefs(cx, &a, &[("open_companies", "alpha,beta")]);
        view.update(vcx, |app, cx| {
            app.activate(0, cx);
            app.go(Route::Reports(ReportKind::BalanceSheet), cx);
            app.tab_mut().unwrap().pages.report_range =
                Range::Custom(d(2026, 1, 1), d(2026, 6, 30));
            app.save(cx);
        });
        let kept = view.read_with(vcx, |v, _| v.kept().clone());
        close_window(vcx);

        next_second();
        let b = World::new();
        b.company("alpha", "Alpha Two", 2_000_000, 100);
        b.company("beta", "Beta Two", 700_000, 100);

        cx.update(bind_keys);
        let launch = Launch::Start(Start::Restore {
            root: b.root.clone(),
            fallback: b.source("alpha"),
        });
        let k1 = kept.clone();
        let (view, vcx) = cx.add_window_view(move |window, cx| {
            let app = WbApp::new_kept(launch, None, Arc::new(|| {}), k1, cx);
            window.focus(app.focus_handle_ref(), cx);
            app
        });
        view.read_with(vcx, |app, _| {
            assert_eq!(app.tabs().len(), 1, "opened from another root's list");
            assert_ne!(app.tabs()[0].title(), "Alpha One · alpha");
            assert_eq!(app.remembered_name("alpha"), None);
        });
        loaded(&view, vcx);
        assert_eq!(titles(&view, vcx), ["Alpha Two · alpha"]);
        assert_eq!(gpui_support::route(&view, vcx), Route::Overview);
        view.update(vcx, |app, cx| {
            assert_eq!(app.tabs()[0].pages.report_range, Range::YearToDate);
            app.save(cx);
            let k = app.kept();
            assert_eq!(k.get(&a.open_key()).as_deref(), Some("alpha,beta"));
            assert_eq!(
                k.get(&a.kept_key("alpha", "name")).as_deref(),
                Some("Alpha One")
            );
            assert_eq!(
                k.get(&b.kept_key("alpha", "name")).as_deref(),
                Some("Alpha Two")
            );
            assert_ne!(a.kept_key("alpha", "page"), b.kept_key("alpha", "page"));
        });
    }

    #[gpui::test]
    fn books_made_again_under_an_id_start_fresh_and_a_restart_of_the_same_books_does_not(
        cx: &mut TestAppContext,
    ) {
        let w = World::new();
        w.company("alpha", "Alpha One", 1_000_000, 100);
        w.company("beta", "Beta One", 500_000, 100);
        let (view, vcx) = start_with_prefs(cx, &w, &[("open_companies", "alpha,beta")]);
        view.update(vcx, |app, cx| {
            app.activate(0, cx);
            app.go(Route::Reports(ReportKind::BalanceSheet), cx);
            app.tab_mut().unwrap().pages.report_range =
                Range::Custom(d(2026, 1, 1), d(2026, 6, 30));
            app.save(cx);
        });
        let kept = view.read_with(vcx, |v, _| v.kept().clone());
        let identity = kept.get(&w.kept_key("alpha", "identity")).unwrap();
        assert_eq!(identity.len(), 64, "the journal's first line's SHA-256");
        close_window(vcx);

        // Same books, restarted: state and identity come back.
        cx.update(bind_keys);
        let launch = Launch::Start(Start::Restore {
            root: w.root.clone(),
            fallback: w.source("alpha"),
        });
        let k2 = kept.clone();
        let (view, vcx) = cx.add_window_view(move |window, cx| {
            let app = WbApp::new_kept(launch, None, Arc::new(|| {}), k2, cx);
            window.focus(app.focus_handle_ref(), cx);
            app
        });
        loaded(&view, vcx);
        assert_eq!(
            view.read_with(vcx, |v, _| v.tabs()[0].nav.current.clone()),
            Route::Reports(ReportKind::BalanceSheet)
        );
        view.update(vcx, |app, cx| app.save(cx));
        let again = view.read_with(vcx, |v, _| v.kept().clone());
        assert_eq!(
            again.get(&w.kept_key("alpha", "identity")).as_deref(),
            Some(identity.as_str())
        );
        close_window(vcx);

        // Alpha deleted and made again, as other books.
        std::fs::remove_dir_all(w.root.join("books").join("alpha")).unwrap();
        next_second();
        w.company("alpha", "Alpha Two", 2_000_000, 100);
        cx.update(bind_keys);
        let launch = Launch::Start(Start::Restore {
            root: w.root.clone(),
            fallback: w.source("alpha"),
        });
        let (view, vcx) = cx.add_window_view(move |window, cx| {
            let app = WbApp::new_kept(launch, None, Arc::new(|| {}), again, cx);
            window.focus(app.focus_handle_ref(), cx);
            app
        });
        loaded(&view, vcx);
        assert_eq!(titles(&view, vcx), ["Alpha Two · alpha", "Beta One · beta"]);
        view.update(vcx, |app, cx| {
            assert_eq!(app.tabs()[0].nav.current, Route::Overview);
            assert_eq!(app.tabs()[0].pages.report_range, Range::YearToDate);
            assert_eq!(app.remembered_name("alpha"), Some("Alpha Two"));
            assert_eq!(app.remembered_name("beta"), Some("Beta One"));
            app.save(cx);
            let fresh = app.kept();
            assert_ne!(
                fresh.get(&w.kept_key("alpha", "identity")).as_deref(),
                Some(identity.as_str())
            );
            assert_eq!(
                fresh.get(&w.kept_key("alpha", "name")).as_deref(),
                Some("Alpha Two")
            );
            assert_eq!(
                fresh.get(&w.kept_key("alpha", "page")).as_deref(),
                Some("overview")
            );
        });
    }

    #[gpui::test]
    fn books_outside_any_data_root_are_kept_under_their_folder(cx: &mut TestAppContext) {
        let make = |tag: &str| {
            let dir = tempfile::Builder::new()
                .prefix(&format!("wb-gui-folder-{tag}-"))
                .tempdir()
                .unwrap();
            let book = dir.path().join("books-data");
            let mut s = Store::create(&book, Currency::USD).unwrap();
            s.add_account("1000", "Cash", AccountType::Asset, None, false)
                .unwrap();
            drop(s);
            (dir, book)
        };
        fn open<'a>(
            cx: &'a mut TestAppContext,
            book: &Path,
            kept: Kept,
        ) -> (gpui::Entity<WbApp>, &'a mut gpui::VisualTestContext) {
            let src = Source {
                data_dir: book.to_path_buf(),
                today: Some(today()),
            };
            cx.update(bind_keys);
            let launch = Launch::Start(Start::Only(src));
            let (view, vcx) = cx.add_window_view(move |window, cx| {
                let app = WbApp::new_kept(launch, None, Arc::new(|| {}), kept, cx);
                window.focus(app.focus_handle_ref(), cx);
                app
            });
            loaded(&view, vcx);
            (view, vcx)
        }
        let (_one, one) = make("one");
        let (view, vcx) = open(cx, &one, Kept::default());
        view.update(vcx, |app, cx| {
            app.go(Route::Reports(ReportKind::CashFlow), cx);
            app.save(cx);
        });
        let kept = view.read_with(vcx, |v, _| v.kept().clone());
        let key = ledger_gui::app::company_key(&one, "page");
        assert!(key.starts_with("company.dir."), "{key}");
        assert_eq!(kept.get(&key).as_deref(), Some("reports:cash-flow"));
        close_window(vcx);

        // Same folder comes back to its page...
        let (view, vcx) = open(cx, &one, kept.clone());
        assert_eq!(
            view.read_with(vcx, |v, _| v.tabs()[0].nav.current.clone()),
            Route::Reports(ReportKind::CashFlow)
        );
        close_window(vcx);

        // ...another folder, though it is also `books-data`, does not.
        let (_two, two) = make("two");
        let (view, vcx) = open(cx, &two, kept);
        assert_eq!(
            view.read_with(vcx, |v, _| v.tabs()[0].nav.current.clone()),
            Route::Overview
        );
    }

    #[gpui::test]
    fn preferences_written_before_the_keys_had_a_root_are_read_and_not_used(
        cx: &mut TestAppContext,
    ) {
        let (w, _, _, _) = three();
        let old = prefs(&[
            ("open_companies", "beta,gamma"),
            ("active_company", "gamma"),
            ("company.beta.page", "transactions"),
            ("company.beta.name", "Old Beta"),
            ("company.alpha.page", "accounts"),
            ("scheme", "Wanderland/Light"),
        ]);
        let (view, cx) = start_as_is(cx, &w, old, size(px(1280.0), px(800.0)));
        assert_eq!(titles(&view, cx), ["Alpha Co · alpha"]);
        assert_eq!(
            view.read_with(cx, |v, _| v.tabs()[0].nav.current.clone()),
            Route::Overview
        );
        assert_eq!(
            view.read_with(cx, |v, _| v.remembered_name("beta").map(str::to_string)),
            None
        );
    }

    // ---- 16: a start that names a company leaves the open list alone -------------

    #[gpui::test]
    fn a_start_with_a_named_company_never_writes_the_list_of_open_companies(
        cx: &mut TestAppContext,
    ) {
        let (w, _, _, _) = three();
        let (view, vcx) = start_with_prefs(cx, &w, &[("open_companies", "alpha,beta,gamma")]);
        view.update(vcx, |app, cx| {
            app.activate(2, cx);
            app.save(cx);
        });
        let kept = view.read_with(vcx, |v, _| v.kept().clone());
        let list = kept.get(&w.open_key()).unwrap();
        let front = kept.get(&w.active_key()).unwrap();
        assert_eq!(list, "alpha,beta,gamma");
        close_window(vcx);

        // `wanderbooks gui beta`: one tab; another opened and beta closed.
        let src = w.source("beta");
        cx.update(bind_keys);
        let launch = Launch::Start(Start::Only(src));
        let (view, vcx) = cx.add_window_view(move |window, cx| {
            let app = WbApp::new_kept(launch, None, Arc::new(|| {}), kept, cx);
            window.focus(app.focus_handle_ref(), cx);
            app
        });
        vcx.simulate_resize(size(px(1280.0), px(800.0)));
        loaded(&view, vcx);
        assert_eq!(titles(&view, vcx), ["Beta Co · beta"]);
        gpui_support::go(&view, vcx, Route::Transactions);
        view.update(vcx, |app, cx| app.open(w.source("alpha"), cx));
        loaded(&view, vcx);
        close_tab(&view, vcx, "Beta Co");
        assert_eq!(titles(&view, vcx), ["Alpha Co · alpha"]);
        view.update(vcx, |app, cx| {
            app.save(cx);
            let after = app.kept();
            assert_eq!(after.get(&w.open_key()).as_deref(), Some(list.as_str()));
            assert_eq!(after.get(&w.active_key()).as_deref(), Some(front.as_str()));
            assert_eq!(
                after.get(&w.kept_key("beta", "page")).as_deref(),
                Some("transactions")
            );
            assert_eq!(
                after.get(&w.kept_key("alpha", "page")).as_deref(),
                Some("overview")
            );
        });
    }

    // ---- 17: what the tabs share on purpose --------------------------------------

    #[cfg(unix)]
    #[test]
    fn the_docks_height_and_layout_are_the_apps_one_for_every_tab() {
        let mut app = TestAppContext::single();
        let cx = &mut app;
        let (w, _, _, _) = three();
        let owner = Gated::new();
        owner.release.open();
        let (view, cx) = start_no_wait(
            cx,
            &w,
            prefs(&[("open_companies", "alpha,beta")]),
            size(px(1280.0), px(800.0)),
            Some(owner),
        );
        loaded(&view, cx);
        let docks = view.read_with(cx, |app, _| {
            (
                app.tabs()[0].dock.clone().unwrap(),
                app.tabs()[1].dock.clone().unwrap(),
            )
        });
        docks.0.update(cx, |d, cx| d.set_open(true, cx));
        docks.1.update(cx, |d, cx| d.set_open(true, cx));
        cx.run_until_parked();

        let before = gpui_support::require_bounds(cx, "agent-dock").size.height;
        docks.0.update(cx, |d, cx| {
            d.set_height(380.0, cx);
            cx.emit(ledger_gui::ui::dock::DockEvent::Resized(380.0));
        });
        cx.run_until_parked();
        let grown = gpui_support::require_bounds(cx, "agent-dock").size.height;
        assert!(grown > before + px(50.0), "{before:?} -> {grown:?}");
        assert_eq!(view.read_with(cx, |v, _| v.dock_height()), 380.0);

        show_tab(&view, cx, "Beta Co");
        let beta_h = gpui_support::require_bounds(cx, "agent-dock").size.height;
        assert_eq!(beta_h, grown);
    }

    #[gpui::test]
    fn each_tab_keeps_its_own_route_and_page_state_while_sharing_shell_chrome(
        cx: &mut TestAppContext,
    ) {
        let (w, _, _, _) = three();
        let (view, cx) = start_with_prefs(cx, &w, &[("open_companies", "alpha,beta")]);
        gpui_support::go(&view, cx, Route::Cash);
        show_tab(&view, cx, "Beta Co");
        gpui_support::go(&view, cx, Route::Journal);
        gpui_support::resize(cx, 800.0, 800.0);
        gpui_support::require_bounds(cx, "tab-bar");
        gpui_support::require_bounds(cx, "sidebar");
        gpui_support::require_bounds(cx, "top-bar");
        assert_eq!(gpui_support::route(&view, cx), Route::Journal);
        show_tab(&view, cx, "Alpha Co");
        assert_eq!(gpui_support::route(&view, cx), Route::Cash);
    }

    #[gpui::test]
    fn the_color_scheme_is_the_windows_one_for_every_tab(cx: &mut TestAppContext) {
        let (w, _, _, _) = three();
        let (view, cx) = start_with_prefs(cx, &w, &[("open_companies", "alpha,beta")]);
        let was = view.read_with(cx, |v, _| v.palette().sidebar);
        let key = view.read_with(cx, |v, _| v.nav_ui().schemes().scheme_key());
        let other = if key.ends_with("/Dark") {
            scheme_menu::own(false)
        } else {
            scheme_menu::own(true)
        };
        view.update(cx, |app, cx| scheme_menu::choose(app, other, cx));
        cx.run_until_parked();
        let in_alpha = view.read_with(cx, |v, _| v.palette().sidebar);
        assert_ne!(in_alpha, was);

        show_tab(&view, cx, "Beta Co");
        assert_eq!(view.read_with(cx, |v, _| v.palette().sidebar), in_alpha);
        assert_eq!(
            view.read_with(cx, |v, _| v.nav_ui().schemes().scheme_key()),
            other.key()
        );
    }
}
