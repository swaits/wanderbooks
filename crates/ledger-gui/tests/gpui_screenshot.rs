//! Offscreen control screenshots of the GPUI viewer, run by `cargo test`
//! without the libtest harness (`harness = false`): macOS creates its
//! platform and renderer only on the OS main thread, and libtest runs every
//! test on a worker thread. A failed assertion panics, so the process exits
//! non-zero. Uses synthetic demo books in a temporary directory, never real
//! user books.

#[cfg(windows)]
fn main() {
    println!("SKIPPED gpui_screenshot: GPUI 0.3 has no Windows headless renderer");
}

#[cfg(not(windows))]
fn main() {
    offscreen::headless_offscreen_fonts_and_control_screenshots();
    println!("test gpui_screenshot ... ok");
}

#[cfg(not(windows))]
mod offscreen {
    use chrono::NaiveDate;
    use gpui::prelude::*;
    use gpui::{HeadlessAppContext, px, size};
    use ledger_core::{AccountType, Currency, Money, Side};
    use ledger_gui::data::{Source, load_once};
    use ledger_gui::nav::Route;
    use ledger_gui::ui::WbApp;
    use ledger_gui::ui::theme::{self, Mode};
    use ledger_store::Store;
    use rust_decimal::Decimal;
    use std::collections::HashSet;
    use std::sync::Arc;

    const SCRIPT_NAMES: [&str; 5] = ["北京 办公室", "مكتب الرياض", "שכר דירה", "ค่าเช่า", "किराया"];

    struct ShotTarget {
        route: Route,
        mode: Mode,
        w: f32,
        h: f32,
        filename: &'static str,
        env_var: &'static str,
    }

    fn capture_and_check(
        cx: &mut HeadlessAppContext,
        books: Arc<ledger_gui::books::Books>,
        target: ShotTarget,
    ) {
        let ShotTarget {
            route,
            mode,
            w,
            h,
            filename,
            env_var,
        } = target;
        let window = cx
            .open_window(size(px(w), px(h)), |_window, cx| {
                cx.new(|cx| {
                    let mut app = WbApp::with_books(vec![books], cx);
                    if mode != Mode::Light {
                        app.set_mode(mode, cx);
                    }
                    if route != Route::Overview {
                        app.go(route, cx);
                    }
                    app
                })
            })
            .expect("open offscreen headless window");

        cx.update_window(window.into(), |_view, window, _cx| {
            window.refresh();
        })
        .expect("refresh headless window");
        cx.run_until_parked();

        let img = cx
            .capture_screenshot(window.into())
            .unwrap_or_else(|err| panic!("offscreen screenshot `{filename}` failed: {err:#}"));

        let (pw, ph) = img.dimensions();
        let (lw, lh) = (w as u32, h as u32);
        assert!(
            (pw, ph) == (lw, lh) || (pw, ph) == (lw * 2, lh * 2),
            "unexpected `{filename}` screenshot dimensions: ({pw}, {ph})"
        );
        let distinct: HashSet<[u8; 4]> = img.pixels().map(|p| p.0).collect();
        assert!(
            distinct.len() >= 10,
            "`{filename}` screenshot should contain rendered UI pixels, got {} distinct colors",
            distinct.len()
        );
        if let Ok(dir) = std::env::var(env_var) {
            let dir = std::path::Path::new(&dir);
            std::fs::create_dir_all(dir)
                .unwrap_or_else(|err| panic!("create {env_var} failed: {err}"));
            let out = dir.join(filename);
            img.save(&out)
                .unwrap_or_else(|err| panic!("save `{filename}` failed: {err}"));
        }
    }

    fn build_script_books() -> (tempfile::TempDir, Arc<ledger_gui::books::Books>) {
        let dir = tempfile::Builder::new()
            .prefix("wb-gpui-scripts-")
            .tempdir()
            .expect("tempdir");
        let data_dir = dir.path().join("books-data");
        let mut s = Store::create(&data_dir, Currency::USD).expect("create script store");
        let cash = s
            .add_account("1000", "Checking", AccountType::Asset, None, false)
            .expect("add cash account");
        for (i, name) in SCRIPT_NAMES.iter().enumerate() {
            let id = s
                .add_account(&format!("6{i}00"), name, AccountType::Expense, None, false)
                .expect("add script account");
            let day = NaiveDate::from_ymd_opt(2026, 10, 1 + i as u32).expect("valid date");
            let e = s.create_entry(day, name).expect("create entry");
            let m = Money::new(Decimal::new(10_000 * (i as i64 + 1), 2), Currency::USD);
            s.add_line(e, id, Side::Debit, m).expect("add debit");
            s.add_line(e, cash, Side::Credit, m).expect("add credit");
            s.attach_receipt(Some(e), "r.pdf", "application/pdf", b"%PDF r", None)
                .expect("attach receipt");
            s.post_entry(e).expect("post entry");
        }
        drop(s);
        let books = load_once(&Source {
            data_dir,
            today: Some(NaiveDate::from_ymd_opt(2026, 10, 20).expect("valid date")),
        })
        .expect("script books load");
        (dir, Arc::new(books))
    }

    pub fn headless_offscreen_fonts_and_control_screenshots() {
        let platform = gpui_platform::current_platform(true);
        let text_system = platform.text_system();

        let mut cx = HeadlessAppContext::with_platform(text_system, Arc::new(()), || {
            gpui_platform::current_headless_renderer()
        });

        cx.update(|app| {
            ledger_gui::ui::bind_keys(app);
            theme::install_fonts(app)
                .expect("bundled Wanderbooks fonts register on GPUI text system");
            let families = app.text_system().all_font_names();
            for family in [
                theme::UI_FONT_FAMILY,
                theme::MONO_FONT_FAMILY,
                theme::ICON_FONT_FAMILY,
                theme::EMOJI_FONT_FAMILY,
                theme::SYMBOL_FONT_FAMILY,
            ] {
                assert!(
                    families.iter().any(|name| name == family),
                    "bundled family `{family}` missing from the text system: {families:?}"
                );
            }
            for (family, _) in &ledger_import::fonts::FALLBACKS {
                assert!(
                    families.iter().any(|name| name == family),
                    "bundled fallback `{family}` missing from the text system: {families:?}"
                );
            }
        });

        let dir = tempfile::Builder::new()
            .prefix("wb-gpui-shot-")
            .tempdir()
            .expect("tempdir");
        let today = NaiveDate::from_ymd_opt(2026, 3, 18).expect("valid date");
        ledger_gui::demo::build(dir.path(), today).expect("demo books build");
        let books = Arc::new(
            load_once(&Source {
                data_dir: dir.path().join("books-data"),
                today: Some(today),
            })
            .expect("demo books load"),
        );

        capture_and_check(
            &mut cx,
            books.clone(),
            ShotTarget {
                route: Route::Overview,
                mode: Mode::Light,
                w: 360.0,
                h: 400.0,
                filename: "overview-360x400.png",
                env_var: "WB_GPUI_SCREENSHOT_DIR",
            },
        );
        capture_and_check(
            &mut cx,
            books.clone(),
            ShotTarget {
                route: Route::Overview,
                mode: Mode::Light,
                w: 1440.0,
                h: 920.0,
                filename: "overview-1440x920.png",
                env_var: "WB_GPUI_SCREENSHOT_DIR",
            },
        );
        capture_and_check(
            &mut cx,
            books,
            ShotTarget {
                route: Route::Overview,
                mode: Mode::Dark,
                w: 1440.0,
                h: 920.0,
                filename: "overview-1440x920-dark.png",
                env_var: "WB_GPUI_SCREENSHOT_DIR",
            },
        );

        let (_scripts_dir, script_books) = build_script_books();
        capture_and_check(
            &mut cx,
            script_books,
            ShotTarget {
                route: Route::Accounts,
                mode: Mode::Light,
                w: 1100.0,
                h: 640.0,
                filename: "scripts.png",
                env_var: "SHOT_DIR",
            },
        );
    }
}
