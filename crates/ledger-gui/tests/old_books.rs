//! Books an earlier wanderbooks wrote open in the viewer, and every page
//! renders over them, never a panic (BS-entry-4: posted is forever; a
//! figure the books can't compute is said, never guessed).
//!
//! ```text
//! GOAL: the viewer shows books written under older rules, whatever they
//!       hold that the commands now refuse.
//! SOURCE: BS-entry-4; DECISION (P0 review round 4: replay accepts what
//!         main 188c90ea accepted, and derived figures refuse rather than
//!         panic).
//! INVARIANTS:
//!   1. Every journal in ledger-store's tests/fixtures/old-books (written
//!      through main's Store API: dates before 0001 and past 9999 out to
//!      chrono's edges, draft and recurring lines past the line limit up
//!      to Decimal's largest, shares and contributor bases near Decimal's
//!      largest, sub-cent document and payroll lines, statement balances
//!      and an exchange rate past any sense), and one written under the
//!      rules before 2026-10-13 (a draft line on an account that doesn't
//!      exist, a child account of another type, periods that partly
//!      overlap), loads as the viewer loads it (data::load_once).
//!   2. Over each, every page renders: every route the books have ids
//!      for, every report kind over this and last year, all time, and
//!      custom ranges out to chrono's edges, split every way and compared
//!      every way, the
//!      party pages over every period, the asset register and account
//!      registers on chrono's first and last days.
//! ```

#[path = "support/old_books.rs"]
mod old_books_support;

use chrono::NaiveDate;
use egui_kittest::Harness;
use ledger_gui::books::PartyPeriod;
use ledger_gui::nav::{ReportKind, Route};
use ledger_gui::pages::accounts::RegisterRange;
use ledger_gui::pages::reports::{Columns, Compare, Range};
use ledger_gui::{App, Source, data};
use old_books_support::{
    SETTINGS, SHARDS, TODAY, copy_books, d, fixture_dirs, load, old_books, routes, stage, temp,
    write_settings,
};
use std::path::Path;

/// Render `route` (a panic is in its first frame).
fn show(h: &mut Harness<'_, App>, route: Route) {
    h.state_mut().goto(route);
    h.run_steps(1);
}

/// INVARIANTS 1-2, in eight shards run side by side.
#[test]
fn every_page_renders_over_books_an_earlier_version_wrote_0() {
    every_page_renders(0, SHARDS);
}

#[test]
fn every_page_renders_over_books_an_earlier_version_wrote_1() {
    every_page_renders(1, SHARDS);
}

#[test]
fn every_page_renders_over_books_an_earlier_version_wrote_2() {
    every_page_renders(2, SHARDS);
}

#[test]
fn every_page_renders_over_books_an_earlier_version_wrote_3() {
    every_page_renders(3, SHARDS);
}

#[test]
fn every_page_renders_over_books_an_earlier_version_wrote_4() {
    every_page_renders(4, SHARDS);
}

#[test]
fn every_page_renders_over_books_an_earlier_version_wrote_5() {
    every_page_renders(5, SHARDS);
}

#[test]
fn every_page_renders_over_books_an_earlier_version_wrote_6() {
    every_page_renders(6, SHARDS);
}

#[test]
fn every_page_renders_over_books_an_earlier_version_wrote_7() {
    every_page_renders(7, SHARDS);
}

/// Every page over the old books whose index is `shard` mod `of`.
fn every_page_renders(shard: usize, of: usize) {
    let today = d(TODAY.0, TODAY.1, TODAY.2);
    // OLD_BOOKS_ONLY=<parts of names, comma-separated>: only those books
    // (debugging, and mutation runs).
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
        let parties: Vec<_> = books.ledger.parties().map(|p| p.id).collect();
        let accounts: Vec<_> = books.ledger.chart().all().map(|a| a.id).collect();
        let edges = [
            NaiveDate::MIN,
            d(1, 1, 1),
            today,
            d(9999, 12, 31),
            NaiveDate::MAX,
        ];
        let mut h = Harness::builder()
            .with_size(egui::vec2(1280.0, 800.0))
            .build_eframe(|cc| App::with_books(&cc.egui_ctx, books, false, Route::Overview));
        h.run_steps(2);
        for route in routes {
            show(&mut h, route);
        }
        // Every report over the ranges the books' own dates reach (the
        // other presets are today's, the same in any books), split and
        // compared every way.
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
            // The views a report has: split (P&L, balance sheet, cash
            // flow), or compared (those three and the tax summary, on one
            // column), else one.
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
                    [Columns::Month, Columns::Quarter, Columns::Year].map(|c| (c, Compare::None)),
                );
            }
            for range in &ranges {
                for &(columns, compare) in &views {
                    let st = &mut h.state_mut().state_mut().reports;
                    st.range = *range;
                    st.columns = columns;
                    st.compare = compare;
                    show(&mut h, Route::Reports(kind));
                }
            }
        }
        // Every party over every period.
        for period in [
            PartyPeriod::ThisYear,
            PartyPeriod::LastYear,
            PartyPeriod::AllTime,
            PartyPeriod::Year(NaiveDate::MIN.format("%Y").to_string().parse().unwrap()),
            PartyPeriod::Year(0),
            PartyPeriod::Year(10000),
            PartyPeriod::Year(262142),
        ] {
            h.state_mut().state_mut().parties.period = period;
            show(&mut h, Route::Parties);
            for &p in &parties {
                show(&mut h, Route::Party(p));
            }
        }
        // The asset register and account registers at chrono's edges.
        for at in edges {
            h.state_mut().state_mut().assets.as_of = Some(at);
            show(&mut h, Route::Assets);
            h.state_mut().state_mut().accounts.range = RegisterRange::Dates(NaiveDate::MIN, at);
            for &a in &accounts {
                show(&mut h, Route::Account(a));
            }
        }
        eprintln!("{name}: every page rendered");
    }
}

/// A figure the books can't compute is said, never a number: a draft of
/// Decimal's largest lines has no total; a schedule past chrono's last day
/// and a register whose contributor bases are past exact arithmetic are
/// each a Problem in "Needs attention".
#[test]
fn figures_that_cant_be_computed_are_said() {
    let dir = stage("x_draft_max_lines");
    let b = load(&dir);
    let draft = b.entry(1).unwrap();
    assert_eq!(draft.amount, None);
    assert_eq!(
        ledger_gui::fmt::dollars_or(draft.amount),
        "too large to compute"
    );
    assert!(
        b.attention
            .iter()
            .any(|a| a.detail.contains("too large to compute")),
        "{:?}",
        b.attention
    );

    let dir = stage("x_schedule_chrono_end");
    let b = load(&dir);
    let item = b
        .attention
        .iter()
        .find(|a| a.title.starts_with("Amortization schedule"))
        .unwrap_or_else(|| panic!("{:?}", b.attention));
    assert_eq!(item.severity, ledger_gui::books::Severity::Problem);
    assert!(item.title.ends_with("can't be computed"), "{}", item.title);

    let dir = stage("x_tax_basis_max");
    let b = load(&dir);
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
}

/// Books that keep their own settings (written under P1) show them, as
/// the server reads them (plan/served.md P1, Accept; 3.6): never the
/// settings the other old books are viewed with (another name, a July
/// fiscal year, a $25 receipt rule).
#[test]
fn books_that_keep_their_settings_show_them() {
    let dir = stage("p1_record");
    let b = load(&dir);
    assert_eq!(b.settings.company.name, "Fixture Labs LLC");
    assert_eq!(b.settings.company.fiscal_year_start, (1, 1));
    assert_eq!(b.receipt_threshold, rust_decimal::Decimal::ZERO);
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
    // Every new event has its own sentence in the journal page.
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
}

/// Books that keep no settings in their journal show the defaults, as
/// their server reads them (plan 3.6, D-44): no settings file or
/// `config.json` beside them is read, in a data root or not.
#[test]
fn books_that_keep_no_settings_read_no_file_beside_them() {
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
        let b = load(&t);
        assert_eq!(b.settings, defaults, "{tag}");
        assert_ne!(b.receipt_threshold, rust_decimal::Decimal::ZERO, "{tag}");
    }
}

/// BS-statement-5: the classes an earlier version wrote read as projects
/// with the default facts (active, kind not recorded), listed by name,
/// their figures ledger-core's.
#[test]
fn old_books_classes_read_as_projects() {
    let mut seen = 0;
    // Copies of their own: the shards above copy the same fixtures under
    // the fixtures' names, side by side.
    let fixtures = fixture_dirs();
    let copies = fixtures.iter().map(|f| {
        let name = f.file_name().unwrap().to_string_lossy().to_string();
        let t = temp(&format!("projects-{name}"));
        copy_books(f, &t.0.join("books-data"));
        write_settings(&t.0);
        (name, t)
    });
    for (name, dir) in copies {
        let b = data::load_once(&ledger_gui::Source {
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
    // No fixture holds a class: books with the lines an earlier version
    // wrote for one (class.added, a line tagged with it), and nothing more.
    let t = temp("old-class");
    let data = t.0.join("books-data");
    let mut store = ledger_store::Store::create(&data, ledger_core::Currency::USD).unwrap();
    let cash = store
        .add_account("1000", "Cash", ledger_core::AccountType::Asset, None, false)
        .unwrap();
    let rev = store
        .add_account(
            "4000",
            "Sales",
            ledger_core::AccountType::Revenue,
            None,
            false,
        )
        .unwrap();
    let class = store.add_class("Harbor app").unwrap();
    let e = store.create_entry(d(2026, 3, 1), "sale").unwrap();
    let usd =
        |c| ledger_core::Money::new(rust_decimal::Decimal::new(c, 2), ledger_core::Currency::USD);
    store
        .add_line(e, cash, ledger_core::Side::Debit, usd(5000))
        .unwrap();
    store
        .add_line(e, rev, ledger_core::Side::Credit, usd(5000))
        .unwrap();
    store.set_line_class(e, 1, Some(class)).unwrap();
    store.post_entry(e).unwrap();
    let journal = std::fs::read_to_string(data.join(ledger_store::JOURNAL_FILE)).unwrap();
    assert!(!journal.contains("project.set"), "nothing new was written");
    drop(store);
    write_settings(&t.0);
    let b = data::load_once(&ledger_gui::Source {
        data_dir: data,
        today: Some(d(2026, 10, 12)),
    })
    .unwrap();
    let listed = ledger_gui::pages::projects::listed(&b);
    assert_eq!(listed.len(), 1);
    seen += 1;
    assert_eq!(listed[0].name, "Harbor app");
    assert_eq!(listed[0].facts, ledger_core::ProjectFacts::default());
    let t = listed[0].to_date.as_ref().unwrap();
    assert_eq!(t.revenue, rust_decimal::Decimal::new(5000, 2));
    assert_eq!(t.unrecovered_cost, None);
    assert!(seen > 0);
}
