//! The GPUI desktop viewer launched by `ledger_gui::run`.
//!
//! - `app`: the shell (tabs, sidebar, top bar, history, loading)
//! - `page`: the page contract and the route match
//! - `kit`: the shared pieces every page draws with
//! - `charts`, `theme`: drawing and look
//! - `navigation`, `palette`, `scheme_menu`: the sidebar, top bar,
//!   breadcrumbs, search (Ctrl+K) and color schemes
//! - `overview`: the Overview page
//! - `connect`: assistants (state, close warnings, Connect page, web requests)
//! - `dock`: a tab's agent dock; `lifecycle`: what is kept, and closes
//! - `preferences`: what is kept of each company, and when it is written
//! - `reports`: the Reports pages
//! - `cash`, `profit`, `accounts` (chart and register), `reconciliation`:
//!   the financial pages; `capital`: the party page's capital card
//! - `menu`, `owner_dialogs`: the Books and Export menus, the "+", the
//!   owner's dialogs and notices; `welcome`: the first run
//! - `parties`, `projects`: the directories and one party or project
//! - `transactions`, `entry`, `journal`: every entry, one entry, and the
//!   journal (the audit trail)
//! - `assets` (register and one asset), `invoices` (invoices, bills and
//!   one document)

pub mod accounts;
pub mod app;
pub mod assets;
pub mod capital;
pub mod cash;
pub mod charts;
pub mod company;
pub mod connect;
pub mod dock;
pub mod documents;
pub mod entry;
pub mod input;
pub mod invoices;
pub mod journal;
pub mod kit;
pub mod lifecycle;
pub mod menu;
pub mod navigation;
pub mod overview;
pub mod owner_dialogs;
pub mod page;
pub mod palette;
pub mod parties;
pub mod practice;
pub mod preferences;
pub mod profit;
pub mod projects;
pub mod receipts;
pub mod reconciliation;
pub mod reports;
pub mod scheme_menu;
pub mod theme;
pub mod transactions;
pub mod welcome;

#[cfg(all(test, feature = "gpui-tests"))]
mod assets_tests;
#[cfg(all(test, feature = "gpui-tests", unix))]
mod connect_tests;
#[cfg(all(test, feature = "gpui-tests"))]
mod directory_tests;
#[cfg(all(test, feature = "gpui-tests"))]
mod documents_tests;
#[cfg(all(test, feature = "gpui-tests"))]
mod financial_tests;
#[cfg(all(test, feature = "gpui-tests"))]
mod ledger_tests;
#[cfg(all(test, feature = "gpui-tests", unix))]
mod lifecycle_tests;
#[cfg(all(test, feature = "gpui-tests"))]
mod owner_parity_tests;
#[cfg(all(test, feature = "gpui-tests"))]
mod owner_tests;
#[cfg(all(test, feature = "gpui-tests"))]
mod practice_tests;
#[cfg(all(test, feature = "gpui-tests", unix))]
mod preferences_tests;
#[cfg(all(test, feature = "gpui-tests"))]
mod tests;

pub use app::{Launch, Tab, WbApp};

use gpui::{AppContext, Bounds, WindowBounds, WindowOptions, px, size};

/// Every key binding of the viewer: the text field's, then the
/// palette's (which take Up, Down and Escape while it is open).
pub fn bind_keys(cx: &mut gpui::App) {
    input::bind_keys(cx);
    palette::bind_keys(cx);
}

#[cfg(any(test, target_os = "linux", target_os = "freebsd"))]
fn window_icon() -> Option<std::sync::Arc<image::RgbaImage>> {
    image::load_from_memory(include_bytes!(
        "../../../../deploy/packaging/icons/512x512.png"
    ))
    .ok()
    .map(|image| std::sync::Arc::new(image.into_rgba8()))
}

#[test]
fn the_x11_window_uses_the_package_icon() {
    let icon = window_icon().expect("the package icon decodes");
    assert_eq!(icon.dimensions(), (512, 512));
    assert_eq!(icon.as_raw().len(), 512 * 512 * 4);
}

/// Open the window and run until it closes.
pub fn run(launch: Launch) -> Result<(), Box<dyn std::error::Error>> {
    let result = std::rc::Rc::new(std::cell::Cell::new(Ok(())));
    let startup = result.clone();
    let kept = lifecycle::Kept::load(crate::prefs::prepare());
    let initial_size =
        preferences::restored_window_size(&kept).unwrap_or_else(|| size(px(1440.0), px(920.0)));
    gpui_platform::application().run(move |cx| {
        bind_keys(cx);
        if let Err(e) = theme::install_fonts(cx) {
            eprintln!("the bundled fonts could not be loaded: {e}");
        }
        let bounds = Bounds::centered(None, initial_size, cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            // Small on purpose, as the egui viewer's: tiling window
            // managers hand out small slots regardless.
            window_min_size: Some(size(px(360.0), px(400.0))),
            #[cfg(any(target_os = "linux", target_os = "freebsd"))]
            icon: window_icon(),
            app_id: Some("wanderbooks".into()),
            titlebar: Some(gpui::TitlebarOptions {
                title: Some("Wanderbooks".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        cx.spawn(async move |cx| {
            let opened = cx.open_window(options, |window, cx| {
                let view = cx.new(|cx| {
                    let mut app = WbApp::new(launch, cx);
                    app.track_window(window, cx);
                    app
                });
                app::guard_close(&view, window, cx);
                window.focus(&view.read(cx).focus_handle_ref().clone(), cx);
                view
            });
            if let Err(e) = opened.await {
                startup.set(Err(format!("the window could not be opened: {e}").into()));
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
    result.replace(Ok(()))
}
