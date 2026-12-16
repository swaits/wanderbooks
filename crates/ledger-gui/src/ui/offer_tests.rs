//! `books.show` is an offer: the viewer keeps its place until View is
//! clicked. Offscreen, demo books in a temp root; never the live books.

use super::app::{Launch, WbApp};
use super::connect_tests::{known, roster_of};
use super::lifecycle::Kept;
use super::lifecycle_tests::{Fake, click, root_with, source, window};
use crate::nav::Route;
use gpui::{Entity, TestAppContext, VisualTestContext, px, size};
use ledger_store::ops::ViewerTarget as T;
use std::sync::Arc;

/// Everything a person's place is made of, as one comparable string.
fn place(v: &WbApp, i: usize) -> String {
    let t = &v.tabs()[i];
    format!(
        "{:?}|{}|{}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{}",
        t.nav.current,
        t.nav.can_back(),
        t.nav.can_forward(),
        t.pages.report_range,
        t.pages.account_range,
        t.pages.reports.columns,
        t.pages.reports.compare,
        t.pages.transactions.filter,
        t.scroll.offset(),
        v.active,
    )
}

/// One of each kind of target the demo books can honour, and some they can't.
fn targets(b: &crate::books::Books) -> Vec<T> {
    let pages = "overview cash profit transactions reports accounts assets parties projects documents company journal";
    let reports = "profit_and_loss balance_sheet cash_flow members_equity trial_balance general_ledger tax_summary vendor_1099 ar_aging ap_aging fixed_asset_register";
    let mut all: Vec<T> = pages
        .split(' ')
        .map(|p| T::Page { page: p.into() })
        .collect();
    all.extend(reports.split(' ').map(|r| T::Report {
        report: r.into(),
        start: Some("2026-01-01".into()),
        end: Some("2026-02-28".into()),
        columns: Some("month".into()),
        compare: None,
    }));
    for id in 1..4 {
        all.push(T::Entry { entry_id: id });
        all.push(T::Asset { asset_id: id });
        all.push(T::Party { party_id: id });
        all.push(T::Project {
            class_id: id as u32,
        });
        all.push(T::Reconciliation { id });
        all.push(T::Document { attachment_id: id });
    }
    all.push(T::Account {
        code: "1000".into(),
        start: None,
        end: None,
    });
    all.push(T::Search {
        query: "Checking".into(),
    });
    all.retain(|t| crate::show::resolve(b, t.clone()).is_some());
    all
}

fn shown(_view: &Entity<WbApp>, cx: &mut VisualTestContext, sel: &'static str) -> bool {
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
    cx.debug_bounds(sel).is_some()
}

#[gpui::test]
fn books_show_keeps_the_place_until_view_is_clicked(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = root_with(dir.path(), &["acme", "beta"]);
    let kept = Kept::in_memory([(crate::app::open_key(&root), "acme,beta".to_string())]);
    let launch = Launch::Start(crate::app::Start::Restore {
        root: root.clone(),
        fallback: source(&root, "acme"),
    });
    let owner: Arc<dyn crate::owner::Owner> = Fake::serving(roster_of(&["acme", "beta"]));
    let (view, cx) = window(app, launch, Some(owner), kept);
    known(&view, cx);
    cx.simulate_resize(size(px(1440.0), px(920.0)));

    // A place worth keeping: a report mid-way, with a history behind it.
    view.update(cx, |v, cx| {
        v.go(Route::Journal, cx);
        let t = v.tab_mut().unwrap();
        t.show(T::Report {
            report: "balance_sheet".into(),
            start: Some("2026-01-01".into()),
            end: Some("2026-02-28".into()),
            columns: Some("month".into()),
            compare: Some("prior_year".into()),
        });
    });
    let before = view.read_with(cx, |v, _| place(v, 0));
    let data = source(&root, "acme").data_dir;

    // The real path: a request written to the books' ops, read by the
    // loader, arriving as Update::Show in this tab's pump.
    ledger_store::ops::request(
        &data,
        T::Page {
            page: "documents".into(),
        },
    )
    .unwrap();
    super::lifecycle_tests::until(cx, "the offer arrives", |cx| {
        std::thread::sleep(std::time::Duration::from_millis(20));
        view.update(cx, |v, cx| {
            v.pump(cx);
            v.tab().unwrap().offer.is_some()
        })
    });
    assert_eq!(
        view.read_with(cx, |v, _| place(v, 0)),
        before,
        "an offer moved the viewer"
    );
    assert!(shown(&view, cx, "view-offer"));
    let b = cx.debug_bounds("view-offer").unwrap();
    assert_eq!(cx.debug_bounds("top-bar").unwrap().size.height, px(52.0));
    assert!(b.size.height <= px(52.0));

    // Refreshed numbers still arrive in place, the offer unmoved.
    view.update(cx, |v, cx| {
        v.tab_mut().unwrap().pump();
        cx.notify();
    });
    assert_eq!(view.read_with(cx, |v, _| place(v, 0)), before);

    // A later request replaces it (one pending), an invalid one doesn't.
    view.update(cx, |v, _| {
        let t = v.tab_mut().unwrap();
        t.offer(T::Page {
            page: "nowhere".into(),
        });
        t.offer(T::Page {
            page: "cash".into(),
        });
        t.offer(T::Party { party_id: 999_999 });
        assert_eq!(t.offer.as_ref().unwrap().label, "Cash");
    });
    assert_eq!(view.read_with(cx, |v, _| place(v, 0)), before);

    // Phone width: still one fixed-height bar, the button inside the window.
    cx.simulate_resize(size(px(360.0), px(400.0)));
    assert!(shown(&view, cx, "view-offer"));
    let b = cx.debug_bounds("view-offer").unwrap();
    assert!(b.right() <= px(360.0) && b.origin.x >= px(0.0), "{b:?}");
    assert_eq!(cx.debug_bounds("top-bar").unwrap().size.height, px(52.0));
    cx.simulate_resize(size(px(1440.0), px(920.0)));

    // Dismiss drops it with no move.
    assert!(shown(&view, cx, "view-dismiss"));
    click(cx, "view-dismiss");
    assert!(view.read_with(cx, |v, _| v.tab().unwrap().offer.is_none()));
    assert_eq!(view.read_with(cx, |v, _| place(v, 0)), before);

    // View opens it, as a step Back undoes.
    view.update(cx, |v, _| {
        v.tab_mut().unwrap().offer(T::Page {
            page: "cash".into(),
        })
    });
    assert!(shown(&view, cx, "view-offer"));
    click(cx, "view-offer");
    assert_eq!(
        view.read_with(cx, |v, _| v.route().cloned()),
        Some(Route::Cash)
    );
    assert!(view.read_with(cx, |v, _| v.tab().unwrap().offer.is_none()));
    view.update(cx, |v, cx| v.back(cx));
    assert!(matches!(
        view.read_with(cx, |v, _| v.route().cloned()),
        Some(Route::Reports(_))
    ));

    // A background tab keeps its own offer, unmoved, until it is front.
    view.update(cx, |v, _| {
        v.tabs[1].offer(T::Page {
            page: "journal".into(),
        });
    });
    let other = view.read_with(cx, |v, _| place(v, 1));
    view.update(cx, |v, cx| v.pump(cx));
    assert_eq!(view.read_with(cx, |v, _| place(v, 1)), other);
    assert!(view.read_with(cx, |v, _| v.tabs()[1].offer.is_some()));
    assert!(view.read_with(cx, |v, _| v.tabs()[0].offer.is_none()));
}

#[gpui::test]
fn a_thousand_offers_of_every_kind_move_nothing(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = root_with(dir.path(), &["acme"]);
    let launch = Launch::Start(crate::app::Start::Only(source(&root, "acme")));
    let (view, cx) = window(app, launch, None, Kept::default());
    super::lifecycle_tests::until(cx, "the books load", |cx| {
        view.update(cx, |v, cx| {
            v.pump(cx);
            v.tab().is_some_and(|t| t.books.is_some())
        })
    });
    view.update(cx, |v, cx| v.go(Route::Journal, cx));
    let before = view.read_with(cx, |v, _| place(v, 0));
    let all = view.read_with(cx, |v, _| targets(v.tab().unwrap().books.as_ref().unwrap()));
    let kinds: std::collections::HashSet<_> =
        all.iter().map(|t| std::mem::discriminant(t)).collect();
    eprintln!("offer kinds {} targets {}", kinds.len(), all.len());
    assert!(kinds.len() >= 8, "too few kinds resolve: {}", kinds.len());
    view.update(cx, |v, _| {
        let t = v.tab_mut().unwrap();
        for i in 0..1000 {
            t.offer(all[i % all.len()].clone());
            assert!(t.offer.is_some());
        }
    });
    assert_eq!(
        view.read_with(cx, |v, _| place(v, 0)),
        before,
        "1000 offers moved the viewer"
    );
    // View of each lands on its resolver's route, safely.
    for target in &all {
        let want = view.read_with(cx, |v, _| {
            crate::show::resolve(v.tab().unwrap().books.as_ref().unwrap(), target.clone())
                .unwrap()
                .route
        });
        view.update(cx, |v, _| {
            let t = v.tab_mut().unwrap();
            t.offer(target.clone());
            t.view();
            assert_eq!(t.nav.current, want);
        });
    }
}
