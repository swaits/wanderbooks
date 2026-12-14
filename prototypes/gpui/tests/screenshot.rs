//! Offscreen control screenshots, run by `cargo test` without the libtest
//! harness (`harness = false`): macOS creates its platform and renderer only
//! on the OS main thread, and libtest runs every test on a worker thread.
//! A failed assertion panics, so the process exits non-zero.

#[cfg(windows)]
fn main() {
    println!("SKIPPED screenshot: GPUI 0.3 has no Windows headless renderer");
}

#[cfg(not(windows))]
fn main() {
    offscreen::headless_offscreen_fonts_and_phone_width_screenshot();
    println!("test screenshot ... ok");
}

#[cfg(not(windows))]
mod offscreen {
    use gpui::prelude::*;
    use gpui::{HeadlessAppContext, px, size};
    use std::collections::HashSet;
    use std::sync::Arc;
    use wanderbooks_gpui_prototype::demo::{build_demo_books, default_today};
    use wanderbooks_gpui_prototype::model::OverviewModel;
    use wanderbooks_gpui_prototype::overview::OverviewApp;
    use wanderbooks_gpui_prototype::theme;

    pub fn headless_offscreen_fonts_and_phone_width_screenshot() {
        let platform = gpui_platform::current_platform(true);
        let text_system = platform.text_system();

        let mut cx = HeadlessAppContext::with_platform(text_system, Arc::new(()), || {
            gpui_platform::current_headless_renderer()
        });

        // Verify existing bundled InterTab + Hack fonts register cleanly on the platform's real text system.
        cx.update(|app| {
            theme::install_fonts(app)
                .expect("bundled Wanderbooks fonts register on GPUI text system");
            // A platform built without its text feature falls back to a no-op text
            // system: fonts "register", nothing is listed and no glyph is drawn.
            let families = app.text_system().all_font_names();
            for family in [theme::UI_FONT_FAMILY, theme::MONO_FONT_FAMILY] {
                assert!(
                    families.iter().any(|name| name == family),
                    "bundled family `{family}` missing from the text system"
                );
            }
        });

        // Render 360x400 phone-width control frame completely offscreen via the platform's HeadlessRenderer (Metal, or WGPU on Linux).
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
                panic!("offscreen headless screenshot failed: {err:#}");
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
}
