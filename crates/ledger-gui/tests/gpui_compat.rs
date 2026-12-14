//! GPUI compatibility suite for `old_books.rs`, `invoices.rs`, and
//! `sidenav.rs` scale variants (`1`, `1.25`, `1.5`, `2`).
//!
//! Uses only temporary/synthetic fixtures and headless `gpui::TestAppContext`
//! (never live user books, never visible windows).

#[path = "support/gpui.rs"]
mod gpui_support;
#[path = "support/old_books.rs"]
mod old_books_support;

use chrono::NaiveDate;
use gpui::{Entity, TestAppContext, VisualTestContext, px, size};
use ledger_core::arap::{InvoiceFields, SendKind, Sent, SentVia};
use ledger_core::{AccountType, Currency, DocumentLine, Money, PartySnapshot, Side, Terms};
use ledger_gui::books::{Books, PartyPeriod, Severity};
use ledger_gui::data::{self, Source};
use ledger_gui::nav::{ReportKind, Route, Section};
use ledger_gui::pages::accounts::RegisterRange;
use ledger_gui::pages::reports::{Columns, Compare, Range};
use ledger_gui::ui::WbApp;
use ledger_gui::ui::app::section_key;
use ledger_gui::ui::theme::{RAIL_W, SIDEBAR_W};
use ledger_store::{DiskCheck, Store};
use old_books_support::{
    SETTINGS, SHARDS, TODAY, copy_books, d, fixture_dirs, load, old_books, routes, stage, temp,
    write_settings,
};
use rust_decimal::Decimal;
use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// Assert that `route` rendered its GPUI page (never the "not ported yet" placeholder).
/// Assumes the caller has already settled the frame via `run_until_parked()`.
fn assert_route_rendered(cx: &mut VisualTestContext, name: &str, route: &Route) {
    let mut has = |sel: &'static str| cx.debug_bounds(sel).is_some();
    assert!(
        !has("unported"),
        "{name}: `{route:?}` rendered unported placeholder"
    );
    assert!(
        has("page-scroll"),
        "{name}: missing page-scroll for {route:?}"
    );
    match route {
        Route::Overview => assert!(has("overview"), "{name}: missing overview for {route:?}"),
        Route::Transactions => {
            assert!(
                has("transactions"),
                "{name}: missing transactions for {route:?}"
            )
        }
        Route::Entry(_) => {
            assert!(
                has("entry") || has("no-entry"),
                "{name}: missing entry/no-entry for {route:?}"
            );
        }
        Route::Cash => assert!(has("cash"), "{name}: missing cash for {route:?}"),
        Route::Profit => assert!(has("profit"), "{name}: missing profit for {route:?}"),
        Route::Reports(_) => assert!(has("report"), "{name}: missing report for {route:?}"),
        Route::Accounts => assert!(has("accounts"), "{name}: missing accounts for {route:?}"),
        Route::Account(_) => assert!(has("account"), "{name}: missing account for {route:?}"),
        Route::Assets => assert!(has("assets"), "{name}: missing assets for {route:?}"),
        Route::Asset(_) => assert!(has("asset"), "{name}: missing asset for {route:?}"),
        Route::Parties => assert!(has("parties"), "{name}: missing parties for {route:?}"),
        Route::Party(_) => assert!(has("party"), "{name}: missing party for {route:?}"),
        Route::Projects => assert!(has("projects"), "{name}: missing projects for {route:?}"),
        Route::Project(_) => assert!(has("project"), "{name}: missing project for {route:?}"),
        Route::Documents => assert!(has("documents"), "{name}: missing documents for {route:?}"),
        Route::Document(_) => {
            assert!(
                has("document-name"),
                "{name}: missing document-name for {route:?}"
            )
        }
        Route::Journal => assert!(has("journal"), "{name}: missing journal for {route:?}"),
        Route::JournalEvent(_) => {
            assert!(
                has("journal-event") || has("no-event"),
                "{name}: missing journal-event/no-event for {route:?}"
            );
        }
        Route::Company => assert!(has("company"), "{name}: missing company for {route:?}"),
        Route::Invoice(_) | Route::Bill(_) => {
            assert!(
                has("invoice") || has("invoice-missing"),
                "{name}: missing invoice/invoice-missing for {route:?}"
            );
        }
        Route::Receivables | Route::Payables => {
            assert!(has("invoices"), "{name}: missing invoices for {route:?}")
        }
        Route::Reconciliation(_) => {
            assert!(
                has("reconciliation"),
                "{name}: missing reconciliation for {route:?}"
            )
        }
        Route::Connect => {
            // Standalone books outside a data root render the empty Connect notice inside page-scroll.
        }
    }
}

fn show_route(view: &Entity<WbApp>, cx: &mut VisualTestContext, name: &str, route: Route) {
    gpui_support::go(view, cx, route.clone());
    assert_eq!(gpui_support::route(view, cx), route);
    assert_route_rendered(cx, name, &route);
}

fn close_window(cx: &mut VisualTestContext) {
    cx.update(|w, _| w.remove_window());
}

/// Books with more journal lines than this draw most of their detail pages
/// one panel wide: beside them, the list is built again for every page.
const LONG_JOURNAL: u64 = 500;

/// The layout that sets `route`'s detail beside its list in a wide window.
fn split_of(books: &Books, route: &Route) -> Option<&'static str> {
    match route {
        Route::Entry(id) => books.entry(*id).map(|_| "transactions-split"),
        Route::JournalEvent(seq) => (*seq <= books.history.len() as u64).then_some("journal-split"),
        Route::Document(id) => books
            .attachments
            .iter()
            .any(|a| a.id == *id)
            .then_some("documents-split"),
        _ => None,
    }
}

/// Which `routes` are drawn wide. All of them, unless the journal is long:
/// then every page that has no list beside it, and of each kind of split the
/// first and last detail and the first line of each journal event type.
fn drawn_wide(books: &Books, routes: &[Route], splits: &[Option<&'static str>]) -> Vec<bool> {
    let mut types = HashSet::new();
    routes
        .iter()
        .zip(splits)
        .enumerate()
        .map(|(i, (route, &split))| {
            let new_type = matches!(route, Route::JournalEvent(seq)
                if split.is_some()
                    && types.insert(books.history[*seq as usize - 1].0.line_type.as_str()));
            books.seq() <= LONG_JOURNAL
                || split.is_none()
                || new_type
                || !splits[..i].contains(&split)
                || !splits[i + 1..].contains(&split)
        })
        .collect()
}

/// Every page over the old books whose index is `shard` mod `of`, using one
/// GPUI window session per fixture.
fn every_page_renders(cx: &mut TestAppContext, shard: usize, of: usize) {
    let today = d(TODAY.0, TODAY.1, TODAY.2);
    let only = std::env::var("OLD_BOOKS_ONLY").ok();
    for (name, dir) in old_books(shard, of) {
        if only
            .as_deref()
            .is_some_and(|o| !o.split(',').any(|part| name.contains(part)))
        {
            continue;
        }
        let source = Source {
            data_dir: dir.0.join("books-data"),
            today: Some(today),
        };
        let books = data::load_once(&source)
            .unwrap_or_else(|e| panic!("{name}: the viewer can't load it: {e}"));
        let routes = routes(&books);
        let splits: Vec<_> = routes.iter().map(|r| split_of(&books, r)).collect();
        let wide = drawn_wide(&books, &routes, &splits);
        let parties: Vec<_> = books.ledger.parties().map(|p| p.id).collect();
        let accounts: Vec<_> = books.ledger.chart().all().map(|a| a.id).collect();
        let edges = [
            NaiveDate::MIN,
            d(1, 1, 1),
            today,
            d(9999, 12, 31),
            NaiveDate::MAX,
        ];

        {
            let (view, vcx) =
                gpui_support::open_app(cx, Arc::new(books), size(px(1280.0), px(800.0)));
            for ((route, &split), _) in routes.iter().zip(&splits).zip(&wide).filter(|(_, w)| **w) {
                show_route(&view, vcx, &name, route.clone());
                if let Some(split) = split {
                    assert!(
                        vcx.debug_bounds(split).is_some(),
                        "{name}: missing {split} for {route:?}"
                    );
                }
            }
            // The rest: the same pages, the detail alone.
            gpui_support::resize(vcx, 900.0, 800.0);
            for ((route, &split), _) in routes.iter().zip(&splits).zip(&wide).filter(|(_, w)| !**w)
            {
                show_route(&view, vcx, &name, route.clone());
                if let Some(split) = split {
                    assert!(
                        vcx.debug_bounds(split).is_none(),
                        "{name}: {split} drawn in a narrow window for {route:?}"
                    );
                }
            }
            gpui_support::resize(vcx, 1280.0, 800.0);

            let mut ranges = vec![Range::YearToDate, Range::LastYear, Range::AllTime];
            for (s, e) in [
                (NaiveDate::MIN, NaiveDate::MAX),
                (d(1, 1, 1), d(9999, 12, 31)),
                (d(9999, 1, 1), NaiveDate::MAX),
                (NaiveDate::MIN, d(1, 12, 31)),
            ] {
                ranges.push(Range::Custom(s, e));
            }
            for kind in ReportKind::ALL {
                let splittable = matches!(
                    kind,
                    ReportKind::ProfitAndLoss | ReportKind::BalanceSheet | ReportKind::CashFlow
                );
                let comparable = splittable || kind == ReportKind::TaxSummary;
                let mut views = vec![(Columns::Total, Compare::None)];
                if comparable {
                    views.push((Columns::Total, Compare::PriorPeriod));
                    views.push((Columns::Total, Compare::PriorYear));
                }
                if splittable {
                    views.extend(
                        [Columns::Month, Columns::Quarter, Columns::Year]
                            .map(|c| (c, Compare::None)),
                    );
                }
                for range in &ranges {
                    for &(columns, compare) in &views {
                        view.update(vcx, |app, cx| {
                            let st = &mut app.tab_mut().unwrap().pages;
                            st.report_range = *range;
                            st.reports.columns = columns;
                            st.reports.compare = compare;
                            st.reports.custom = None;
                            st.reports.open = None;
                            app.go(Route::Reports(kind), cx);
                        });
                        vcx.run_until_parked();
                        assert_route_rendered(vcx, &name, &Route::Reports(kind));
                    }
                }
            }

            let min_year: i32 = NaiveDate::MIN.format("%Y").to_string().parse().unwrap();
            for period in [
                PartyPeriod::ThisYear,
                PartyPeriod::LastYear,
                PartyPeriod::AllTime,
                PartyPeriod::Year(min_year),
                PartyPeriod::Year(0),
                PartyPeriod::Year(10000),
                PartyPeriod::Year(262142),
            ] {
                view.update(vcx, |app, cx| {
                    app.tab_mut().unwrap().pages.parties.filter.period = period;
                    app.go(Route::Parties, cx);
                });
                vcx.run_until_parked();
                assert_route_rendered(vcx, &name, &Route::Parties);
                for &p in &parties {
                    show_route(&view, vcx, &name, Route::Party(p));
                }
            }

            for at in edges {
                view.update(vcx, |app, cx| {
                    app.tab_mut().unwrap().pages.assets.as_of = Some(at);
                    app.go(Route::Assets, cx);
                });
                vcx.run_until_parked();
                assert_route_rendered(vcx, &name, &Route::Assets);
                view.update(vcx, |app, _| {
                    app.tab_mut().unwrap().pages.account_range =
                        RegisterRange::Dates(NaiveDate::MIN, at);
                });
                for &a in &accounts {
                    show_route(&view, vcx, &name, Route::Account(a));
                }
            }

            close_window(vcx);
        }
        cx.run_until_parked();
        eprintln!("{name}: every GPUI page rendered");
    }
}

#[gpui::test]
fn every_page_renders_over_books_an_earlier_version_wrote_0(cx: &mut TestAppContext) {
    every_page_renders(cx, 0, SHARDS);
}

#[gpui::test]
fn every_page_renders_over_books_an_earlier_version_wrote_1(cx: &mut TestAppContext) {
    every_page_renders(cx, 1, SHARDS);
}

#[gpui::test]
fn every_page_renders_over_books_an_earlier_version_wrote_2(cx: &mut TestAppContext) {
    every_page_renders(cx, 2, SHARDS);
}

#[gpui::test]
fn every_page_renders_over_books_an_earlier_version_wrote_3(cx: &mut TestAppContext) {
    every_page_renders(cx, 3, SHARDS);
}

#[gpui::test]
fn every_page_renders_over_books_an_earlier_version_wrote_4(cx: &mut TestAppContext) {
    every_page_renders(cx, 4, SHARDS);
}

#[gpui::test]
fn every_page_renders_over_books_an_earlier_version_wrote_5(cx: &mut TestAppContext) {
    every_page_renders(cx, 5, SHARDS);
}

#[gpui::test]
fn every_page_renders_over_books_an_earlier_version_wrote_6(cx: &mut TestAppContext) {
    every_page_renders(cx, 6, SHARDS);
}

#[gpui::test]
fn every_page_renders_over_books_an_earlier_version_wrote_7(cx: &mut TestAppContext) {
    every_page_renders(cx, 7, SHARDS);
}

/// Preserved assertions from `old_books.rs::figures_that_cant_be_computed_are_said`,
/// plus GPUI rendering checks in `WbApp`.
#[gpui::test]
fn figures_that_cant_be_computed_are_said(cx: &mut TestAppContext) {
    let dir = stage("x_draft_max_lines");
    let b = Arc::new(load(&dir));
    let draft = b.entry(1).unwrap();
    assert_eq!(draft.amount, None);
    assert_eq!(
        ledger_gui::fmt::dollars_or(draft.amount),
        "too large to compute"
    );
    let draft_att = b
        .attention
        .iter()
        .find(|a| a.detail.contains("too large to compute"))
        .expect("draft attention item");
    {
        let (view, vcx) = gpui_support::open_app(cx, b.clone(), size(px(1280.0), px(800.0)));
        assert!(gpui_support::a11y_tree(vcx).has_label_containing(&draft_att.title));
        show_route(&view, vcx, "x_draft_max_lines", Route::Entry(1));
        assert!(gpui_support::a11y_tree(vcx).has_label_containing("too large to compute"));
        close_window(vcx);
    }
    cx.run_until_parked();

    let dir = stage("x_schedule_chrono_end");
    let b = Arc::new(load(&dir));
    let item = b
        .attention
        .iter()
        .find(|a| a.title.starts_with("Amortization schedule"))
        .unwrap_or_else(|| panic!("{:?}", b.attention));
    assert_eq!(item.severity, Severity::Problem);
    assert!(item.title.ends_with("can't be computed"), "{}", item.title);
    {
        let (view, vcx) = gpui_support::open_app(cx, b.clone(), size(px(1280.0), px(800.0)));
        assert!(gpui_support::a11y_tree(vcx).has_label_containing("can't be computed"));
        show_route(&view, vcx, "x_schedule_chrono_end", Route::Assets);
        close_window(vcx);
    }
    cx.run_until_parked();

    let dir = stage("x_tax_basis_max");
    let b = Arc::new(load(&dir));
    assert!(matches!(
        b.asset_register(b.today),
        Err(ledger_core::LedgerError::TooLargeToCompute(_))
    ));
    assert!(
        b.attention
            .iter()
            .any(|a| a.title == "The fixed asset register can't be computed"),
        "{:?}",
        b.attention
    );
    {
        let (view, vcx) = gpui_support::open_app(cx, b, size(px(1280.0), px(800.0)));
        assert!(
            gpui_support::a11y_tree(vcx)
                .has_label_containing("The fixed asset register can't be computed")
        );
        show_route(&view, vcx, "x_tax_basis_max", Route::Assets);
        close_window(vcx);
    }
    cx.run_until_parked();
}

/// Preserved assertions from `old_books.rs::books_that_keep_their_settings_show_them`,
/// plus GPUI rendering of Company and Journal pages.
#[gpui::test]
fn books_that_keep_their_settings_show_them(cx: &mut TestAppContext) {
    let dir = stage("p1_record");
    let b = Arc::new(load(&dir));
    assert_eq!(b.settings.company.name, "Fixture Labs LLC");
    assert_eq!(b.settings.company.fiscal_year_start, (1, 1));
    assert_eq!(b.receipt_threshold, Decimal::ZERO);
    assert_eq!(b.settings.timezone, None, "the fixture cleared it");
    assert_eq!(b.settings.company.members.len(), 2);
    assert!(
        b.settings
            .company
            .profile
            .iter()
            .any(|(k, v)| k == "ein" && v == "98-7814321"),
        "the viewer is the human's: the EIN in full"
    );
    for line in b.journal.iter().filter(|l| {
        [
            "settings.set",
            "convention.set",
            "convention.retired",
            "decision.recorded",
            "open_item.raised",
            "open_item.resolved",
            "entry.approved",
        ]
        .contains(&l.line_type.as_str())
    }) {
        let e = ledger_gui::pages::journal::describe(&b, line).expect("described");
        assert_ne!(e.text, line.line_type, "{} has no sentence", line.line_type);
    }

    let (view, vcx) = gpui_support::open_app(cx, b, size(px(1280.0), px(800.0)));
    show_route(&view, vcx, "p1_record", Route::Company);
    let tree = gpui_support::a11y_tree(vcx);
    assert!(tree.has_label_containing("Fixture Labs LLC"));
    assert!(tree.has_label_containing("98-7814321"));
    show_route(&view, vcx, "p1_record", Route::Journal);
    close_window(vcx);
}

/// Preserved assertions from `old_books.rs::books_that_keep_no_settings_read_no_file_beside_them`,
/// plus GPUI Company view check.
#[gpui::test]
fn books_that_keep_no_settings_read_no_file_beside_them(cx: &mut TestAppContext) {
    let from = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../ledger-store/tests/fixtures/old-books")
        .join("shares_big");
    let defaults =
        ledger_config::codec::books_settings(&ledger_core::settings::Settings::default(), "USD");
    for (tag, in_root) in [("said-file", false), ("said-root", true)] {
        let t = temp(tag);
        if in_root {
            std::fs::write(t.0.join(ledger_store::root::MARKER_FILE), b"").unwrap();
        }
        copy_books(&from, &t.0.join("books-data"));
        std::fs::write(t.0.join("wanderbooks.toml"), SETTINGS).unwrap();
        std::fs::write(
            t.0.join("books-data/config.json"),
            r#"{"receipt_policy": {"require_receipts_above": "0.00"}}"#,
        )
        .unwrap();
        let b = Arc::new(load(&t));
        assert_eq!(b.settings, defaults, "{tag}");
        assert_ne!(b.receipt_threshold, Decimal::ZERO, "{tag}");

        {
            let (view, vcx) = gpui_support::open_app(cx, b, size(px(1280.0), px(800.0)));
            show_route(&view, vcx, tag, Route::Company);
            let tree = gpui_support::a11y_tree(vcx);
            assert!(
                !tree.has_label_containing("Old Books Co"),
                "{tag}: sidecar wanderbooks.toml must not leak into GPUI Company page"
            );
            close_window(vcx);
        }
        cx.run_until_parked();
    }
}

/// Preserved assertions from `old_books.rs::old_books_classes_read_as_projects`,
/// plus GPUI Projects & Project route rendering.
#[gpui::test]
fn old_books_classes_read_as_projects(cx: &mut TestAppContext) {
    let mut seen = 0;
    let fixtures = fixture_dirs();
    let copies = fixtures.iter().map(|f| {
        let name = f.file_name().unwrap().to_string_lossy().to_string();
        let t = temp(&format!("projects-{name}"));
        copy_books(f, &t.0.join("books-data"));
        write_settings(&t.0);
        (name, t)
    });
    for (name, dir) in copies {
        let b = data::load_once(&Source {
            data_dir: dir.0.join("books-data"),
            today: Some(d(2026, 10, 12)),
        })
        .unwrap();
        let listed = ledger_gui::pages::projects::listed(&b);
        assert_eq!(listed.len(), b.ledger.list_classes().len(), "{name}");
        for p in &listed {
            seen += 1;
            assert_eq!(p.facts, ledger_core::ProjectFacts::default(), "{name}");
            assert_eq!(
                p.to_date,
                ledger_core::project_to_date(&b.ledger, p.id, b.today).ok(),
                "{name}"
            );
        }
        let names: Vec<String> = listed.iter().map(|p| p.name.to_lowercase()).collect();
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(names, sorted, "{name}: alphabetical");
    }

    let t = temp("old-class");
    let data = t.0.join("books-data");
    let mut store = Store::create(&data, Currency::USD).unwrap();
    let cash = store
        .add_account("1000", "Cash", AccountType::Asset, None, false)
        .unwrap();
    let rev = store
        .add_account("4000", "Sales", AccountType::Revenue, None, false)
        .unwrap();
    let class = store.add_class("Harbor app").unwrap();
    let e = store.create_entry(d(2026, 3, 1), "sale").unwrap();
    let usd = |c| Money::new(Decimal::new(c, 2), Currency::USD);
    store.add_line(e, cash, Side::Debit, usd(5000)).unwrap();
    store.add_line(e, rev, Side::Credit, usd(5000)).unwrap();
    store.set_line_class(e, 1, Some(class)).unwrap();
    store.post_entry(e).unwrap();
    let journal = std::fs::read_to_string(data.join(ledger_store::JOURNAL_FILE)).unwrap();
    assert!(!journal.contains("project.set"), "nothing new was written");
    drop(store);
    write_settings(&t.0);
    let b = Arc::new(
        data::load_once(&Source {
            data_dir: data,
            today: Some(d(2026, 10, 12)),
        })
        .unwrap(),
    );
    let listed = ledger_gui::pages::projects::listed(&b);
    assert_eq!(listed.len(), 1);
    seen += 1;
    assert_eq!(listed[0].name, "Harbor app");
    assert_eq!(listed[0].facts, ledger_core::ProjectFacts::default());
    let tot = listed[0].to_date.as_ref().unwrap();
    assert_eq!(tot.revenue, Decimal::new(5000, 2));
    assert_eq!(tot.unrecovered_cost, None);
    assert!(seen > 0);

    let (view, vcx) = gpui_support::open_app(cx, b, size(px(1280.0), px(800.0)));
    show_route(&view, vcx, "old-class", Route::Projects);
    assert!(gpui_support::a11y_tree(vcx).has_label_containing("Harbor app"));
    show_route(&view, vcx, "old-class", Route::Project(class));
    assert!(gpui_support::a11y_tree(vcx).has_label_containing("$50.00"));
    close_window(vcx);
}

// ---- Invoices & attention text compatibility (tests/invoices.rs) ----

fn inv_line(description: &str, cents: i64) -> DocumentLine {
    DocumentLine {
        description: description.into(),
        amount: Decimal::new(cents, 2),
        class_id: None,
        account: None,
        quantity: None,
        unit_price: None,
    }
}

fn inv_today() -> NaiveDate {
    d(2026, 3, 15)
}

fn inv_load(dir: &Path) -> Arc<Books> {
    Arc::new(
        data::load_once(&Source {
            data_dir: dir.join("books-data"),
            today: Some(inv_today()),
        })
        .unwrap(),
    )
}

fn issued_invoice(dir: &Path, due: NaiveDate) -> u64 {
    let mut s = Store::create(&dir.join("books-data"), Currency::USD).unwrap();
    s.add_account("1000", "Checking", AccountType::Asset, None, false)
        .unwrap();
    let client = s.add_customer("Harbor Client").unwrap();
    s.create_invoice_with(
        client,
        d(2026, 2, 1),
        due,
        vec![inv_line("Consulting", 50_000)],
        InvoiceFields {
            number: Some("INV-0001".into()),
            ..Default::default()
        },
    )
    .unwrap()
}

fn sent(on: NaiveDate) -> Sent {
    Sent {
        on,
        by: "agent".into(),
        via: SentVia::Email,
        to: vec!["billing@harbor.example".into()],
        kind: SendKind::Original,
        reference: None,
        note: None,
    }
}

fn attention_titles(dir: &Path) -> Vec<String> {
    inv_load(dir)
        .attention
        .iter()
        .map(|a| a.title.clone())
        .collect()
}

/// Prove the "never sent" invoice attention text renders in GPUI Overview,
/// opens the invoice when clicked, and clears once `mark_sent` is recorded.
#[gpui::test]
fn an_unsent_invoice_is_listed_until_a_send_clears_it(cx: &mut TestAppContext) {
    let dir = temp("inv-unsent");
    let id = issued_invoice(&dir.0, d(2026, 4, 30));
    let titles = attention_titles(&dir.0);
    assert!(
        titles
            .iter()
            .any(|t| t == "Invoice INV-0001 was never sent"),
        "{titles:?}"
    );
    let books = inv_load(&dir.0);
    let item_idx = books
        .attention
        .iter()
        .position(|a| a.title == "Invoice INV-0001 was never sent")
        .expect("unsent invoice attention item");
    {
        let (view, vcx) = gpui_support::open_app(cx, books.clone(), size(px(1200.0), px(900.0)));
        let tree = gpui_support::a11y_tree(vcx);
        assert!(
            tree.has_label_containing("Invoice INV-0001 was never sent"),
            "GPUI Overview must render never-sent attention text: {:?}",
            tree.all_labels()
        );
        gpui_support::click(vcx, &format!("attention-item-{item_idx}"));
        assert_eq!(gpui_support::route(&view, vcx), Route::Invoice(id));
        close_window(vcx);
    }
    cx.run_until_parked();

    let mut s = Store::open(&dir.0.join("books-data")).unwrap();
    s.mark_sent(id, sent(d(2026, 2, 10))).unwrap();
    drop(s);
    let titles = attention_titles(&dir.0);
    assert!(
        !titles.iter().any(|t| t.contains("never sent")),
        "a send clears the item: {titles:?}"
    );
    let cleared = inv_load(&dir.0);
    let (_view, vcx) = gpui_support::open_app(cx, cleared, size(px(1200.0), px(900.0)));
    let tree = gpui_support::a11y_tree(vcx);
    assert!(
        !tree.has_label_containing("never sent"),
        "GPUI Overview must clear never-sent attention text after send"
    );
    close_window(vcx);
}

/// Legacy invoices with no number are exempt from "never sent" in GPUI Overview too.
#[gpui::test]
fn a_legacy_invoice_with_no_number_is_never_listed_as_unsent(cx: &mut TestAppContext) {
    let dir = temp("inv-legacy-unsent");
    let mut s = Store::create(&dir.0.join("books-data"), Currency::USD).unwrap();
    s.add_account("1000", "Checking", AccountType::Asset, None, false)
        .unwrap();
    let client = s.add_customer("Harbor Client").unwrap();
    s.create_invoice(
        client,
        d(2026, 1, 5),
        d(2026, 4, 30),
        vec![inv_line("Consulting", 50_000)],
    )
    .unwrap();
    drop(s);
    let titles = attention_titles(&dir.0);
    assert!(
        !titles.iter().any(|t| t.contains("never sent")),
        "{titles:?}"
    );
    let books = inv_load(&dir.0);
    let (_view, vcx) = gpui_support::open_app(cx, books, size(px(1200.0), px(900.0)));
    assert!(!gpui_support::a11y_tree(vcx).has_label_containing("never sent"));
    close_window(vcx);
}

/// Overdue sent invoice reminder text renders in GPUI Overview and links to the invoice.
#[gpui::test]
fn an_overdue_invoice_with_an_old_send_is_asked_to_remind(cx: &mut TestAppContext) {
    let dir = temp("inv-remind");
    let id = issued_invoice(&dir.0, d(2026, 3, 1));
    let mut s = Store::open(&dir.0.join("books-data")).unwrap();
    s.mark_sent(id, sent(d(2026, 2, 20))).unwrap();
    drop(s);
    let books = inv_load(&dir.0);
    let idx = books
        .attention
        .iter()
        .position(|a| a.title.contains("remind the customer"))
        .unwrap_or_else(|| panic!("no reminder item: {:?}", attention_titles(&dir.0)));
    let item = &books.attention[idx];
    assert_eq!(item.target, Some(Route::Invoice(id)));
    assert!(item.detail.contains("14 days overdue"), "{}", item.detail);
    assert!(item.prompt.contains("books.mark_sent"), "{}", item.prompt);

    let (view, vcx) = gpui_support::open_app(cx, books.clone(), size(px(1200.0), px(900.0)));
    let tree = gpui_support::a11y_tree(vcx);
    assert!(tree.has_label_containing("remind the customer"));
    gpui_support::click(vcx, &format!("attention-item-{idx}"));
    assert_eq!(gpui_support::route(&view, vcx), Route::Invoice(id));
    close_window(vcx);
}

fn invoice_fixture_books(dir: &Path) -> (u64, u64) {
    let mut s = Store::create(&dir.join("books-data"), Currency::USD).unwrap();
    for (code, name, t) in [
        ("1000", "Checking", AccountType::Asset),
        ("3000", "Capital", AccountType::Equity),
    ] {
        s.add_account(code, name, t, None, false).unwrap();
    }
    let checking = s.ledger().chart().find_by_code("1000").unwrap().id;
    let client = s.add_customer("Harbor Client").unwrap();
    let late = s
        .create_invoice(
            client,
            d(2026, 2, 1),
            d(2026, 3, 1),
            vec![inv_line("Consulting", 50_000)],
        )
        .unwrap();
    s.create_invoice(
        client,
        d(2026, 2, 5),
        d(2026, 4, 30),
        vec![inv_line("Support", 8_000)],
    )
    .unwrap();
    let paid = s
        .create_invoice(
            client,
            d(2026, 2, 6),
            d(2026, 3, 6),
            vec![inv_line("Setup", 4_000)],
        )
        .unwrap();
    let pay = s
        .receive_payment(late, d(2026, 2, 10), Decimal::new(20_000, 2), checking)
        .unwrap();
    s.reverse_entry(pay, d(2026, 2, 12), "the transfer bounced")
        .unwrap();
    s.receive_payment(paid, d(2026, 2, 20), Decimal::new(4_000, 2), checking)
        .unwrap();
    let vendor = s.add_vendor("Clay Co").unwrap();
    s.create_bill(
        vendor,
        d(2026, 3, 2),
        d(2026, 3, 20),
        vec![inv_line("Glaze", 30_000)],
    )
    .unwrap();
    (late, pay)
}

/// Preserved list, overview, payables, and timeline checks from `tests/invoices.rs`
/// in one GPUI session.
#[gpui::test]
fn invoices_list_overview_and_timeline_match_ledger_figures(cx: &mut TestAppContext) {
    let dir = temp("inv-main");
    let (late, pay) = invoice_fixture_books(&dir.0);
    let books = inv_load(&dir.0);
    let (view, vcx) = gpui_support::open_app(cx, books.clone(), size(px(1200.0), px(1200.0)));

    // Overview shows what is owed both ways.
    assert_eq!(
        ledger_gui::pages::invoices::summary(&books, false),
        Some((Decimal::new(58_000, 2), 1, 0))
    );
    let overview = gpui_support::a11y_tree(vcx);
    assert!(overview.has_label_containing("Owed to you"));
    assert!(overview.has_label_containing("You owe on bills"));

    // Receivables list: open invoices 1 & 2, paid invoice 3 hidden until "All".
    show_route(&view, vcx, "inv-main", Route::Receivables);
    let rec = gpui_support::a11y_tree(vcx);
    assert!(rec.has_label_containing("$580.00"));
    assert!(rec.has_label_containing("$500.00"));
    assert!(rec.has_label_containing("Invoice 1, Harbor Client"));
    assert!(rec.has_label_containing("14 days late"));
    assert!(rec.has_label_containing("$500.00"));
    assert!(rec.has_label_containing("Invoice 2, Harbor Client"));
    assert!(!rec.has_label_containing("Invoice 3,"));
    assert!(gpui_support::bounds(vcx, "invoices-ledger").is_some());
    assert!(
        ledger_gui::pages::invoices::tie_out(&books, false)
            .1
            .contains("with 1200")
    );

    gpui_support::click(vcx, "filter-all");
    assert!(gpui_support::a11y_tree(vcx).has_label_containing("Invoice 3, Harbor Client"));

    // Payables list.
    show_route(&view, vcx, "inv-main", Route::Payables);
    let pay_tree = gpui_support::a11y_tree(vcx);
    assert!(pay_tree.has_label_containing("Bill 1, Clay Co"));
    assert!(pay_tree.has_label_containing("$300.00"));

    // Invoice timeline: reversed payment, $0.00 received, Save PDF, click row -> entry.
    show_route(&view, vcx, "inv-main", Route::Invoice(late));
    let doc_tree = gpui_support::a11y_tree(vcx);
    assert!(doc_tree.has_label_containing("Payment (reversed later), #"));
    assert!(doc_tree.has_label_containing("Payment reversed, #"));
    assert!(doc_tree.has_label_containing("$0.00"));
    assert!(doc_tree.has_label_containing("Save invoice PDF"));

    let timeline_node = doc_tree
        .nodes
        .iter()
        .find(|n| {
            n.label
                .as_deref()
                .is_some_and(|l| l.contains(&format!("Payment (reversed later), #{pay},")))
        })
        .expect("reversed payment timeline row");
    let sel = timeline_node
        .element_id
        .as_deref()
        .expect("timeline row element id");
    gpui_support::click(vcx, sel);
    assert_eq!(gpui_support::route(&view, vcx), Route::Entry(pay));
    close_window(vcx);
}

#[gpui::test]
fn books_without_documents_show_no_overview_tiles_for_them(cx: &mut TestAppContext) {
    let dir = temp("inv-none");
    Store::create(&dir.0.join("books-data"), Currency::USD).unwrap();
    let books = inv_load(&dir.0);
    let (view, vcx) = gpui_support::open_app(cx, books.clone(), size(px(1200.0), px(900.0)));
    assert!(!gpui_support::a11y_tree(vcx).has_label_containing("Owed to you"));
    assert!(gpui_support::bounds(vcx, "kpi-receivable").is_none());
    show_route(&view, vcx, "inv-none", Route::Receivables);
    assert!(gpui_support::bounds(vcx, "invoices-empty").is_some());
    assert!(ledger_gui::pages::invoices::items(&books, false).is_empty());
    close_window(vcx);
}

#[gpui::test]
fn a_write_off_and_numbered_invoice_preserve_details_and_timeline(cx: &mut TestAppContext) {
    // Write-off timeline + entry drilldown.
    let dir_wo = temp("inv-write-off");
    let (inv, entry) = {
        let mut s = Store::create(&dir_wo.0.join("books-data"), Currency::USD).unwrap();
        s.add_account("1000", "Checking", AccountType::Asset, None, false)
            .unwrap();
        s.add_account("3000", "Capital", AccountType::Equity, None, false)
            .unwrap();
        let client = s.add_customer("Harbor Client").unwrap();
        let inv = s
            .create_invoice(
                client,
                d(2026, 2, 1),
                d(2026, 3, 1),
                vec![inv_line("Consulting", 50_000)],
            )
            .unwrap();
        let (entry, _) = s
            .write_off_invoice(
                inv,
                d(2026, 3, 10),
                Decimal::new(50_000, 2),
                "collection exhausted",
                Some(ledger_store::WriteOffEvidence::File {
                    file_name: "collection-letter.pdf",
                    mime_type: "application/pdf",
                    bytes: b"%PDF-1.4\nFinal demand\n%%EOF\n",
                    description: Some("Collection attempts"),
                }),
            )
            .unwrap();
        (inv, entry)
    };
    {
        let (view, vcx) =
            gpui_support::open_app(cx, inv_load(&dir_wo.0), size(px(1200.0), px(1200.0)));
        show_route(&view, vcx, "inv-write-off", Route::Invoice(inv));
        let tree = gpui_support::a11y_tree(vcx);
        assert!(tree.has_label_containing(&format!("Written off, #{entry},")));
        assert!(tree.has_label_containing("Written off"));
        let row = tree
            .nodes
            .iter()
            .find(|n| {
                n.label
                    .as_deref()
                    .is_some_and(|l| l.contains(&format!("Written off, #{entry},")))
            })
            .expect("write-off timeline row");
        let sel = row.element_id.as_deref().expect("timeline row id");
        gpui_support::click(vcx, sel);
        assert_eq!(gpui_support::route(&view, vcx), Route::Entry(entry));
        close_window(vcx);
    }
    cx.run_until_parked();

    // Numbered vs legacy invoice.
    let dir_num = temp("inv-numbered");
    let (numbered, legacy) = {
        let mut s = Store::create(&dir_num.0.join("books-data"), Currency::USD).unwrap();
        s.add_account("1000", "Checking", AccountType::Asset, None, false)
            .unwrap();
        let client = s.add_customer("Harbor Coffee").unwrap();
        let fields = InvoiceFields {
            number: None,
            terms: Some(Terms::parse("Net 30").unwrap()),
            bill_to: Some(PartySnapshot {
                name: "Harbor Coffee Roasters, Inc.".into(),
                address: Some("455 Wharf Street\nPortland, OR 97209".into()),
                email: Some("ap@harbor.example".into()),
                phone: Some("503-555-0100".into()),
                contact: Some("Ana Reyes".into()),
                billing_address: None,
                shipping_address: Some("Dock 4, Harbor Road".into()),
                billing_email: None,
            }),
            seller: None,
            customer_ref: Some("PO-4471".into()),
            memo: Some("Thank you for the quick turnaround.".into()),
        };
        let lines = vec![inv_line("Consulting", 50_000)];
        let preview = s
            .preview_invoice(
                client,
                d(2026, 3, 1),
                d(2026, 3, 31),
                lines.clone(),
                fields.clone(),
            )
            .unwrap();
        let fields = InvoiceFields {
            number: preview.number.clone(),
            ..fields
        };
        let page = ledger_package::issued_invoice_document(
            s.ledger(),
            &ledger_core::settings::Company::default(),
            &preview.invoice,
        )
        .unwrap();
        let pdf = ledger_import::invoice_pdf(&page).unwrap();
        let (numbered, _, _) = s
            .create_invoice_issued(client, d(2026, 3, 1), d(2026, 3, 31), lines, fields, pdf)
            .unwrap();
        let legacy = s
            .create_invoice(
                client,
                d(2026, 3, 2),
                d(2026, 4, 1),
                vec![inv_line("Support", 8_000)],
            )
            .unwrap();
        (numbered, legacy)
    };
    let books = inv_load(&dir_num.0);
    let number = books
        .ledger
        .get_invoice(numbered)
        .unwrap()
        .number
        .clone()
        .expect("issued invoice numbered");
    let facts =
        ledger_gui::pages::invoices::details(&books.ledger, ledger_core::DocRef::Invoice(numbered));
    let get = |label: &str| {
        facts
            .iter()
            .find(|(l, _)| *l == label)
            .map(|(_, v)| v.clone())
    };
    assert_eq!(get("Number").as_deref(), Some(number.as_str()));
    assert_eq!(get("Terms").as_deref(), Some("Net 30"));
    assert_eq!(get("PO").as_deref(), Some("PO-4471"));
    assert_eq!(
        get("Bill to").as_deref(),
        Some(
            "Harbor Coffee Roasters, Inc., Ana Reyes, 455 Wharf Street, Portland, OR 97209, 503-555-0100, ap@harbor.example"
        )
    );
    assert_eq!(get("Ship to").as_deref(), Some("Dock 4, Harbor Road"));
    assert_eq!(
        get("Memo").as_deref(),
        Some("Thank you for the quick turnaround.")
    );

    let (view, vcx) = gpui_support::open_app(cx, books.clone(), size(px(1200.0), px(1200.0)));
    show_route(&view, vcx, "inv-numbered", Route::Invoice(numbered));
    assert!(gpui_support::bounds(vcx, "invoice-details").is_some());
    assert!(gpui_support::bounds(vcx, "invoice-pdf-save").is_some());
    assert!(gpui_support::bounds(vcx, "invoice-issued-save").is_some());
    let num_tree = gpui_support::a11y_tree(vcx);
    assert!(num_tree.has_label_containing(&number));

    show_route(&view, vcx, "inv-numbered", Route::Receivables);
    let list_tree = gpui_support::a11y_tree(vcx);
    assert!(list_tree.has_label_containing(&number));
    assert!(list_tree.has_label_containing(&format!("Invoice {legacy}")));

    show_route(&view, vcx, "inv-numbered", Route::Invoice(legacy));
    assert!(gpui_support::bounds(vcx, "invoice-details").is_none());
    assert!(gpui_support::bounds(vcx, "invoice-pdf-save").is_some());
    assert!(gpui_support::bounds(vcx, "invoice-issued-save").is_none());
    close_window(vcx);
}

// ---- Sidenav scale variants (tests/sidenav.rs) ----

fn sidenav_today() -> NaiveDate {
    d(2026, 10, 22)
}

fn usd(c: i64) -> Money {
    Money::new(Decimal::new(c, 2), Currency::USD)
}

fn build_sidenav_books() -> (tempfile::TempDir, Vec<Arc<Books>>) {
    let dir = tempfile::Builder::new()
        .prefix("wb-gpui-compat-sidenav-")
        .tempdir()
        .expect("tempdir");
    std::fs::write(dir.path().join(ledger_store::root::MARKER_FILE), b"").unwrap();
    let book_dir = dir.path().join("books").join("wanderland");
    std::fs::create_dir_all(&book_dir).unwrap();
    {
        let mut s = Store::create(&book_dir, Currency::USD).unwrap();
        let mut add = |code: &str, ty| s.add_account(code, code, ty, None, false).unwrap();
        let cash = add("1000", AccountType::Asset);
        let capital = add("3000", AccountType::Equity);
        let rent = add("6000", AccountType::Expense);
        for i in 0..110i64 {
            let (dr, cr) = if i == 0 {
                (cash, capital)
            } else {
                (rent, cash)
            };
            let e = s.create_entry(d(2026, 1, 1), "test").unwrap();
            s.add_line(e, dr, Side::Debit, usd(100 + i)).unwrap();
            s.add_line(e, cr, Side::Credit, usd(100 + i)).unwrap();
            s.attach_receipt(
                Some(e),
                "r.pdf",
                "application/pdf",
                format!("%PDF {i}").as_bytes(),
                None,
            )
            .unwrap();
            s.post_entry(e).unwrap();
        }
    }
    let load_book = || {
        data::load_once(&Source {
            data_dir: book_dir.clone(),
            today: Some(sidenav_today()),
        })
        .unwrap()
    };
    let with_disk = |disk: DiskCheck| -> Arc<Books> {
        let mut b = load_book();
        b.integrity.disk = disk;
        Arc::new(b)
    };
    let mut damaged = load_book();
    damaged.integrity.file_failures = vec![(3, "missing".into()), (9, "hash differs".into())];

    let tabs = vec![
        Arc::new(load_book()),
        with_disk(DiskCheck::Behind {
            applied: 550,
            journal: 559,
        }),
        with_disk(DiskCheck::Ahead {
            applied: 561,
            journal: 559,
        }),
        with_disk(DiskCheck::Missing),
        with_disk(DiskCheck::Differs("the entries table differs".into())),
        with_disk(DiskCheck::Unreadable(
            "database disk image is malformed".into(),
        )),
        Arc::new(damaged),
    ];
    (dir, tabs)
}

const FOOTER_TAGS: [&str; 7] = [
    "Healthy",
    "Behind",
    "Ahead",
    "Missing",
    "Differs",
    "Unreadable",
    "Damaged",
];

fn check_sidenav_clear(
    cx: &mut VisualTestContext,
    compact: bool,
    pt_h: f32,
    tag: &str,
) -> Result<(), String> {
    let sidebar = gpui_support::require_bounds(cx, "sidebar");
    let expected_w = if compact { RAIL_W } else { SIDEBAR_W };
    if sidebar.size.width != px(expected_w) {
        return Err(format!(
            "{tag}: sidebar width mismatch: {:?}",
            sidebar.size.width
        ));
    }
    let view = gpui_support::require_bounds(cx, "sidebar-links");
    let toggle = gpui_support::require_bounds(cx, "theme-toggle");
    let integrity = gpui_support::require_bounds(cx, "integrity");
    if view.bottom() > toggle.top() + px(0.5) {
        return Err(format!(
            "{tag}: sidebar-links {view:?} overlaps footer {toggle:?}"
        ));
    }
    if integrity.bottom() > px(pt_h + 0.5) {
        return Err(format!(
            "{tag}: integrity footer {integrity:?} overflows height {pt_h}"
        ));
    }

    let scrolls = gpui_support::bounds(cx, "nav-more-up").is_some()
        || gpui_support::bounds(cx, "nav-more-down").is_some();
    let mut whole = 0usize;
    for s in Section::ALL {
        let sel = format!("nav-{}", section_key(s));
        let r = gpui_support::require_bounds(cx, &sel);
        let top = r.top().max(view.top());
        let bot = r.bottom().min(view.bottom());
        if bot > top && bot > toggle.top() + px(0.5) {
            return Err(format!(
                "{tag}: {sel} visible bottom {bot:?} reaches footer {toggle:?}"
            ));
        }
        let is_whole = r.top() >= view.top() - px(0.5) && r.bottom() <= view.bottom() + px(0.5);
        if is_whole {
            whole += 1;
        } else if !scrolls {
            return Err(format!(
                "{tag}: {sel} at {r:?} cut off without scroll chevron in {view:?}"
            ));
        }
    }
    if whole == 0 {
        return Err(format!(
            "{tag}: no section link fits whole in {view:?} (footer {toggle:?})"
        ));
    }
    Ok(())
}

fn assert_sidenav_clear(cx: &mut VisualTestContext, compact: bool, pt_h: f32, tag: &str) {
    if let Err(msg) = check_sidenav_clear(cx, compact, pt_h, tag) {
        panic!("{msg}");
    }
}

fn check_sidenav_scale(cx: &mut TestAppContext, scale: f32) {
    let (_dir, tabs) = build_sidenav_books();
    let (view, vcx) = gpui_support::open_tabs(cx, tabs, size(px(1440.0), px(920.0)));
    gpui_support::go(&view, vcx, Route::Projects);
    let mut failures = Vec::new();

    for (tab_idx, footer) in FOOTER_TAGS.iter().enumerate() {
        view.update(vcx, |app, cx| {
            app.activate(tab_idx, cx);
            app.go(Route::Projects, cx);
        });
        vcx.run_until_parked();

        for (w, compact) in [(1440.0_f32, false), (900.0_f32, true)] {
            for px_h in (300..=920).step_by(20) {
                let pt_h = px_h as f32 / scale;
                gpui_support::resize_scaled(vcx, w, pt_h, scale);
                let tag = format!("{footer} w={w} {px_h}px @{scale} (pt_h={pt_h:.1})");
                if let Err(msg) = check_sidenav_clear(vcx, compact, pt_h, &tag) {
                    failures.push(msg);
                }
                if scale == 1.0
                    && px_h >= 519
                    && (gpui_support::bounds(vcx, "nav-more-up").is_some()
                        || gpui_support::bounds(vcx, "nav-more-down").is_some())
                {
                    failures.push(format!("{tag}: links must not scroll at >=519px @1x"));
                }
            }
        }
    }
    close_window(vcx);
    assert!(
        failures.is_empty(),
        "{} sidenav failures @{scale}:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[gpui::test]
fn no_link_is_ever_under_the_footer_at_scale_1(cx: &mut TestAppContext) {
    check_sidenav_scale(cx, 1.0);
}

#[gpui::test]
fn no_link_is_ever_under_the_footer_at_scale_1_25(cx: &mut TestAppContext) {
    check_sidenav_scale(cx, 1.25);
}

#[gpui::test]
fn no_link_is_ever_under_the_footer_at_scale_1_5(cx: &mut TestAppContext) {
    check_sidenav_scale(cx, 1.5);
}

#[gpui::test]
fn no_link_is_ever_under_the_footer_at_scale_2(cx: &mut TestAppContext) {
    check_sidenav_scale(cx, 2.0);
}

/// Owner's 1479x519 window and folded integrity hover tooltips at scale 1 and 1.25.
#[gpui::test]
fn at_1479x519_every_link_shows_unscrolled_and_folded_hover_shows_checks(cx: &mut TestAppContext) {
    let (_dir, tabs) = build_sidenav_books();
    let (view, vcx) = gpui_support::open_tabs(cx, tabs, size(px(1479.0), px(519.0)));
    gpui_support::go(&view, vcx, Route::Projects);

    // At 1479x519 @1.0: every link fits unscrolled and >=22px tall across every footer state.
    for (tab_idx, footer) in FOOTER_TAGS.iter().enumerate() {
        view.update(vcx, |app, cx| {
            app.activate(tab_idx, cx);
            app.go(Route::Projects, cx);
        });
        gpui_support::resize_scaled(vcx, 1479.0, 519.0, 1.0);
        let tag = format!("{footer} @1.0 1479x519");
        assert!(
            gpui_support::bounds(vcx, "nav-more-up").is_none()
                && gpui_support::bounds(vcx, "nav-more-down").is_none(),
            "{tag}: links must not scroll"
        );
        assert!(
            gpui_support::bounds(vcx, "check-0").is_none(),
            "{tag}: integrity card should fold at 519px"
        );
        assert_sidenav_clear(vcx, false, 519.0, &tag);
        for s in Section::ALL {
            let sel = format!("nav-{}", section_key(s));
            let b = gpui_support::require_bounds(vcx, &sel);
            assert!(b.size.height >= px(22.0), "{tag}: {sel} too tight: {b:?}");
        }
    }

    // Folded card hover tooltip at scale 1.0 and 1.25 for healthy, differs, unreadable, damaged.
    for (tab_idx, expected) in [
        (
            0usize,
            [
                "Journal chain verified",
                "Database matches journal",
                "110 files verified",
            ],
        ),
        (
            4usize,
            [
                "Journal chain verified",
                "Database differs",
                "110 files verified",
            ],
        ),
        (
            5usize,
            [
                "Journal chain verified",
                "Database unreadable",
                "110 files verified",
            ],
        ),
        (
            6usize,
            [
                "Journal chain verified",
                "Database matches journal",
                "2 files damaged",
            ],
        ),
    ] {
        view.update(vcx, |app, cx| {
            app.activate(tab_idx, cx);
            app.go(Route::Projects, cx);
        });
        for scale in [1.0_f32, 1.25_f32] {
            gpui_support::resize_scaled(vcx, 1479.0 / scale, 519.0 / scale, scale);
            let status_b = gpui_support::require_bounds(vcx, "live-status");
            vcx.simulate_mouse_move(status_b.center(), None, gpui::Modifiers::none());
            vcx.executor().advance_clock(Duration::from_millis(600));
            vcx.run_until_parked();
            gpui_support::require_bounds(vcx, "status-tooltip");
            let tip_tree = gpui_support::a11y_tree(vcx);
            let tip_label = tip_tree
                .by_element_id("status-tooltip")
                .and_then(|n| n.label.as_deref())
                .unwrap_or("");
            for c in expected {
                assert!(
                    tip_label.contains(c),
                    "tab {tab_idx} @{scale}: tooltip missing `{c}`: {tip_label:?}"
                );
            }
        }
    }
    close_window(vcx);
}
