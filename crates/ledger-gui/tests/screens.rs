//! Offscreen GPUI screenshots of every screen, for eyes (`harness = false`
//! so GPUI's platform and real text system initialize on the OS main thread).
//!
//! Set `SHOT_DIR` to where the PNGs go; without it, this test exits at once
//! without creating a renderer or any files. Set `SHOT_BOOKS` to a books dir
//! (containing `books-data/`, its settings in its journal); without it,
//! disposable demo books are built in a temporary directory and removed on exit.
//! `SHOT_REGISTER=all` shows an account's register on every date instead of its
//! default. Other controls: `SHOT_TODAY`, `SHOT_ONLY`, `SHOT_DARK`,
//! `SHOT_WIDTH`, `SHOT_HEIGHT`, `SHOT_LIVE`, `SHOT_PARTY`, `SHOT_PROJECT`,
//! `SHOT_ENTRY`.

fn main() {
    let Some(out) = std::env::var("SHOT_DIR").ok().filter(|s| !s.is_empty()) else {
        println!("screens skipped (SHOT_DIR unset)");
        return;
    };

    #[cfg(windows)]
    {
        let _ = out;
        panic!("screens: GPUI 0.3 has no Windows headless renderer");
    }

    #[cfg(not(windows))]
    {
        offscreen::run(std::path::PathBuf::from(out));
        println!("test screens ... ok");
    }
}

#[cfg(not(windows))]
mod offscreen {
    use chrono::NaiveDate;
    use gpui::prelude::*;
    use gpui::{AnyWindowHandle, Entity, HeadlessAppContext, px, size};
    use ledger_gui::data::{self, Source};
    use ledger_gui::nav::{Nav, ReportKind, Route};
    use ledger_gui::pages::accounts::RegisterRange;
    use ledger_gui::ui::theme::{self, Mode};
    use ledger_gui::ui::{Launch, WbApp};
    use ledger_gui::{Start, books::Books};
    use std::collections::HashSet;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    /// Pump background loader and receipt renders until `done` holds.
    fn pump_until(
        cx: &mut HeadlessAppContext,
        view: &Entity<WbApp>,
        window: AnyWindowHandle,
        what: &str,
        done: impl Fn(&WbApp) -> bool,
    ) {
        let deadline = Instant::now() + Duration::from_secs(300);
        loop {
            cx.update_entity(view, |app, cx| app.pump(cx));
            cx.update_window(window, |_, window, _| window.refresh())
                .expect("refresh headless window");
            cx.run_until_parked();
            let (ok, error) = cx.read_entity(view, |app, _| {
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

    #[allow(clippy::too_many_arguments)]
    fn capture_route(
        cx: &mut HeadlessAppContext,
        source: &Source,
        books: &Arc<Books>,
        name: &str,
        route: Route,
        dark: bool,
        live: bool,
        register_all: bool,
        width: f32,
        height: f32,
        out: &std::path::Path,
    ) {
        let mut view_handle: Option<Entity<WbApp>> = None;
        let window = cx
            .open_window(size(px(width), px(height)), |_window, cx| {
                let view = cx.new(|cx| {
                    if live {
                        let mut app = WbApp::new_with(
                            Launch::Start(Start::Only(source.clone())),
                            None,
                            Arc::new(|| {}),
                            cx,
                        );
                        if let Some(t) = app.tab_mut() {
                            t.pages.receipts.attach(t.jobs().spawner(), None, None);
                        }
                        app
                    } else {
                        WbApp::with_books(vec![books.clone()], cx)
                    }
                });
                view_handle = Some(view.clone());
                view
            })
            .expect("open offscreen headless window");
        let view = view_handle.expect("root WbApp entity");

        if live {
            pump_until(cx, &view, window.into(), "live loader's books", |app| {
                app.tab().is_some_and(|t| t.books.is_some())
            });
        }

        cx.update_entity(&view, |app, cx| {
            let mode = if dark { Mode::Dark } else { Mode::Light };
            if app.mode() != mode {
                app.set_mode(mode, cx);
            }
            if register_all && let Some(t) = app.tab_mut() {
                t.pages.account_range = RegisterRange::All;
            }
            if route != Route::Overview {
                app.go(route.clone(), cx);
                if let Some(t) = app.tab_mut() {
                    t.nav = Nav::new(route.clone());
                }
            }
        });

        pump_until(
            cx,
            &view,
            window.into(),
            &format!("renders for {name}"),
            |app| app.tab().is_some_and(|t| !t.pages.receipts.busy()),
        );

        let img = cx
            .capture_screenshot(window.into())
            .unwrap_or_else(|err| panic!("offscreen screenshot `{name}` failed: {err:#}"));

        let (pw, ph) = img.dimensions();
        let (lw, lh) = (width as u32, height as u32);
        assert!(
            (pw, ph) == (lw, lh) || (pw, ph) == (lw * 2, lh * 2),
            "unexpected `{name}` screenshot dimensions: ({pw}, {ph}), expected ({lw}, {lh}) or 2x"
        );
        let mut distinct = HashSet::new();
        for pixel in img.pixels() {
            distinct.insert(pixel.0);
            if distinct.len() == 10 {
                break;
            }
        }
        assert!(
            distinct.len() >= 10,
            "`{name}` screenshot should contain rendered UI pixels, got {} distinct colors",
            distinct.len()
        );
        img.save(out.join(format!("{name}.png")))
            .unwrap_or_else(|err| panic!("save `{name}.png` failed: {err}"));

        cx.update_window(window.into(), |_, window, _| {
            window.remove_window();
        })
        .expect("close offscreen headless window");
        cx.run_until_parked();
    }

    pub fn run(out: PathBuf) {
        let fixed_today: Option<NaiveDate> = std::env::var("SHOT_TODAY")
            .ok()
            .and_then(|d| d.parse().ok());
        // Demo books (no SHOT_BOOKS) are removed when the run ends, pass or panic.
        let mut _demo = None;
        let books_dir = match std::env::var("SHOT_BOOKS") {
            Ok(b) => PathBuf::from(b),
            Err(_) => {
                let d =
                    fixed_today.unwrap_or_else(|| NaiveDate::from_ymd_opt(2026, 10, 12).unwrap());
                let dir = tempfile::Builder::new()
                    .prefix("ledger-gui-shots-demo-")
                    .tempdir()
                    .expect("tempdir for demo books");
                ledger_gui::demo::build(dir.path(), d).expect("build demo books");
                let path = dir.path().to_path_buf();
                _demo = Some(dir);
                path
            }
        };
        std::fs::create_dir_all(&out).expect("create SHOT_DIR");
        let source = Source {
            data_dir: books_dir.join("books-data"),
            today: fixed_today.or_else(|| {
                std::env::var("SHOT_BOOKS")
                    .is_err()
                    .then(|| NaiveDate::from_ymd_opt(2026, 10, 12).unwrap())
            }),
        };
        let only = std::env::var("SHOT_ONLY").ok();
        let dark = std::env::var("SHOT_DARK").is_ok();
        let live = std::env::var("SHOT_LIVE").is_ok();
        let register_all = std::env::var("SHOT_REGISTER").is_ok_and(|r| r == "all");
        let width: f32 = std::env::var("SHOT_WIDTH")
            .ok()
            .and_then(|w| w.parse::<f32>().ok())
            .filter(|w| w.is_finite() && *w > 0.0)
            .unwrap_or(1440.0);
        let height: f32 = std::env::var("SHOT_HEIGHT")
            .ok()
            .and_then(|h| h.parse::<f32>().ok())
            .filter(|h| h.is_finite() && *h > 0.0)
            .unwrap_or(920.0);

        let loaded = Arc::new(data::load_once(&source).expect("load books for screenshots"));
        let first_entry = loaded.entries.last().map(|e| e.id).unwrap_or(1);
        let first_cash = loaded.cash_accounts.first().copied().unwrap_or(1);
        let last_doc = loaded.attachments.last().map(|a| a.id).unwrap_or(1);
        let last_event = loaded.seq();
        let first_asset = loaded
            .ledger
            .registered_assets()
            .next()
            .map(|a| a.id)
            .unwrap_or(1);
        // A party with the most to show: W-9 facts first, else any.
        let party = std::env::var("SHOT_PARTY")
            .ok()
            .and_then(|p| p.parse().ok())
            .or_else(|| {
                loaded
                    .ledger
                    .parties()
                    .find(|p| p.w9.is_some() && p.vendor.is_some())
                    .or_else(|| loaded.ledger.parties().next())
                    .map(|p| p.id)
            })
            .unwrap_or(1);
        let reconciliation = loaded.reconciliations.last().map(|r| r.id).unwrap_or(1);
        let voided = loaded
            .reconciliations
            .iter()
            .find(|r| r.voided.is_some())
            .map_or(reconciliation, |r| r.id);
        // A document linked to more than one subject, else the last.
        let linked_doc = loaded
            .attachments
            .iter()
            .rev()
            .find(|a| loaded.links_of(a.id).len() > 1)
            .map_or(last_doc, |a| a.id);
        // A project by name (SHOT_PROJECT: an id): the on-spec one, and the
        // client work, else the first.
        let project_named = |name: &str| {
            loaded
                .ledger
                .list_classes()
                .into_iter()
                .find(|c| c.name == name)
                .or_else(|| loaded.ledger.list_classes().into_iter().next())
                .map_or(1, |c| c.id)
        };
        let project = std::env::var("SHOT_PROJECT")
            .ok()
            .and_then(|p| p.parse().ok())
            .unwrap_or_else(|| project_named("Tidepool app"));
        let project_client = project_named("Client work");
        let project_templates = project_named("Templates");
        // An invoice whose lines name a project (else the first), and the
        // first bill: their entries' pages show the document's lines, and
        // their document pages (`invoice-doc`, `bill-doc`) show the AR/AP view.
        let invoices = loaded.ledger.invoices();
        let invoice = invoices
            .iter()
            .find(|i| i.lines.iter().any(|l| l.class_id.is_some()))
            .or(invoices.first())
            .map(|i| (i.id, i.entry_id));
        let bill = loaded.ledger.bills().first().map(|b| (b.id, b.entry_id));

        let mut routes: Vec<(&str, Route)> = vec![
            ("overview", Route::Overview),
            ("transactions", Route::Transactions),
            (
                "entry",
                Route::Entry(
                    std::env::var("SHOT_ENTRY")
                        .ok()
                        .and_then(|e| e.parse().ok())
                        .unwrap_or(first_entry),
                ),
            ),
            ("cash", Route::Cash),
            ("profit", Route::Profit),
            ("pnl", Route::Reports(ReportKind::ProfitAndLoss)),
            ("balance", Route::Reports(ReportKind::BalanceSheet)),
            ("cashflow", Route::Reports(ReportKind::CashFlow)),
            ("equity", Route::Reports(ReportKind::MembersEquity)),
            ("trial", Route::Reports(ReportKind::TrialBalance)),
            ("gl", Route::Reports(ReportKind::GeneralLedger)),
            ("tax", Route::Reports(ReportKind::TaxSummary)),
            ("v1099", Route::Reports(ReportKind::Vendor1099)),
            ("ar", Route::Reports(ReportKind::ArAging)),
            ("ap", Route::Reports(ReportKind::ApAging)),
            (
                "asset-register",
                Route::Reports(ReportKind::FixedAssetRegister),
            ),
            ("accounts", Route::Accounts),
            ("account", Route::Account(first_cash)),
            ("assets", Route::Assets),
            ("asset", Route::Asset(first_asset)),
            ("parties", Route::Parties),
            ("party", Route::Party(party)),
            ("projects", Route::Projects),
            ("project", Route::Project(project)),
            ("project-client", Route::Project(project_client)),
            ("project-templates", Route::Project(project_templates)),
            ("receivables", Route::Receivables),
            ("payables", Route::Payables),
            ("document", Route::Document(last_doc)),
            ("document-linked", Route::Document(linked_doc)),
            ("reconciliation", Route::Reconciliation(reconciliation)),
            ("reconciliation-voided", Route::Reconciliation(voided)),
            ("event", Route::JournalEvent(last_event)),
            ("documents", Route::Documents),
            ("company", Route::Company),
            ("connect", Route::Connect),
            ("journal", Route::Journal),
        ];
        if let Some((inv_id, entry_id)) = invoice {
            routes.push(("invoice", Route::Entry(entry_id)));
            routes.push(("invoice-doc", Route::Invoice(inv_id)));
        }
        if let Some((bill_id, entry_id)) = bill {
            routes.push(("bill", Route::Entry(entry_id)));
            routes.push(("bill-doc", Route::Bill(bill_id)));
        }

        let selected: Vec<(&str, Route)> = routes
            .into_iter()
            .filter(|(name, _)| {
                only.as_deref()
                    .is_none_or(|o| o.split(',').any(|x| x == *name))
            })
            .collect();

        if selected.is_empty() {
            return;
        }

        let platform = gpui_platform::current_platform(true);
        let text_system = platform.text_system();
        let mut cx = HeadlessAppContext::with_platform(text_system, Arc::new(()), || {
            gpui_platform::current_headless_renderer()
        });

        cx.update(|app| {
            ledger_gui::ui::bind_keys(app);
            theme::install_fonts(app)
                .expect("bundled Wanderbooks fonts register on GPUI text system");
        });

        for (name, route) in selected {
            capture_route(
                &mut cx,
                &source,
                &loaded,
                name,
                route,
                dark,
                live,
                register_all,
                width,
                height,
                &out,
            );
        }
    }
}
