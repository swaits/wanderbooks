//! Color schemes (`schemes.rs`, `ui/scheme_menu.rs`): chosen from the menu in
//! the sidebar's corner, narrowed by the light/dark filter, kept with the
//! viewer's preferences.
//!
//! Pure scheme-catalog checks (`families_are_listed_alphabetically`) run by
//! default; GPUI menu interaction and live hover-preview checks run under
//! `gpui-tests` (`tests/gpui_shell.rs` also checks dark-mode scheme switching).

#[cfg(feature = "gpui-tests")]
#[path = "support/gpui.rs"]
mod gpui_support;

#[cfg(feature = "gpui-tests")]
mod gpui_tests {
    use super::gpui_support;
    use gpui::{Modifiers, TestAppContext, VisualTestContext, point, px, size};
    use ledger_gui::app::Start;
    use ledger_gui::data::Source;
    use ledger_gui::ui::lifecycle::Kept;
    use ledger_gui::ui::scheme_menu::{OWN, SchemeFilter, families, own, palette_of};
    use ledger_gui::ui::theme::Mode;
    use ledger_gui::ui::{Launch, WbApp, bind_keys};
    use std::sync::Arc;
    use std::time::Duration;

    /// The families in the menu, alphabetically (owner, 2026-10-19).
    const FAMILIES: [&str; 21] = [
        "Ayu",
        "Catppuccin",
        "Cyberdream",
        "Dracula",
        "Everforest",
        "GitHub",
        "Gruvbox",
        "Kanagawa",
        "Material",
        "Melange",
        "Monokai Pro",
        "Night Owl",
        "Nightfox",
        "Nord",
        "One Dark",
        "Oxocarbon",
        "Rosé Pine",
        "Solarized",
        "Sonokai",
        "Tokyo Night",
        "Wanderbooks",
    ];

    #[test]
    fn families_are_listed_alphabetically() {
        let fams: Vec<&str> = families(SchemeFilter::All)
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        assert_eq!(fams, FAMILIES);
        assert!(
            families(SchemeFilter::Dark)
                .into_iter()
                .flat_map(|(_, vs)| vs)
                .all(|s| s.dark)
        );
        assert!(
            families(SchemeFilter::Light)
                .into_iter()
                .flat_map(|(_, vs)| vs)
                .all(|s| !s.dark)
        );
        assert_eq!(OWN, "Wanderbooks");
        assert!(!own(false).dark);
        assert!(own(true).dark);
    }

    fn open_kept(
        cx: &mut TestAppContext,
    ) -> (
        tempfile::TempDir,
        gpui::Entity<WbApp>,
        &mut VisualTestContext,
    ) {
        let dir = tempfile::Builder::new()
            .prefix("wb-gpui-schemes-")
            .tempdir()
            .expect("tempdir");
        ledger_gui::demo::build(dir.path(), gpui_support::today()).expect("demo books build");
        let source = Source {
            data_dir: dir.path().join("books-data"),
            today: Some(gpui_support::today()),
        };
        cx.update(bind_keys);
        let launch = Launch::Start(Start::Only(source));
        let (view, vcx) = cx.add_window_view(move |window, cx| {
            let app = WbApp::new_kept(launch, None, Arc::new(|| {}), Kept::default(), cx);
            window.focus(app.focus_handle_ref(), cx);
            app
        });
        vcx.simulate_resize(size(px(1440.0), px(920.0)));
        for _ in 0..400 {
            view.update(vcx, |app, cx| app.pump(cx));
            vcx.run_until_parked();
            if view.read_with(vcx, |app, _| app.tab().is_some_and(|t| t.books.is_some())) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(view.read_with(vcx, |app, _| app.tab().is_some_and(|t| t.books.is_some())));
        (dir, view, vcx)
    }

    #[gpui::test]
    fn a_scheme_is_chosen_from_the_menu_and_kept(cx: &mut TestAppContext) {
        let (_dir, view, cx) = open_kept(cx);
        assert_eq!(
            view.read_with(cx, |v, _| v.nav_ui().schemes().scheme_key()),
            "Wanderbooks/Light"
        );

        // The button names the scheme in force; it opens the menu.
        let tree = gpui_support::a11y_tree(cx);
        assert!(
            tree.by_element_id("scheme-picker")
                .and_then(|n| n.label.as_deref())
                .is_some_and(|l| l.contains("Wanderbooks Light"))
        );
        gpui_support::click(cx, "scheme-picker");
        assert!(gpui_support::bounds(cx, "scheme-menu").is_some());

        // Narrowed to dark schemes: a light variant isn't offered.
        gpui_support::click(cx, "scheme-filter-dark");
        let dark_fams = families(SchemeFilter::Dark);
        let (cat_fi, (_, cat_vars)) = dark_fams
            .iter()
            .enumerate()
            .find(|(_, (f, _))| *f == "Catppuccin")
            .expect("Catppuccin in dark schemes");
        let mocha_vi = cat_vars
            .iter()
            .position(|v| v.name == "Mocha")
            .expect("Catppuccin Mocha");
        let mocha = cat_vars[mocha_vi];
        gpui_support::click(cx, &format!("scheme-family-{cat_fi}"));
        let tree = gpui_support::a11y_tree(cx);
        assert!(
            !tree.has_label("Latte") && !tree.has_label("Catppuccin Latte"),
            "a light variant offered: {:?}",
            tree.all_labels()
        );

        gpui_support::click(cx, &format!("scheme-{cat_fi}-{mocha_vi}"));
        assert_eq!(
            view.read_with(cx, |v, _| v.nav_ui().schemes().scheme_key()),
            "Catppuccin/Mocha"
        );
        // Worn: Mocha's own page color, and dark.
        assert_eq!(view.read_with(cx, |v, _| v.mode()), Mode::Dark);
        assert_eq!(
            view.read_with(cx, |v, _| v.palette().bg),
            palette_of(mocha).bg
        );

        // Kept with the viewer's preferences, the filter too.
        view.update(cx, |v, cx| v.save(cx));
        assert_eq!(
            view.read_with(cx, |v, _| v.kept().get("scheme")).as_deref(),
            Some("Catppuccin/Mocha")
        );
        assert_eq!(
            view.read_with(cx, |v, _| v.kept().get("scheme_filter"))
                .as_deref(),
            Some("Dark")
        );

        // Opened again: the picker names Catppuccin Mocha, and expanding
        // Catppuccin shows Mocha selected and Macchiato unselected.
        let tree = gpui_support::a11y_tree(cx);
        assert!(
            tree.by_element_id("scheme-picker")
                .and_then(|n| n.label.as_deref())
                .is_some_and(|l| l.contains("Catppuccin Mocha"))
        );
        gpui_support::click(cx, "scheme-picker");
        gpui_support::click(cx, &format!("scheme-family-{cat_fi}"));
        let tree = gpui_support::a11y_tree(cx);
        let macchiato_vi = cat_vars
            .iter()
            .position(|v| v.name == "Macchiato")
            .expect("Catppuccin Macchiato");
        assert_eq!(
            tree.by_element_id(&format!("scheme-{cat_fi}-{mocha_vi}"))
                .and_then(|n| n.selected),
            Some(true)
        );
        assert_eq!(
            tree.by_element_id(&format!("scheme-{cat_fi}-{macchiato_vi}"))
                .and_then(|n| n.selected),
            Some(false)
        );
    }

    #[gpui::test]
    fn every_family_is_on_screen_in_order_and_a_whole_row_chooses(cx: &mut TestAppContext) {
        let (_dir, books) = gpui_support::demo_books();
        let fams = families(SchemeFilter::All);
        assert_eq!(fams.len(), FAMILIES.len());
        let ayu_fi = fams
            .iter()
            .position(|(f, _)| *f == "Ayu")
            .expect("Ayu family");
        let mirage_vi = fams[ayu_fi]
            .1
            .iter()
            .position(|v| v.name == "Mirage")
            .expect("Ayu Mirage");

        for (w, h_) in [(1440.0, 920.0), (1000.0, 480.0)] {
            let (view, vcx) = gpui_support::open_app(cx, books.clone(), size(px(w), px(h_)));
            gpui_support::click(vcx, "scheme-picker");
            let menu = gpui_support::require_bounds(vcx, "scheme-menu");
            assert!(
                menu.top() >= px(0.0)
                    && menu.bottom() <= px(h_ + 0.5)
                    && menu.right() <= px(w + 0.5),
                "{w}x{h_}: scheme-menu {menu:?} must fit viewport"
            );

            let tree = gpui_support::a11y_tree(vcx);
            let mut last_top = None;
            for (fi, &family) in FAMILIES.iter().enumerate() {
                let sel = format!("scheme-family-{fi}");
                let node = tree
                    .by_element_id(&sel)
                    .unwrap_or_else(|| panic!("{w}x{h_}: missing {sel} ({family})"));
                assert_eq!(node.label.as_deref(), Some(family));
                let r = gpui_support::require_bounds(vcx, &sel);
                if w == 1440.0 && h_ == 920.0 {
                    assert!(
                        r.top() >= px(0.0)
                            && r.bottom() <= px(h_ + 0.5)
                            && r.left() >= px(0.0)
                            && r.right() <= px(w + 0.5),
                        "{w}x{h_}: {family} at {r:?} is off screen"
                    );
                }
                if let Some(prev) = last_top {
                    assert!(
                        r.top() > prev,
                        "{w}x{h_}: {family} at {:?} comes before {prev:?}",
                        r.top()
                    );
                }
                last_top = Some(r.top());
            }

            // Expand Ayu; click Mirage's swatch on the left of its row, not its name.
            gpui_support::click(vcx, &format!("scheme-family-{ayu_fi}"));
            let row = gpui_support::require_bounds(vcx, &format!("scheme-{ayu_fi}-{mirage_vi}"));
            assert!(
                row.size.width >= px(180.0),
                "{w}x{h_}: the row is the button: {row:?}"
            );
            let on_colors = point(row.left() + px(20.0), row.center().y);
            vcx.simulate_click(on_colors, Modifiers::none());
            vcx.run_until_parked();
            assert_eq!(
                view.read_with(vcx, |v, _| v.nav_ui().schemes().scheme_key()),
                "Ayu/Mirage",
                "{w}x{h_}"
            );
            vcx.update(|win, _| win.remove_window());
            cx.run_until_parked();
        }
    }

    #[gpui::test]
    fn a_hovered_scheme_is_shown_live_and_only_a_click_keeps_it(cx: &mut TestAppContext) {
        let (_dir, view, cx) = open_kept(cx);
        let light = view.read_with(cx, |v, _| v.palette().bg);
        let fams = families(SchemeFilter::All);
        let ayu_fi = fams
            .iter()
            .position(|(f, _)| *f == "Ayu")
            .expect("Ayu family");
        let mirage_vi = fams[ayu_fi]
            .1
            .iter()
            .position(|v| v.name == "Mirage")
            .expect("Ayu Mirage");
        let dark_vi = fams[ayu_fi]
            .1
            .iter()
            .position(|v| v.name == "Dark")
            .expect("Ayu Dark");
        let mirage_sel = format!("scheme-{ayu_fi}-{mirage_vi}");
        let dark_sel = format!("scheme-{ayu_fi}-{dark_vi}");

        gpui_support::click(cx, "scheme-picker");
        gpui_support::click(cx, &format!("scheme-family-{ayu_fi}"));

        let rest_on = |cx: &mut VisualTestContext, sel: &str| {
            let r = gpui_support::require_bounds(cx, sel);
            cx.simulate_mouse_move(
                point(r.left() + px(20.0), r.center().y),
                None,
                Modifiers::none(),
            );
        };

        rest_on(cx, &mirage_sel);
        cx.executor().advance_clock(Duration::from_millis(20));
        cx.run_until_parked();
        assert_eq!(
            view.read_with(cx, |v, _| v.nav_ui().schemes().shown_scheme_key()),
            "Wanderbooks/Light",
            "not before 50 ms"
        );
        cx.executor().advance_clock(Duration::from_millis(50));
        cx.run_until_parked();
        assert_eq!(
            view.read_with(cx, |v, _| v.nav_ui().schemes().shown_scheme_key()),
            "Ayu/Mirage"
        );
        assert_eq!(
            view.read_with(cx, |v, _| v.nav_ui().schemes().scheme_key()),
            "Wanderbooks/Light",
            "only shown, not chosen"
        );
        let mirage = view.read_with(cx, |v, _| v.palette().bg);
        assert_ne!(mirage, light);

        // On to the next one hovered.
        rest_on(cx, &dark_sel);
        cx.executor().advance_clock(Duration::from_millis(60));
        cx.run_until_parked();
        assert_eq!(
            view.read_with(cx, |v, _| v.nav_ui().schemes().shown_scheme_key()),
            "Ayu/Dark"
        );

        // Off every scheme row: back to the one in force.
        let filter = gpui_support::require_bounds(cx, "scheme-filter-all");
        cx.simulate_mouse_move(filter.center(), None, Modifiers::none());
        cx.executor().advance_clock(Duration::from_millis(60));
        cx.run_until_parked();
        assert_eq!(
            view.read_with(cx, |v, _| v.nav_ui().schemes().shown_scheme_key()),
            "Wanderbooks/Light"
        );
        assert_eq!(view.read_with(cx, |v, _| v.palette().bg), light);

        // Closed while one is shown: the one in force, at once; nothing kept.
        rest_on(cx, &mirage_sel);
        cx.executor().advance_clock(Duration::from_millis(60));
        cx.run_until_parked();
        assert_eq!(
            view.read_with(cx, |v, _| v.nav_ui().schemes().shown_scheme_key()),
            "Ayu/Mirage"
        );
        gpui_support::keystrokes(cx, "escape");
        assert!(gpui_support::bounds(cx, "scheme-menu").is_none());
        assert_eq!(
            view.read_with(cx, |v, _| v.nav_ui().schemes().shown_scheme_key()),
            "Wanderbooks/Light"
        );
        assert_eq!(
            view.read_with(cx, |v, _| v.nav_ui().schemes().scheme_key()),
            "Wanderbooks/Light"
        );
        assert_eq!(view.read_with(cx, |v, _| v.palette().bg), light);
        view.update(cx, |v, cx| v.save(cx));
        assert_eq!(
            view.read_with(cx, |v, _| v.kept().get("scheme")).as_deref(),
            Some("Wanderbooks/Light"),
            "a preview is never kept"
        );

        // A click keeps it.
        gpui_support::click(cx, "scheme-picker");
        gpui_support::click(cx, &format!("scheme-family-{ayu_fi}"));
        rest_on(cx, &mirage_sel);
        cx.executor().advance_clock(Duration::from_millis(60));
        cx.run_until_parked();
        gpui_support::click(cx, &mirage_sel);
        assert_eq!(
            view.read_with(cx, |v, _| v.nav_ui().schemes().scheme_key()),
            "Ayu/Mirage"
        );
        assert_eq!(
            view.read_with(cx, |v, _| v.nav_ui().schemes().shown_scheme_key()),
            "Ayu/Mirage"
        );
        assert_eq!(view.read_with(cx, |v, _| v.palette().bg), mirage);
        assert_eq!(own(false).key(), "Wanderbooks/Light");
    }
}
