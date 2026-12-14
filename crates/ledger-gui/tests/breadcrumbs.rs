//! The breadcrumb links back up: every crumb but the page you're on goes
//! where it names.
//!
//! ```text
//! GOAL: from Parties › Tobin Harlow, clicking "Parties" goes back to the
//!       directory; deeper trails link each level.
//! SOURCE: DECISION (owner, 2026-10-16: "I should be able to click
//!         parties and it takes me back there ... when it goes deeper").
//! INVARIANTS: palette::crumbs 1-3, and
//!   4. Clicking a crumb goes to its route (a history step, so Back
//!      returns).
//! ```
//!
//! Pure model checks (`crumbs_link_every_level_but_the_last`) run by default;
//! UI navigation checks run under `gpui-tests` (`tests/gpui_shell.rs` also
//! covers Entry breadcrumbs and narrow 360x400 truncation).

#[cfg(feature = "gpui-tests")]
#[path = "support/gpui.rs"]
mod gpui_support;

use ledger_gui::nav::{ReportKind, Route, Section};
use ledger_gui::palette::{crumbs, describe};
use ledger_gui::{Source, data};

/// A test's dir, removed when the test ends, pass or panic.
struct TestDir(std::path::PathBuf);

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The demo books, kept while the guard lives.
fn demo(tag: &str) -> (TestDir, Source) {
    let dir = std::env::temp_dir().join(format!("ledger-gui-crumbs-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let today = chrono::NaiveDate::from_ymd_opt(2026, 10, 12).unwrap();
    ledger_gui::demo::build(&dir, today).unwrap();
    let source = Source {
        data_dir: dir.join("books-data"),
        today: Some(today),
    };
    (TestDir(dir), source)
}

/// INVARIANTS 1-3 on every kind of page in the demo books.
#[test]
fn crumbs_link_every_level_but_the_last() {
    let (_dir, source) = demo("unit");
    let b = data::load_once(&source).unwrap();
    let party = b.ledger.parties().next().unwrap().id;
    let rec = b.reconciliations.first().expect("the demo reconciles");
    let entry = b.entries.first().unwrap().id;
    let mut routes = vec![
        Route::Party(party),
        Route::Project(b.ledger.list_classes()[0].id),
        Route::Reconciliation(rec.id),
        Route::Entry(entry),
        Route::Reports(ReportKind::ProfitAndLoss),
        Route::Reports(ReportKind::BalanceSheet),
    ];
    routes.extend(Section::ALL.iter().map(|s| s.home()));
    for r in &routes {
        let c = crumbs(Some(&b), r);
        assert_eq!(c[0].0, r.section().title(), "{r:?}");
        assert!(c.last().unwrap().1.is_none(), "{r:?}: the page you're on");
        for (_, to) in &c {
            assert_ne!(to.as_ref(), Some(r), "{r:?} links to itself");
        }
        // Every crumb above is a link, except one naming this very page
        // (Reports on Profit and loss, the Reports section's home).
        for (i, (_, to)) in c[..c.len() - 1].iter().enumerate() {
            let home_here = i == 0 && r.section().home() == *r;
            assert_eq!(to.is_some(), !home_here, "{r:?}: crumb {i}");
        }
        let here = describe(&b, r);
        if !here.is_empty() {
            assert_eq!(c.last().unwrap().0, here);
        }
    }
    assert_eq!(
        crumbs(Some(&b), &Route::Party(party)),
        [
            ("Parties".to_string(), Some(Route::Parties)),
            (b.party_label(party), None),
        ]
    );
    // A reconciliation sits under its account.
    let account = Route::Account(rec.account_id);
    let c = crumbs(Some(&b), &Route::Reconciliation(rec.id));
    assert_eq!(c.len(), 3);
    assert_eq!(c[0].1, Some(Route::Accounts));
    assert_eq!(c[1], (describe(&b, &account), Some(account)));
    // A section's own page is one crumb, not a link.
    assert_eq!(
        crumbs(Some(&b), &Route::Parties),
        [("Parties".to_string(), None)]
    );
    // P&L is the Reports section's home, so "Reports" there isn't a link.
    assert_eq!(
        crumbs(Some(&b), &Route::Reports(ReportKind::ProfitAndLoss))[0].1,
        None
    );
}

/// INVARIANT 4, through the GPUI top bar.
#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn clicking_a_crumb_goes_there(cx: &mut gpui::TestAppContext) {
    let (_dir, books) = gpui_support::demo_books();
    let rec = books
        .reconciliations
        .first()
        .expect("demo reconciles")
        .clone();
    let account_label = describe(&books, &Route::Account(rec.account_id));
    let (view, cx) = gpui_support::open_route(
        cx,
        books.clone(),
        Route::Reconciliation(rec.id),
        gpui::size(gpui::px(1280.0), gpui::px(900.0)),
    );

    let tree = gpui_support::a11y_tree(cx);
    let accounts_crumb = tree.by_element_id("crumb-0").expect("section crumb");
    assert_eq!(accounts_crumb.role, "Link");
    assert_eq!(accounts_crumb.label.as_deref(), Some("Accounts"));
    let account_crumb = tree.by_element_id("crumb-1").expect("account crumb");
    assert_eq!(account_crumb.role, "Link");
    assert_eq!(account_crumb.label.as_deref(), Some(account_label.as_str()));

    // The crumb sits in the top bar, to the right of the sidebar.
    let sidebar = gpui_support::require_bounds(cx, "sidebar");
    let crumb0_bounds = gpui_support::require_bounds(cx, "crumb-0");
    assert!(
        crumb0_bounds.left() >= sidebar.right(),
        "crumb-0 {crumb0_bounds:?} must be right of sidebar {sidebar:?}"
    );

    // Clicking the middle crumb goes to the account.
    gpui_support::click(cx, "crumb-1");
    assert_eq!(
        gpui_support::route(&view, cx),
        Route::Account(rec.account_id)
    );

    // Clicking the root crumb goes to Accounts (not the sidebar link).
    gpui_support::click(cx, "crumb-0");
    assert_eq!(gpui_support::route(&view, cx), Route::Accounts);

    // INVARIANT 4: clicking a crumb pushes history, so mouse Back returns.
    gpui_support::mouse_back(cx, "top-bar");
    assert_eq!(
        gpui_support::route(&view, cx),
        Route::Account(rec.account_id)
    );
    gpui_support::mouse_back(cx, "top-bar");
    assert_eq!(
        gpui_support::route(&view, cx),
        Route::Reconciliation(rec.id)
    );
}
