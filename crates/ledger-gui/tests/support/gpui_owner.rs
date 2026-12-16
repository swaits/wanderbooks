//! Shared headless GPUI helpers for owner, server, assistant, and
//! onboarding integration tests.
//!
//! Uses only temporary directories and synthetic/demo books (never live user
//! books or user preference files).

#![allow(dead_code)]

use gpui::{Entity, Pixels, Size, TestAppContext, VisualTestContext};
use ledger_gui::owner::Owner;
use ledger_gui::ui::app::guard_close;
use ledger_gui::ui::lifecycle::Kept;
use ledger_gui::ui::{Launch, WbApp, bind_keys};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Open [`WbApp`] from `launch` with `owner` and `kept` preferences at `win_size`.
pub fn open_kept(
    cx: &mut TestAppContext,
    launch: Launch,
    owner: Option<Arc<dyn Owner>>,
    kept: Kept,
    win_size: Size<Pixels>,
) -> (Entity<WbApp>, &mut VisualTestContext) {
    cx.update(bind_keys);
    let (view, cx) =
        cx.add_window_view(move |_, cx| WbApp::new_kept(launch, owner, Arc::new(|| {}), kept, cx));
    cx.update(|window, cx| {
        guard_close(&view, window, cx);
        let focus = view.read(cx).focus_handle_ref().clone();
        window.focus(&focus, cx);
    });
    cx.simulate_resize(win_size);
    cx.run_until_parked();
    (view, cx)
}

/// Open [`WbApp`] from `launch` with `owner` and default in-memory preferences.
pub fn open_launch(
    cx: &mut TestAppContext,
    launch: Launch,
    owner: Option<Arc<dyn Owner>>,
    win_size: Size<Pixels>,
) -> (Entity<WbApp>, &mut VisualTestContext) {
    open_kept(cx, launch, owner, Kept::default(), win_size)
}

/// Pump background loader/owner/server updates until `ok` holds or fail after 30s.
pub fn pump_until(
    view: &Entity<WbApp>,
    cx: &mut VisualTestContext,
    what: &str,
    mut ok: impl FnMut(&WbApp) -> bool,
) {
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        view.update(cx, |app, cx| app.pump(cx));
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        if view.read_with(cx, |app, _| ok(app)) {
            return;
        }
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Drive assistant connection polling and pump updates until `ok` holds.
pub fn drive_until(
    view: &Entity<WbApp>,
    cx: &mut VisualTestContext,
    what: &str,
    mut ok: impl FnMut(&WbApp) -> bool,
) {
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        cx.executor().advance_clock(Duration::from_millis(600));
        view.update(cx, |app, cx| {
            app.pump(cx);
            let _ = app.drive_connections(false, cx);
        });
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        if view.read_with(cx, |app, _| ok(app)) {
            return;
        }
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Force a fresh roster read from the server and wait for it to reach the window.
pub fn refresh_connections(
    view: &Entity<WbApp>,
    cx: &mut VisualTestContext,
    now: Option<chrono::DateTime<chrono::Utc>>,
) {
    // Finish any in-flight poll first so `drive_connections(true)`
    // always starts a request against the caller's latest roster.
    pump_until(view, cx, "prior connections poll idle", |app| {
        !app.connections().is_asking()
    });
    view.update(cx, |app, cx| {
        if let Some(t) = now {
            app.set_now(t);
        }
        let _ = app.drive_connections(true, cx);
    });
    // The worker can finish between pump_until's draw and its idle check.
    // Our test window has a no-op wake, so paint *after* seeing the answer.
    wait_until("connections settled", || {
        view.read_with(cx, |app, _| !app.connections().is_asking())
    });
    view.update(cx, |app, cx| app.pump(cx));
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
}

/// Wait until every open tab has loaded its books.
pub fn wait_books(view: &Entity<WbApp>, cx: &mut VisualTestContext) {
    pump_until(view, cx, "the books load", |app| {
        !app.tabs().is_empty() && app.tabs().iter().all(|t| t.books.is_some())
    });
}

/// Wait until a background thread condition `ok` holds.
pub fn wait_until(what: &str, mut ok: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(30);
    while !ok() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Read the text currently on GPUI's test clipboard.
pub fn clipboard_text(cx: &mut VisualTestContext) -> Option<String> {
    cx.read_from_clipboard().and_then(|c| c.text())
}
