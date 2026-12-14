//! Page-level helpers over `support/gpui.rs`: open a route, and read what
//! the painted page says through GPUI's accessibility tree. Every test
//! target that uses it declares `mod gpui_support;` first.

#![allow(dead_code)]

use super::gpui_support as g;
use gpui::{Entity, TestAppContext, VisualTestContext, px, size};
use ledger_gui::books::Books;
use ledger_gui::nav::Route;
use ledger_gui::ui::WbApp;
use std::sync::Arc;

/// The real window over `books` on `route`, `w` by `h`.
pub fn open(
    cx: &mut TestAppContext,
    books: Books,
    route: Route,
    w: f32,
    h: f32,
) -> (Entity<WbApp>, &mut VisualTestContext) {
    g::open_route(cx, Arc::new(books), route, size(px(w), px(h)))
}

pub fn go(view: &Entity<WbApp>, cx: &mut VisualTestContext, route: Route) {
    view.update(cx, |app, cx| app.go(route, cx));
    cx.run_until_parked();
}

/// Every string the page tells an assistive reader: labels, values and
/// descriptions, one per entry.
pub fn said(cx: &mut VisualTestContext) -> Vec<String> {
    g::a11y_tree(cx)
        .nodes
        .into_iter()
        .flat_map(|n| [n.label, n.value, n.description])
        .flatten()
        .collect()
}

/// Whether anything said contains `needle`.
pub fn shows(cx: &mut VisualTestContext, needle: &str) -> bool {
    said(cx).iter().any(|s| s.contains(needle))
}

#[track_caller]
pub fn assert_shows(cx: &mut VisualTestContext, needle: &str) {
    let all = said(cx);
    assert!(
        all.iter().any(|s| s.contains(needle)),
        "not shown: {needle:?} in {all:#?}"
    );
}

#[track_caller]
pub fn assert_hides(cx: &mut VisualTestContext, needle: &str) {
    let all = said(cx);
    assert!(
        !all.iter().any(|s| s.contains(needle)),
        "shown: {needle:?} in {all:#?}"
    );
}

/// The debug selector of the first node whose label satisfies `pick` and
/// that was made by an element with an id (tables name their rows
/// `{id}-row-{i}`).
fn selector(cx: &mut VisualTestContext, pick: impl Fn(&str) -> bool) -> Option<String> {
    let tree = g::a11y_tree(cx);
    let ids: Vec<String> = tree
        .nodes
        .iter()
        .filter(|n| n.label.as_deref().is_some_and(&pick))
        .filter_map(|n| n.element_id.clone())
        .collect();
    ids.into_iter().find_map(|id| {
        let row = id
            .rsplit_once('-')
            .map(|(table, i)| format!("{table}-row-{i}"));
        [Some(id), row]
            .into_iter()
            .flatten()
            .find(|s| g::bounds(cx, s).is_some())
    })
}

/// Click the thing labelled exactly `label`.
#[track_caller]
pub fn click_label(cx: &mut VisualTestContext, label: &str) {
    let s = selector(cx, |l| l == label)
        .unwrap_or_else(|| panic!("nothing to click labelled {label:?}: {:#?}", said(cx)));
    g::click(cx, &s);
}

/// Click the first thing whose label contains `needle`.
#[track_caller]
pub fn click_containing(cx: &mut VisualTestContext, needle: &str) {
    let s = selector(cx, |l| l.contains(needle))
        .unwrap_or_else(|| panic!("nothing to click with {needle:?}: {:#?}", said(cx)));
    g::click(cx, &s);
}

/// Take what the render threads sent until `done` holds.
pub fn pump_until(view: &Entity<WbApp>, cx: &mut VisualTestContext, done: impl Fn(&WbApp) -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
    loop {
        view.update(cx, |app, cx| app.pump(cx));
        cx.run_until_parked();
        if view.read_with(cx, |app, _| done(app)) {
            return;
        }
        assert!(std::time::Instant::now() < deadline, "renders never ended");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// Every render asked for has been answered.
pub fn settle(view: &Entity<WbApp>, cx: &mut VisualTestContext) {
    pump_until(view, cx, |app| !app.tab().unwrap().pages.receipts.busy());
}
