//! Offscreen GPUI screenshots of a fresh company, with and without the
//! practice guide (`harness = false` so GPUI's platform and real text system
//! initialize on the OS main thread). Never opens a window on the screen.
//!
//! Set `SHOT_DIR` to where the PNGs go; without it this exits at once.
//! `SHOT_WIDTH` (default 360) and `SHOT_DARK` pick the size and scheme. The
//! books are a fresh synthetic company in a temporary folder.

fn main() {
    let Some(out) = std::env::var("SHOT_DIR").ok().filter(|s| !s.is_empty()) else {
        println!("practice_shots skipped (SHOT_DIR unset)");
        return;
    };
    #[cfg(windows)]
    {
        let _ = out;
        panic!("practice_shots: GPUI 0.3 has no Windows headless renderer");
    }
    #[cfg(not(windows))]
    {
        offscreen::run(std::path::PathBuf::from(out));
        println!("test practice_shots ... ok");
    }
}

#[cfg(not(windows))]
mod offscreen {
    use gpui::prelude::*;
    use gpui::{AnyWindowHandle, Entity, HeadlessAppContext, px, size};
    use ledger_gui::Start;
    use ledger_gui::data::Source;
    use ledger_gui::ui::theme::{self, Mode};
    use ledger_gui::ui::{Launch, WbApp};
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    fn pump_until(
        cx: &mut HeadlessAppContext,
        view: &Entity<WbApp>,
        window: AnyWindowHandle,
        done: impl Fn(&WbApp) -> bool,
    ) {
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            cx.update_entity(view, |app, cx| app.pump(cx));
            cx.update_window(window, |_, window, _| window.refresh())
                .expect("refresh headless window");
            cx.run_until_parked();
            if cx.read_entity(view, |app, _| done(app)) {
                return;
            }
            assert!(Instant::now() < deadline, "never loaded");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn shot(
        cx: &mut HeadlessAppContext,
        dir: &std::path::Path,
        name: &str,
        practice: bool,
        dark: bool,
        width: f32,
        out: &std::path::Path,
    ) {
        let source = Source {
            data_dir: dir.to_path_buf(),
            today: chrono::NaiveDate::from_ymd_opt(2026, 3, 18),
        };
        let mut handle: Option<Entity<WbApp>> = None;
        let window = cx
            .open_window(size(px(width), px(1500.0)), |_w, cx| {
                let v = cx.new(|cx| {
                    WbApp::new_with(
                        Launch::Start(Start::Only(source.clone())),
                        None,
                        Arc::new(|| {}),
                        cx,
                    )
                });
                handle = Some(v.clone());
                v
            })
            .expect("open offscreen headless window");
        let view = handle.expect("root entity");
        pump_until(cx, &view, window.into(), |a| {
            a.tab().is_some_and(|t| t.books.is_some())
        });
        cx.update_entity(&view, |app, cx| {
            if practice {
                app.mark_practice(
                    dir,
                    ledger_store::Snapshot::load(dir)
                        .unwrap()
                        .books_id()
                        .unwrap(),
                );
            }
            app.set_mode(if dark { Mode::Dark } else { Mode::Light }, cx);
        });
        cx.run_until_parked();
        let img = cx
            .capture_screenshot(window.into())
            .unwrap_or_else(|e| panic!("offscreen screenshot `{name}` failed: {e:#}"));
        img.save(out.join(format!("{name}.png")))
            .unwrap_or_else(|e| panic!("save `{name}.png` failed: {e}"));
        cx.update_window(window.into(), |_, window, _| window.remove_window())
            .expect("close offscreen window");
        cx.run_until_parked();
    }

    pub fn run(out: PathBuf) {
        let width: f32 = std::env::var("SHOT_WIDTH")
            .ok()
            .and_then(|w| w.parse().ok())
            .unwrap_or(360.0);
        let dark = std::env::var("SHOT_DARK").is_ok();
        std::fs::create_dir_all(&out).expect("create SHOT_DIR");
        let tmp = tempfile::Builder::new()
            .prefix("ledger-gui-practice-shots-")
            .tempdir()
            .expect("tempdir");
        std::fs::write(tmp.path().join(ledger_store::root::MARKER_FILE), b"").unwrap();
        let dir = tmp.path().join("books").join("practice-20260318");
        std::fs::create_dir_all(&dir).unwrap();
        drop(ledger_store::Store::create(&dir, ledger_core::Currency::USD).unwrap());
        let platform = gpui_platform::current_platform(true);
        let text_system = platform.text_system();
        let mut cx = HeadlessAppContext::with_platform(text_system, Arc::new(()), || {
            gpui_platform::current_headless_renderer()
        });
        cx.update(|app| {
            ledger_gui::ui::bind_keys(app);
            theme::install_fonts(app).expect("bundled fonts register");
        });
        let suffix = format!("{}-{}", width as u32, if dark { "dark" } else { "light" });
        shot(
            &mut cx,
            &dir,
            &format!("fresh-control-{suffix}"),
            false,
            dark,
            width,
            &out,
        );
        shot(
            &mut cx,
            &dir,
            &format!("fresh-practice-{suffix}"),
            true,
            dark,
            width,
            &out,
        );
    }
}
