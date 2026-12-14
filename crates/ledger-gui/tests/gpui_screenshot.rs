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
    use ledger_gui::data::{Source, load_once};
    use ledger_gui::ui::WbApp;
    use ledger_gui::ui::theme::{self, Mode};
    use std::collections::HashSet;
    use std::sync::Arc;

    fn capture_and_check(
        cx: &mut HeadlessAppContext,
        books: Arc<ledger_gui::books::Books>,
        mode: Mode,
        w: f32,
        h: f32,
        filename: &str,
    ) {
        let window = cx
            .open_window(size(px(w), px(h)), |_window, cx| {
                cx.new(|cx| {
                    let mut app = WbApp::with_books(vec![books], cx);
                    if mode != Mode::Light {
                        app.set_mode(mode, cx);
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
        if let Ok(dir) = std::env::var("WB_GPUI_SCREENSHOT_DIR") {
            let dir = std::path::Path::new(&dir);
            std::fs::create_dir_all(dir).expect("create WB_GPUI_SCREENSHOT_DIR");
            let out = dir.join(filename);
            img.save(&out)
                .unwrap_or_else(|err| panic!("save `{filename}` failed: {err}"));
        }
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
            ] {
                assert!(
                    families.iter().any(|name| name == family),
                    "bundled family `{family}` missing from the text system: {families:?}"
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
            Mode::Light,
            360.0,
            400.0,
            "overview-360x400.png",
        );
        capture_and_check(
            &mut cx,
            books.clone(),
            Mode::Light,
            1440.0,
            920.0,
            "overview-1440x920.png",
        );
        capture_and_check(
            &mut cx,
            books,
            Mode::Dark,
            1440.0,
            920.0,
            "overview-1440x920-dark.png",
        );
    }
}
