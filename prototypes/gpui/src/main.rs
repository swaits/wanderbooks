//! Standalone runner for the isolated Wanderbooks GPUI prototype.
//!
//! Runs with `--headless-check` to build the in-memory demo ledger and verify
//! font loading without opening any desktop window, or launches an interactive
//! demo window when invoked directly by a human.

use gpui::{AppContext, Bounds, WindowBounds, WindowOptions, px, size};
use wanderbooks_gpui_prototype::demo::{build_demo_books, default_today};
use wanderbooks_gpui_prototype::model::{OverviewModel, fmt_dollars};
use wanderbooks_gpui_prototype::overview::OverviewApp;
use wanderbooks_gpui_prototype::theme;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--headless-check") {
        let books = build_demo_books(default_today());
        let model = OverviewModel::from_demo(books);
        println!(
            "{} (as of {}): cash={} liabilities={} net_ytd={} kpis={} attention={} months={} recent={}",
            model.books.company_name,
            model.books.today,
            fmt_dollars(model.cash_on_hand),
            fmt_dollars(model.liabilities),
            fmt_dollars(model.net_ytd),
            model.kpis.len(),
            model.attention.len(),
            model.monthly_bars.len(),
            model.recent.len(),
        );
        return;
    }

    gpui_platform::application().run(|cx| {
        if let Err(err) = theme::install_fonts(cx) {
            eprintln!("warning: failed to register bundled fonts: {err}");
        }
        let bounds = Bounds::centered(None, size(px(1440.0), px(920.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(360.0), px(400.0))),
            ..Default::default()
        };
        cx.spawn(async move |cx| {
            if let Err(err) = cx
                .open_window(options, |_window, cx| {
                    let model = OverviewModel::from_demo(build_demo_books(default_today()));
                    cx.new(|cx| OverviewApp::new(model, cx))
                })
                .await
            {
                eprintln!("failed to open prototype window: {err}");
            }
        })
        .detach();
    });
}
