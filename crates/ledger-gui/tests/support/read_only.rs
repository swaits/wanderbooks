//! Shared by the single-window and multi-tab read-only sweeps.
use gpui::{Entity, VisualTestContext};
use ledger_gui::ui::WbApp;
use std::time::{Duration, Instant};

/// Take what the threads have sent until `done` holds (they are real
/// threads; GPUI's test scheduler takes no wake from them).
pub fn pump_until(
    view: &Entity<WbApp>,
    cx: &mut VisualTestContext,
    what: &str,
    done: impl Fn(&WbApp) -> bool,
) {
    // A hang guard only: a debug build takes a minute over every
    // thumbnail on a loaded machine.
    let deadline = Instant::now() + Duration::from_secs(300);
    loop {
        view.update(cx, |app, cx| app.pump(cx));
        cx.run_until_parked();
        let (ok, error) = view.read_with(cx, |app, _| {
            (done(app), app.tab().and_then(|t| t.error.clone()))
        });
        assert_eq!(error, None, "{what}");
        if ok {
            return;
        }
        assert!(Instant::now() < deadline, "{what}: never happened");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// INVARIANT: wait for every requested preview and thumbnail. A timeout
/// fails the sweep, never allowing a partial render to count as read-only.
pub fn settle(view: &Entity<WbApp>, cx: &mut VisualTestContext) {
    pump_until(view, cx, "renders", |app| {
        !app.tab().unwrap().pages.receipts.busy()
    });
}
