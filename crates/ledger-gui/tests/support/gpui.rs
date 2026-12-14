//! Reusable headless GPUI test support for `ledger-gui` integration tests.
//!
//! Uses only synthetic/demo books built in temporary directories (never live
//! user books). Include via `#[path = "support/gpui.rs"] mod gpui;` in any
//! `tests/gpui_*.rs` target guarded by `required-features = ["gpui-tests"]`.

#![allow(dead_code)]

use chrono::NaiveDate;
use gpui::{
    Bounds, Entity, Modifiers, MouseButton, NavigationDirection, Pixels, Size, TestAppContext,
    VisualTestContext, px, size,
};
use ledger_core::Currency;
use ledger_gui::books::Books;
use ledger_gui::data::{Source, load_once};
use ledger_gui::nav::Route;
use ledger_gui::ui::{WbApp, bind_keys};
use ledger_store::Store;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

/// Deterministic "today" for demo-book GPUI tests (matches `ui::tests`).
pub fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 3, 18).expect("valid fixed test date")
}

/// Build the demo company into `dir` and return its read-only [`Source`].
pub fn demo_source(dir: &Path) -> Source {
    ledger_gui::demo::build(dir, today()).expect("demo books build");
    Source {
        data_dir: dir.join("books-data"),
        today: Some(today()),
    }
}

/// Build and load the demo company in a `TempDir` removed when dropped.
pub fn demo_books() -> (tempfile::TempDir, Arc<Books>) {
    let dir = tempfile::Builder::new()
        .prefix("wb-gpui-demo-")
        .tempdir()
        .expect("tempdir");
    let books = load_once(&demo_source(dir.path())).expect("demo books load");
    (dir, Arc::new(books))
}

/// Build custom synthetic books via [`Store`] in a `TempDir` and load them.
pub fn store_books(
    tag: &str,
    today: NaiveDate,
    build: impl FnOnce(&mut Store),
) -> (tempfile::TempDir, Arc<Books>) {
    let dir = tempfile::Builder::new()
        .prefix(&format!("wb-gpui-{tag}-"))
        .tempdir()
        .expect("tempdir");
    let data_dir = dir.path().join("books-data");
    let mut store = Store::create(&data_dir, Currency::USD).expect("create test store");
    build(&mut store);
    drop(store);
    let books = load_once(&Source {
        data_dir,
        today: Some(today),
    })
    .expect("load test store books");
    (dir, Arc::new(books))
}

/// Intern a dynamic debug selector once so `VisualTestContext::debug_bounds`
/// can look it up without leaking memory on repeated calls.
pub fn intern_selector(selector: &str) -> &'static str {
    static POOL: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let mut pool = POOL
        .get_or_init(|| Mutex::new(HashSet::new()))
        .lock()
        .expect("selector pool lock");
    if let Some(&existing) = pool.get(selector) {
        return existing;
    }
    let leaked: &'static str = Box::leak(selector.to_owned().into_boxed_str());
    pool.insert(leaked);
    leaked
}

/// Open [`WbApp`] over `books` at `win_size`, bind text-input keys, focus the
/// root view, and settle the first frame.
pub fn open_app(
    cx: &mut TestAppContext,
    books: Arc<Books>,
    win_size: Size<Pixels>,
) -> (Entity<WbApp>, &mut VisualTestContext) {
    open_tabs(cx, vec![books], win_size)
}

/// Open [`WbApp`] with multiple open company tabs at `win_size`.
pub fn open_tabs(
    cx: &mut TestAppContext,
    books: Vec<Arc<Books>>,
    win_size: Size<Pixels>,
) -> (Entity<WbApp>, &mut VisualTestContext) {
    cx.update(bind_keys);
    let (view, cx) = cx.add_window_view(|window, cx| {
        let app = WbApp::with_books(books, cx);
        window.focus(app.focus_handle_ref(), cx);
        app
    });
    cx.simulate_resize(win_size);
    cx.run_until_parked();
    (view, cx)
}

/// Open [`WbApp`] directly on `target` route at `win_size`.
pub fn open_route(
    cx: &mut TestAppContext,
    books: Arc<Books>,
    target: Route,
    win_size: Size<Pixels>,
) -> (Entity<WbApp>, &mut VisualTestContext) {
    let (view, cx) = open_app(cx, books, win_size);
    if target != Route::Overview {
        view.update(cx, |app, cx| app.go(target, cx));
        cx.run_until_parked();
    }
    (view, cx)
}

/// Navigate to `target` in the front tab and wait for GPUI to settle.
pub fn go(view: &Entity<WbApp>, cx: &mut VisualTestContext, target: Route) {
    view.update(cx, |app, cx| app.go(target, cx));
    cx.run_until_parked();
}

/// Resize the headless window and wait for layout to settle.
pub fn resize(cx: &mut VisualTestContext, width: f32, height: f32) {
    cx.simulate_resize(size(px(width), px(height)));
    cx.run_until_parked();
}

/// Change display scale factor, resize the headless window, and settle two
/// frames so scroll bounds and chevrons reflect the new layout.
pub fn resize_scaled(cx: &mut VisualTestContext, width: f32, height: f32, scale: f32) {
    cx.simulate_scale_factor_change(scale);
    cx.simulate_resize(size(px(width), px(height)));
    cx.run_until_parked();
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
}

/// Look up the painted debug bounds for `selector` after settling pending work.
pub fn bounds(cx: &mut VisualTestContext, selector: &str) -> Option<Bounds<Pixels>> {
    cx.run_until_parked();
    cx.debug_bounds(intern_selector(selector))
}

/// Assert `selector` was painted and return its bounds.
pub fn require_bounds(cx: &mut VisualTestContext, selector: &str) -> Bounds<Pixels> {
    bounds(cx, selector).unwrap_or_else(|| panic!("missing debug_bounds for `{selector}`"))
}

/// Click the center of `selector` and run until parked.
pub fn click(cx: &mut VisualTestContext, selector: &str) {
    let target = require_bounds(cx, selector);
    cx.simulate_click(target.center(), Modifiers::none());
    cx.run_until_parked();
}

/// Press and release `button` over the center of `selector`.
pub fn press_mouse(cx: &mut VisualTestContext, selector: &str, button: MouseButton) {
    let center = require_bounds(cx, selector).center();
    cx.simulate_mouse_down(center, button, Modifiers::none());
    cx.simulate_mouse_up(center, button, Modifiers::none());
    cx.run_until_parked();
}

/// Press and release the mouse Back button over `selector`.
pub fn mouse_back(cx: &mut VisualTestContext, selector: &str) {
    press_mouse(
        cx,
        selector,
        MouseButton::Navigate(NavigationDirection::Back),
    );
}

/// Press and release the mouse Forward button over `selector`.
pub fn mouse_forward(cx: &mut VisualTestContext, selector: &str) {
    press_mouse(
        cx,
        selector,
        MouseButton::Navigate(NavigationDirection::Forward),
    );
}

/// Simulate keystrokes and settle pending tasks.
pub fn keystrokes(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

/// Read the front tab's current [`Route`].
pub fn route(view: &Entity<WbApp>, cx: &mut VisualTestContext) -> Route {
    view.read_with(cx, |app, _| {
        app.route().cloned().expect("front tab has a route")
    })
}

/// One node from GPUI's `debug_a11y_tree_json`.
#[derive(Clone, Debug)]
pub struct A11yNode {
    pub element_id: Option<String>,
    pub role: String,
    pub label: Option<String>,
    pub description: Option<String>,
    pub value: Option<String>,
    pub selected: Option<bool>,
    pub expanded: Option<bool>,
    pub level: Option<u64>,
}

/// Parsed snapshot of GPUI's AccessKit tree for the current frame.
#[derive(Clone, Debug)]
pub struct A11yTree {
    pub raw: serde_json::Value,
    pub window_title: Option<String>,
    pub nodes: Vec<A11yNode>,
    pub roles: HashSet<String>,
    by_id: HashMap<String, usize>,
}

impl A11yTree {
    pub fn has_role(&self, role: &str) -> bool {
        self.roles.contains(role)
    }

    pub fn by_element_id(&self, element_id: &str) -> Option<&A11yNode> {
        self.by_id.get(element_id).map(|&idx| &self.nodes[idx])
    }

    pub fn nodes_with_role(&self, role: &str) -> Vec<&A11yNode> {
        self.nodes.iter().filter(|n| n.role == role).collect()
    }

    pub fn has_label(&self, expected: &str) -> bool {
        self.nodes
            .iter()
            .any(|n| n.label.as_deref() == Some(expected))
    }

    pub fn has_label_containing(&self, needle: &str) -> bool {
        self.nodes
            .iter()
            .any(|n| n.label.as_deref().is_some_and(|l| l.contains(needle)))
    }

    pub fn all_labels(&self) -> Vec<&str> {
        self.nodes
            .iter()
            .filter_map(|n| n.label.as_deref())
            .collect()
    }
}

fn normalize_element_id(raw: &str) -> String {
    if let Some(inner) = raw
        .strip_prefix("Name(\"")
        .and_then(|s| s.strip_suffix("\")"))
    {
        return inner.to_string();
    }
    if let Some(inner) = raw
        .strip_prefix("NamedInteger(\"")
        .and_then(|s| s.strip_suffix(')'))
        && let Some((name, num)) = inner.rsplit_once("\", ")
    {
        return format!("{name}-{num}");
    }
    raw.to_string()
}

/// Activate GPUI accessibility and return the parsed AccessKit tree for the
/// current frame.
pub fn a11y_tree(cx: &mut VisualTestContext) -> A11yTree {
    cx.simulate_accessibility_activation();
    cx.run_until_parked();
    let json = cx
        .update(|window, _| window.debug_a11y_tree_json())
        .expect("AccessKit debug tree populated after simulate_accessibility_activation");
    let raw: serde_json::Value =
        serde_json::from_str(&json).expect("debug_a11y_tree_json is valid JSON");

    let window_title = raw
        .get("frame")
        .and_then(|f| f.get("window_title"))
        .and_then(|v| v.as_str())
        .map(str::to_string);

    let mut nodes = Vec::new();
    let mut roles = HashSet::new();
    let mut by_id = HashMap::new();

    if let Some(map) = raw.get("nodes").and_then(|v| v.as_object()) {
        for entry in map.values() {
            let aria = entry.get("aria");
            let role = aria
                .and_then(|a| a.get("role"))
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            if !role.is_empty() {
                roles.insert(role.clone());
            }
            let element_id = entry
                .get("element_id")
                .and_then(|v| v.as_str())
                .map(normalize_element_id);
            let node = A11yNode {
                element_id: element_id.clone(),
                role,
                label: aria
                    .and_then(|a| a.get("label"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                description: aria
                    .and_then(|a| a.get("description"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                value: aria
                    .and_then(|a| a.get("value"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                selected: aria
                    .and_then(|a| a.get("selected"))
                    .and_then(|v| v.as_bool()),
                expanded: aria
                    .and_then(|a| a.get("expanded"))
                    .and_then(|v| v.as_bool()),
                level: aria.and_then(|a| a.get("level")).and_then(|v| v.as_u64()),
            };
            let idx = nodes.len();
            if let Some(id) = element_id {
                by_id.insert(id, idx);
            }
            nodes.push(node);
        }
    }

    A11yTree {
        raw,
        window_title,
        nodes,
        roles,
        by_id,
    }
}
