//! The sidebar's links fit the window (owner, 2026-10-22: at 1479x519
//! half the links hid under the status box with no sign that they
//! scroll). As the window gets shorter the sidebar gives way in three
//! steps, each only when the one before isn't enough: the status card
//! folds to its summary line, then the rows tighten, then the links
//! scroll, with a fade and a chevron at the clipped edge.
//!
//! ```text
//! GOAL: every link reachable and never under the footer, at any height
//!       and scale, sidebar and rail; a window where everything fits
//!       looks exactly as it did.
//! SOURCE: ui/navigation.rs (SidebarFit, fit_sidebar, sidebar, rail, live_status).
//! ```
//!
//! Pure layout-constant checks run by default; GPUI sidebar & rail fit,
//! folding, scrolling, and tooltip tests run under `gpui-tests`
//! (`tests/gpui_shell.rs` also covers 360x400 rail fit and right-click
//! status copy menu; `tests/gpui_compat.rs` holds the full 4-scale
//! `@1/@1.25/@1.5/@2` grid suite).

use ledger_gui::company::COMPACT_BELOW;
use ledger_gui::nav::Section;

#[test]
fn sidebar_threshold_and_section_order_are_stable() {
    assert_eq!(COMPACT_BELOW, 1000.0);
    assert_eq!(Section::ALL.len(), 13);
    assert_eq!(Section::ALL[0], Section::Overview);
    assert_eq!(Section::ALL[Section::ALL.len() - 1], Section::Journal);
}

#[cfg(feature = "gpui-tests")]
#[path = "support/gpui.rs"]
mod gpui_support;

#[cfg(feature = "gpui-tests")]
mod gpui_tests {
    use super::gpui_support;

    use chrono::NaiveDate;
    use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, px, size};
    use ledger_core::{AccountType, Currency, Money, Side};
    use ledger_gui::app::Start;
    use ledger_gui::books::Books;
    use ledger_gui::data::{self, Source};
    use ledger_gui::nav::{Route, Section};
    use ledger_gui::owner::{Agent, Owner, RestorePlan};
    use ledger_gui::ui::app::section_key;
    use ledger_gui::ui::lifecycle::Kept;
    use ledger_gui::ui::theme::{RAIL_W, SIDEBAR_W};
    use ledger_gui::ui::{Launch, WbApp, bind_keys};
    use ledger_store::{DiskCheck, Store};
    use rust_decimal::Decimal;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    /// An owner that never gets asked anything here: it only makes the
    /// viewer show its Books menu, as the live one does.
    struct Quiet;

    impl Owner for Quiet {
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
        ) -> Result<RestorePlan, String> {
            Err("not here".into())
        }
        fn restore(&self, _: &RestorePlan) -> Result<Vec<String>, String> {
            Err("not here".into())
        }
        fn connect(&self, _: Agent, _: &str) -> Result<Vec<String>, String> {
            Err("not here".into())
        }
        fn upgrade_format(&self, _: &str, _: &str) -> Result<Vec<String>, String> {
            Err("not here".into())
        }
    }

    fn today() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 10, 22).unwrap()
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Footer {
        Owners,
        Snapshot,
        Behind,
        Ahead,
        Missing,
        Differs,
        Unreadable,
        Damaged,
        NoMenu,
    }

    const FOOTERS: [Footer; 9] = [
        Footer::Owners,
        Footer::Snapshot,
        Footer::Behind,
        Footer::Ahead,
        Footer::Missing,
        Footer::Differs,
        Footer::Unreadable,
        Footer::Damaged,
        Footer::NoMenu,
    ];

    struct Fixture {
        _dir: tempfile::TempDir,
        _plain_dir: tempfile::TempDir,
        root: PathBuf,
        plain: PathBuf,
    }

    fn usd(c: i64) -> Money {
        Money::new(Decimal::new(c, 2), Currency::USD)
    }

    fn fill(book: &Path) {
        let mut s = Store::create(book, Currency::USD).unwrap();
        let mut add = |code: &str, ty| s.add_account(code, code, ty, None, false).unwrap();
        let cash = add("1000", AccountType::Asset);
        let capital = add("3000", AccountType::Equity);
        let rent = add("6000", AccountType::Expense);
        for i in 0..110i64 {
            let (dr, cr) = if i == 0 {
                (cash, capital)
            } else {
                (rent, cash)
            };
            let e = s
                .create_entry(NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(), "test")
                .unwrap();
            s.add_line(e, dr, Side::Debit, usd(100 + i)).unwrap();
            s.add_line(e, cr, Side::Credit, usd(100 + i)).unwrap();
            s.attach_receipt(
                Some(e),
                "r.pdf",
                "application/pdf",
                format!("%PDF {i}").as_bytes(),
                None,
            )
            .unwrap();
            s.post_entry(e).unwrap();
        }
    }

    fn copy_dir(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap() {
            let p = e.unwrap().path();
            let dest = to.join(p.file_name().unwrap());
            if p.is_dir() {
                copy_dir(&p, &dest);
            } else {
                std::fs::copy(&p, &dest).unwrap();
            }
        }
    }

    impl Fixture {
        fn new() -> Fixture {
            let dir = tempfile::Builder::new()
                .prefix("wb-gui-sidenav-")
                .tempdir()
                .unwrap();
            std::fs::write(dir.path().join(ledger_store::root::MARKER_FILE), b"").unwrap();
            let root = dir.path().join("books").join("wanderland");
            std::fs::create_dir_all(&root).unwrap();
            fill(&root);
            let plain_dir = tempfile::Builder::new()
                .prefix("wb-gui-sidenav-plain-")
                .tempdir()
                .unwrap();
            let plain_book = plain_dir.path().join("wanderland-copy").join("books-data");
            copy_dir(&root, &plain_book);
            Fixture {
                _dir: dir,
                _plain_dir: plain_dir,
                root,
                plain: plain_book,
            }
        }

        fn books(&self, footer: Footer) -> Arc<Books> {
            let data_dir = if footer == Footer::NoMenu {
                self.plain.clone()
            } else {
                self.root.clone()
            };
            let mut b = data::load_once(&Source {
                data_dir,
                today: Some(today()),
            })
            .unwrap();
            match footer {
                Footer::Behind => {
                    b.integrity.disk = DiskCheck::Behind {
                        applied: 550,
                        journal: 559,
                    }
                }
                Footer::Ahead => {
                    b.integrity.disk = DiskCheck::Ahead {
                        applied: 561,
                        journal: 559,
                    }
                }
                Footer::Missing => b.integrity.disk = DiskCheck::Missing,
                Footer::Differs => {
                    b.integrity.disk = DiskCheck::Differs("the entries table differs".into())
                }
                Footer::Unreadable => {
                    b.integrity.disk =
                        DiskCheck::Unreadable("database disk image is malformed".into())
                }
                Footer::Damaged => {
                    b.integrity.file_failures =
                        vec![(3, "missing".into()), (9, "hash differs".into())]
                }
                _ => {}
            }
            Arc::new(b)
        }

        fn open<'a>(
            &self,
            cx: &'a mut TestAppContext,
            footer: Footer,
            route: Route,
            w: f32,
            h: f32,
            scale: f32,
        ) -> (Entity<WbApp>, &'a mut VisualTestContext) {
            cx.update(bind_keys);
            let (view, vcx) = match footer {
                Footer::Owners | Footer::NoMenu => {
                    let data_dir = if footer == Footer::NoMenu {
                        self.plain.clone()
                    } else {
                        self.root.clone()
                    };
                    let src = Source {
                        data_dir,
                        today: Some(today()),
                    };
                    let kept = Kept::in_memory([
                        ("scheme".into(), "Everforest/Dark".into()),
                        ("dark".into(), "true".into()),
                        ("first_connect_done".into(), "1".into()),
                    ]);
                    let launch = Launch::Start(Start::Only(src));
                    let owner: Arc<dyn Owner> = Arc::new(Quiet);
                    let (view, vcx) = cx.add_window_view(move |window, cx| {
                        let app = WbApp::new_kept(launch, Some(owner), Arc::new(|| {}), kept, cx);
                        window.focus(app.focus_handle_ref(), cx);
                        app
                    });
                    let end = Instant::now() + Duration::from_secs(20);
                    loop {
                        view.update(vcx, |app, cx| app.pump(cx));
                        vcx.run_until_parked();
                        if view
                            .read_with(vcx, |app, _| app.tab().is_some_and(|t| t.books.is_some()))
                        {
                            break;
                        }
                        assert!(Instant::now() < end, "sidenav books never loaded");
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    (view, vcx)
                }
                _ => {
                    let b = self.books(footer);
                    gpui_support::open_tabs(cx, vec![b.clone(), b], size(px(w), px(h)))
                }
            };
            view.update(vcx, |app, cx| app.go(route, cx));
            gpui_support::resize_scaled(vcx, w, h, scale);
            (view, vcx)
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Pane {
        Sidebar,
        Rail,
    }

    impl Pane {
        fn panel(self) -> f32 {
            match self {
                Pane::Sidebar => SIDEBAR_W,
                Pane::Rail => RAIL_W,
            }
        }
        fn width(self) -> f32 {
            match self {
                Pane::Sidebar => 1440.0,
                Pane::Rail => 900.0,
            }
        }
    }

    fn close_window(vcx: &mut VisualTestContext) {
        vcx.update(|w, _| w.remove_window());
        vcx.run_until_parked();
    }

    fn assert_clear(cx: &mut VisualTestContext, side: Pane, pt_h: f32, tag: &str) {
        let sidebar = gpui_support::require_bounds(cx, "sidebar");
        assert_eq!(sidebar.size.width, px(side.panel()), "{tag}");
        let view = gpui_support::require_bounds(cx, "sidebar-links");
        let toggle = gpui_support::require_bounds(cx, "theme-toggle");
        let _ = side;
        let footer_top = toggle.top();
        assert!(
            view.bottom() <= footer_top + px(0.5),
            "{tag}: links {view:?} reach footer {toggle:?}"
        );
        if let Some(status) = gpui_support::bounds(cx, "live-status") {
            assert!(
                status.bottom() <= px(pt_h + 0.5),
                "{tag}: live-status {status:?} overflows {pt_h}"
            );
        }
        let integ = gpui_support::require_bounds(cx, "integrity");
        assert!(
            integ.bottom() <= px(pt_h + 0.5),
            "{tag}: integrity {integ:?} overflows {pt_h}"
        );

        let scrolls = gpui_support::bounds(cx, "nav-more-up").is_some()
            || gpui_support::bounds(cx, "nav-more-down").is_some();
        let mut whole = 0usize;
        for s in Section::ALL {
            let sel = format!("nav-{}", section_key(s));
            let r = gpui_support::require_bounds(cx, &sel);
            let seen_top = r.top().max(view.top());
            let seen_bot = r.bottom().min(view.bottom());
            if seen_bot > seen_top {
                assert!(
                    seen_bot <= footer_top + px(0.5),
                    "{tag}: {sel} visible bottom {seen_bot:?} under footer {footer_top:?}"
                );
            }
            let is_whole = r.top() >= view.top() - px(0.5) && r.bottom() <= view.bottom() + px(0.5);
            if is_whole {
                whole += 1;
            } else {
                assert!(
                    scrolls,
                    "{tag}: {sel} at {r:?} cut off with no scrolling in {view:?}"
                );
            }
        }
        assert!(
            whole >= 1,
            "{tag}: no link shows whole in {view:?} (footer {toggle:?})"
        );
    }

    #[gpui::test]
    fn at_1479x519_every_link_shows_unscrolled(cx: &mut TestAppContext) {
        let f = Fixture::new();
        for footer in FOOTERS {
            let (_view, vcx) = f.open(cx, footer, Route::Projects, 1479.0, 519.0, 1.0);
            let tag = format!("{footer:?}");
            assert!(
                gpui_support::bounds(vcx, "nav-more-up").is_none()
                    && gpui_support::bounds(vcx, "nav-more-down").is_none(),
                "{tag}: the links scroll"
            );
            let view_b = gpui_support::require_bounds(vcx, "sidebar-links");
            for s in Section::ALL {
                let sel = format!("nav-{}", section_key(s));
                let r = gpui_support::require_bounds(vcx, &sel);
                assert!(
                    r.top() >= view_b.top() - px(0.5)
                        && r.bottom() <= view_b.bottom() + px(0.5)
                        && r.bottom() <= px(519.5),
                    "{tag}: {sel} at {r:?} isn't whole in {view_b:?}"
                );
                assert!(r.size.height >= px(22.0), "{tag}: {sel} too tight: {r:?}");
            }
            assert_clear(vcx, Pane::Sidebar, 519.0, &tag);
            close_window(vcx);
        }
    }

    #[gpui::test]
    fn the_folded_card_shows_its_checks_on_hover(cx: &mut TestAppContext) {
        let f = Fixture::new();
        for (footer, verdict, word, checks) in [
            (
                Footer::Owners,
                "Live · as of",
                "Live",
                [
                    "Journal chain verified",
                    "Database matches journal",
                    "110 files verified",
                ],
            ),
            (
                Footer::Snapshot,
                "Not following · as of",
                "Not following",
                [
                    "Journal chain verified",
                    "Database matches journal",
                    "110 files verified",
                ],
            ),
            (
                Footer::Differs,
                "Database differs",
                "Not following",
                [
                    "Journal chain verified",
                    "Database differs",
                    "110 files verified",
                ],
            ),
            (
                Footer::Unreadable,
                "Database unreadable",
                "Not following",
                [
                    "Journal chain verified",
                    "Database unreadable",
                    "110 files verified",
                ],
            ),
            (
                Footer::Damaged,
                "2 files damaged",
                "Not following",
                [
                    "Journal chain verified",
                    "Database matches journal",
                    "2 files damaged",
                ],
            ),
        ] {
            for scale in [1.0_f32, 1.25_f32] {
                let tag = format!("{footer:?} @{scale}");
                let (_view, vcx) = f.open(
                    cx,
                    footer,
                    Route::Projects,
                    1479.0 / scale,
                    519.0 / scale,
                    scale,
                );
                assert!(
                    gpui_support::bounds(vcx, "check-0").is_none(),
                    "{tag}: the card must be folded"
                );
                let tree = gpui_support::a11y_tree(vcx);
                let status_node = tree.by_element_id("live-status").expect("live-status");
                assert!(
                    status_node
                        .label
                        .as_deref()
                        .is_some_and(|l| l.contains(word)),
                    "{tag}: status label {:?} missing {word:?}",
                    status_node.label
                );
                let integ_node = tree.by_element_id("integrity").expect("integrity");
                let shown_text = if verdict.contains("as of") {
                    status_node.label.as_deref().unwrap_or("")
                } else {
                    integ_node.label.as_deref().unwrap_or("")
                };
                assert!(
                    shown_text.contains(verdict),
                    "{tag}: expected {verdict:?}, got {shown_text:?}"
                );
                let integ_b = gpui_support::require_bounds(vcx, "integrity");
                assert!(
                    integ_b.right() <= px(SIDEBAR_W) && integ_b.bottom() <= px(519.0 / scale + 0.5),
                    "{tag}: integrity {integ_b:?} overflows sidebar"
                );

                let status_b = gpui_support::require_bounds(vcx, "live-status");
                vcx.simulate_mouse_move(status_b.center(), None, Modifiers::none());
                vcx.executor().advance_clock(Duration::from_millis(600));
                vcx.run_until_parked();
                gpui_support::require_bounds(vcx, "status-tooltip");
                let tip_tree = gpui_support::a11y_tree(vcx);
                let tip_label = tip_tree
                    .by_element_id("status-tooltip")
                    .and_then(|n| n.label.as_deref())
                    .unwrap_or("");
                assert!(tip_label.contains("· event "), "{tag}: {tip_label:?}");
                for c in checks {
                    assert!(
                        tip_label.contains(c),
                        "{tag}: hovered, missing {c:?} in {tip_label:?}"
                    );
                }
                close_window(vcx);
            }
        }
    }

    #[gpui::test]
    fn the_rail_at_519_shows_every_link_unscrolled(cx: &mut TestAppContext) {
        let f = Fixture::new();
        for footer in FOOTERS {
            for route in [Route::Projects, Route::Overview, Route::Journal] {
                let (_view, vcx) = f.open(cx, footer, route.clone(), 900.0, 519.0, 1.0);
                let tag = format!("{footer:?} {route:?}");
                assert!(
                    gpui_support::bounds(vcx, "nav-more-up").is_none()
                        && gpui_support::bounds(vcx, "nav-more-down").is_none(),
                    "{tag}: the rail's links scroll"
                );
                let view_b = gpui_support::require_bounds(vcx, "sidebar-links");
                for s in Section::ALL {
                    let sel = format!("nav-{}", section_key(s));
                    let r = gpui_support::require_bounds(vcx, &sel);
                    assert!(
                        r.top() >= view_b.top() - px(0.5)
                            && r.bottom() <= view_b.bottom() + px(0.5)
                            && r.bottom() <= px(519.5),
                        "{tag}: {sel} at {r:?} isn't whole in {view_b:?}"
                    );
                }
                assert_clear(vcx, Pane::Rail, 519.0, &tag);
                close_window(vcx);
            }
        }
    }

    #[gpui::test]
    fn a_tall_window_keeps_the_whole_card(cx: &mut TestAppContext) {
        let f = Fixture::new();
        let (_view, vcx) = f.open(cx, Footer::Owners, Route::Projects, 1440.0, 920.0, 1.0);
        for i in 0..3 {
            gpui_support::require_bounds(vcx, &format!("check-{i}"));
        }
        let tree = gpui_support::a11y_tree(vcx);
        for c in [
            "Journal chain verified",
            "Database matches journal",
            "110 files verified",
        ] {
            assert!(tree.has_label_containing(c), "missing {c}");
        }
        assert!(gpui_support::bounds(vcx, "nav-more-up").is_none());
        assert!(gpui_support::bounds(vcx, "nav-more-down").is_none());
    }

    #[gpui::test]
    fn scrolling_links_show_the_current_one_and_a_cue(cx: &mut TestAppContext) {
        let f = Fixture::new();
        for side in [Pane::Sidebar, Pane::Rail] {
            let (_v1, cx1) = f.open(cx, Footer::Owners, Route::Journal, side.width(), 300.0, 1.0);
            let view_b = gpui_support::require_bounds(cx1, "sidebar-links");
            let journal = gpui_support::require_bounds(cx1, "nav-journal");
            assert!(
                journal.top() >= view_b.top() - px(0.5)
                    && journal.bottom() <= view_b.bottom() + px(0.5),
                "{side:?}: Journal at {journal:?} not in {view_b:?}"
            );
            gpui_support::require_bounds(cx1, "nav-more-up");
            close_window(cx1);

            let (_v2, cx2) = f.open(
                cx,
                Footer::Owners,
                Route::Overview,
                side.width(),
                300.0,
                1.0,
            );
            gpui_support::require_bounds(cx2, "nav-more-down");
            assert!(gpui_support::bounds(cx2, "nav-more-up").is_none());
            let before = gpui_support::require_bounds(cx2, "nav-overview");
            gpui_support::click(cx2, "nav-more-down");
            let after = gpui_support::require_bounds(cx2, "nav-overview");
            assert!(
                after.top() < before.top(),
                "{side:?}: the chevron did not scroll: {before:?} -> {after:?}"
            );
            close_window(cx2);
        }
    }

    #[gpui::test]
    fn going_somewhere_scrolls_its_link_into_view(cx: &mut TestAppContext) {
        let f = Fixture::new();
        let (view, vcx) = f.open(cx, Footer::Owners, Route::Overview, 1440.0, 300.0, 1.0);
        for (page, s) in [
            ("journal", Section::Journal),
            ("overview", Section::Overview),
            ("documents", Section::Documents),
        ] {
            view.update(vcx, |app, cx| {
                app.tab_mut()
                    .unwrap()
                    .show(ledger_store::ops::ViewerTarget::Page { page: page.into() });
                cx.notify();
            });
            vcx.run_until_parked();
            vcx.update(|w, _| w.refresh());
            vcx.run_until_parked();
            let view_b = gpui_support::require_bounds(vcx, "sidebar-links");
            let r = gpui_support::require_bounds(vcx, &format!("nav-{}", section_key(s)));
            assert!(
                r.top() >= view_b.top() - px(0.5) && r.bottom() <= view_b.bottom() + px(0.5),
                "{} at {r:?} not whole in {view_b:?}",
                s.title()
            );
        }
    }

    #[gpui::test]
    fn a_tall_sidebar_is_unchanged(cx: &mut TestAppContext) {
        let f = Fixture::new();
        let (_view, vcx) = f.open(cx, Footer::Owners, Route::Overview, 1440.0, 920.0, 1.0);
        let side = gpui_support::require_bounds(vcx, "sidebar");
        assert_eq!(side.size.width, px(SIDEBAR_W));
        assert_eq!(side.bottom(), px(920.0));
        gpui_support::require_bounds(vcx, "theme-toggle");
        gpui_support::require_bounds(vcx, "scheme-picker");
        gpui_support::require_bounds(vcx, "books-menu");
        gpui_support::require_bounds(vcx, "export-menu");
        gpui_support::require_bounds(vcx, "live-status");
        for i in 0..3 {
            gpui_support::require_bounds(vcx, &format!("check-{i}"));
        }
        let mut prev_bottom = px(0.0);
        for s in Section::ALL {
            let r = gpui_support::require_bounds(vcx, &format!("nav-{}", section_key(s)));
            assert_eq!(r.size.height, px(34.0), "{s:?}");
            assert!(r.top() > prev_bottom, "{s:?}: {r:?} <= {prev_bottom:?}");
            prev_bottom = r.bottom();
        }
    }

    #[gpui::test]
    fn no_link_is_ever_under_the_footer_at_scale_1(cx: &mut TestAppContext) {
        let f = Fixture::new();
        for footer in FOOTERS {
            for side in [Pane::Sidebar, Pane::Rail] {
                let (_view, vcx) = f.open(cx, footer, Route::Projects, side.width(), 920.0, 1.0);
                for px_h in (300..=920).step_by(20) {
                    gpui_support::resize_scaled(vcx, side.width(), px_h as f32, 1.0);
                    let tag = format!("{footer:?} {side:?} {px_h}px @1");
                    assert_clear(vcx, side, px_h as f32, &tag);
                    if px_h >= 519 {
                        assert!(
                            gpui_support::bounds(vcx, "nav-more-up").is_none()
                                && gpui_support::bounds(vcx, "nav-more-down").is_none(),
                            "{tag}: the links scroll"
                        );
                    }
                }
                close_window(vcx);
            }
        }
    }
}
