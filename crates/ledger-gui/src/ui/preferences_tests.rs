//! The GPUI viewer's kept preferences, offscreen: temp roots of demo books
//! and temp preferences files. Never the live books or preferences.

use super::app::{Launch, WbApp};
use super::lifecycle::{Kept, parse_map, write_map};
use super::lifecycle_tests::{Fake, root_with, source, until, window};
use super::preferences::SAVE_EVERY;
use super::scheme_menu;
use super::theme::Mode;
use crate::app::{Start, active_key, company_key, open_key};
use crate::nav::{ReportKind, Route};
use crate::pages::reports::{Columns, Compare, Range};
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

#[derive(Default)]
struct Storage(BTreeMap<String, String>);

impl eframe::Storage for Storage {
    fn get_string(&self, key: &str) -> Option<String> {
        self.0.get(key).cloned()
    }
    fn set_string(&mut self, key: &str, value: String) {
        self.0.insert(key.to_string(), value);
    }
    fn remove_string(&mut self, key: &str) {
        self.0.remove(key);
    }
    fn flush(&mut self) {}
}

fn restore(root: &Path) -> Launch {
    Launch::Start(Start::Restore {
        root: root.to_path_buf(),
        fallback: source(root, "acme"),
    })
}

fn loaded(view: &Entity<WbApp>, cx: &mut VisualTestContext) {
    until(cx, "the books load or fail", |cx| {
        view.update(cx, |v, cx| {
            v.pump(cx);
            v.tabs().iter().all(|t| !t.loading())
        })
    });
}

/// What the egui viewer writes after starting over `kv`: what it read.
fn egui_reads_and_writes(root: &Path, kv: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let ctx = egui::Context::default();
    let mut app = crate::app::App::start_with(
        &ctx,
        &|k| kv.get(k).cloned(),
        Start::Restore {
            root: root.to_path_buf(),
            fallback: source(root, "acme"),
        },
    );
    let mut out = Storage(kv.clone());
    eframe::App::save(&mut app, &mut out);
    out.0
}

fn pairs(list: &[(String, &str)]) -> BTreeMap<String, String> {
    list.iter()
        .map(|(k, v)| (k.clone(), v.to_string()))
        .collect()
}

/// Everything the egui viewer keeps, two companies, and its hidden keys.
fn legacy(root: &Path) -> BTreeMap<String, String> {
    let dir = |id: &str| source(root, id).data_dir;
    let key = |id: &str, thing: &str| company_key(&dir(id), thing);
    pairs(&[
        (open_key(root), "acme,beta"),
        (active_key(root), "beta"),
        (key("acme", "page"), "reports:balance-sheet"),
        (key("acme", "range"), "custom:2026-01-05..2026-02-20"),
        (key("acme", "columns"), "quarter"),
        (key("acme", "compare"), "prior-year"),
        (key("beta", "page"), "parties"),
        (key("beta", "range"), "last-year"),
        (key("beta", "columns"), "month"),
        (key("beta", "compare"), "prior-period"),
        ("scheme".into(), "Catppuccin/Mocha"),
        ("scheme_filter".into(), "Dark"),
        ("dark".into(), "true"),
        ("dock_open".into(), "false"),
        ("dock_agent".into(), "codex"),
        ("first_connect_done".into(), "1"),
        (
            "window".into(),
            "(inner_size_points:Some((x:900.0,y:700.0)))",
        ),
        ("egui".into(), "(\"a\":\n\"b\")"),
        ("open_companies".into(), "old"),
    ])
}

#[gpui::test]
fn what_egui_kept_comes_back_and_goes_back_to_egui(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = root_with(dir.path(), &["acme", "beta"]);
    let path = dir.path().join("viewer.ron");
    let was = legacy(&root);
    std::fs::write(&path, write_map(&was)).unwrap();
    let (view, cx) = window(cx, restore(&root), None, Kept::load(Some(path.clone())));
    loaded(&view, cx);
    view.read_with(cx, |v, _| {
        assert_eq!((v.tabs().len(), v.active()), (2, 1));
        let a = &v.tabs()[0];
        assert_eq!(a.nav.current, Route::Reports(ReportKind::BalanceSheet));
        let d = |m, d| chrono::NaiveDate::from_ymd_opt(2026, m, d).unwrap();
        assert_eq!(a.pages.report_range, Range::Custom(d(1, 5), d(2, 20)));
        assert_eq!(a.pages.reports.columns, Columns::Quarter);
        assert_eq!(a.pages.reports.compare, Compare::PriorYear);
        let b = &v.tabs()[1];
        assert_eq!(b.nav.current, Route::Parties);
        assert_eq!(b.pages.report_range, Range::LastYear);
        assert_eq!(v.mode(), Mode::Dark);
        assert_eq!(v.nav_ui().schemes().scheme_key(), "Catppuccin/Mocha");
    });
    view.update(cx, |v, cx| {
        v.save(cx);
    });
    let now = parse_map(&std::fs::read_to_string(&path).unwrap()).unwrap();
    for (k, value) in &was {
        assert_eq!(now.get(k), Some(value), "{k}");
    }
    let acme = source(&root, "acme").data_dir;
    assert!(now.contains_key(&company_key(&acme, "identity")));
    assert!(now.contains_key(&company_key(&acme, "name")));

    // Changed here, read by the egui viewer as changed.
    view.update(cx, |v, cx| {
        v.activate(0, cx);
        v.go(Route::Journal, cx);
        let t = v.tab_mut().unwrap();
        t.pages.report_range = Range::AllTime;
        t.pages.reports.columns = Columns::Year;
        t.pages.reports.compare = Compare::None;
        scheme_menu::choose(v, scheme_menu::own(false), cx);
        v.save(cx);
    });
    let now = parse_map(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(now[&company_key(&acme, "page")], "journal");
    assert_eq!(now[&company_key(&acme, "range")], "all-time");
    assert_eq!(now[&company_key(&acme, "columns")], "year");
    assert_eq!(now[&company_key(&acme, "compare")], "none");
    assert_eq!(now[&active_key(&root)], "acme");
    assert_eq!(now["dark"], "false");
    let egui = egui_reads_and_writes(&root, &now);
    assert_eq!(egui, now);

    // A closed tab comes back as it was left, a change not yet saved too.
    view.update(cx, |v, cx| {
        v.tab_mut().unwrap().pages.report_range = Range::ThisQuarter;
        v.close(0, cx);
        v.open_company("acme", cx);
        let t = v.tab().unwrap();
        assert_eq!(t.nav.current, Route::Journal);
        assert_eq!(t.pages.report_range, Range::ThisQuarter);
        assert_eq!(t.pages.reports.columns, Columns::Year);
        // The name is there before the books are.
        assert!(t.books.is_none());
        assert_eq!(t.title(), now[&company_key(&acme, "name")]);
    });
}

#[gpui::test]
fn a_company_of_the_same_id_in_another_root_is_another(cx: &mut TestAppContext) {
    let (one, two) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let a = root_with(one.path(), &["acme"]);
    let b = root_with(two.path(), &["acme"]);
    let a_page = company_key(&source(&a, "acme").data_dir, "page");
    let kept = Kept::in_memory([
        (a_page.clone(), "journal".to_string()),
        (
            company_key(&source(&a, "acme").data_dir, "name"),
            "Kept for A".to_string(),
        ),
    ]);
    let (view, cx) = window(cx, restore(&b), None, kept);
    view.update(cx, |v, cx| {
        let t = v.tab().unwrap();
        assert_eq!(t.nav.current, Route::Overview);
        assert_ne!(t.title(), "Kept for A");
        v.save(cx);
        assert_eq!(v.kept().get(&a_page).as_deref(), Some("journal"));
        let b_page = company_key(&source(&b, "acme").data_dir, "page");
        assert_eq!(v.kept().get(&b_page).as_deref(), Some("overview"));
    });
}

#[gpui::test]
fn other_books_under_the_id_drop_the_state_and_a_rename_keeps_it(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = root_with(dir.path(), &["acme", "beta"]);
    let acme = source(&root, "acme").data_dir;
    let beta = source(&root, "beta").data_dir;
    // beta's identity is its books' own; only its name is out of date.
    let real = crate::data::load_once(&source(&root, "beta")).unwrap();
    let kept = Kept::in_memory([
        (open_key(&root), "acme,beta".to_string()),
        (company_key(&acme, "page"), "journal".to_string()),
        (company_key(&acme, "range"), "all-time".to_string()),
        (company_key(&acme, "columns"), "year".to_string()),
        (company_key(&acme, "name"), "Old books".to_string()),
        (company_key(&acme, "identity"), "of other books".to_string()),
        (company_key(&beta, "page"), "journal".to_string()),
        (company_key(&beta, "name"), "Old name".to_string()),
        (
            company_key(&beta, "identity"),
            crate::company::identity_of(&real).unwrap(),
        ),
    ]);
    let (view, cx) = window(cx, restore(&root), None, kept);
    view.read_with(cx, |v, _| assert_eq!(v.tabs()[1].title(), "Old name"));
    loaded(&view, cx);
    view.update(cx, |v, cx| {
        v.save(cx);
        let (a, b) = (&v.tabs()[0], &v.tabs()[1]);
        assert_eq!(a.nav.current, Route::Overview);
        assert_eq!(a.pages.report_range, Range::default());
        assert_eq!(a.pages.reports.columns, Columns::default());
        assert_eq!(b.nav.current, Route::Journal);
        assert_eq!(b.title(), real.company_name());
        let kept = v.kept();
        assert_eq!(kept.get(&company_key(&acme, "page")).unwrap(), "overview");
        assert_ne!(
            kept.get(&company_key(&acme, "identity")).unwrap(),
            "of other books"
        );
        assert_eq!(kept.get(&company_key(&acme, "name")).unwrap(), a.title());
        assert_eq!(
            kept.get(&company_key(&beta, "name")).unwrap(),
            real.company_name()
        );
    });
}

#[gpui::test]
fn books_that_do_not_load_and_values_not_understood_lose_nothing(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = root_with(dir.path(), &["acme", "beta"]);
    let acme = source(&root, "acme").data_dir;
    let beta = source(&root, "beta").data_dir;
    // acme's books are broken.
    std::fs::write(
        acme.join(ledger_store::store::JOURNAL_FILE),
        "not a journal\n",
    )
    .unwrap();
    let held = [
        (company_key(&acme, "page"), "journal"),
        (company_key(&acme, "range"), "last-month"),
        (company_key(&acme, "identity"), "as kept"),
        (company_key(&acme, "name"), "Acme as known"),
    ];
    let mut was = pairs(&held);
    was.extend(pairs(&[
        (open_key(&root), "acme,beta"),
        (company_key(&beta, "page"), "no such page"),
        (company_key(&beta, "range"), "custom:2026-03-01..2026-01-01"),
        (company_key(&beta, "columns"), "weeks"),
        (company_key(&beta, "compare"), ""),
        ("scheme".into(), "Gone/Scheme"),
        ("scheme_filter".into(), "Sepia"),
    ]));
    let (view, cx) = window(cx, restore(&root), None, Kept::in_memory(was));
    loaded(&view, cx);
    view.update(cx, |v, cx| {
        assert!(v.tabs()[0].error.is_some() && v.tabs()[0].books.is_none());
        assert_eq!(v.tabs()[0].title(), "Acme as known");
        let b = &v.tabs()[1];
        assert_eq!(b.nav.current, Route::Overview);
        assert_eq!(b.pages.report_range, Range::default());
        assert_eq!(b.pages.reports.columns, Columns::default());
        assert_eq!(b.pages.reports.compare, Compare::default());
        assert_eq!(
            v.nav_ui().schemes().scheme_key(),
            scheme_menu::own(false).key()
        );
        v.save(cx);
        for (k, value) in &held {
            assert_eq!(v.kept().get(k).as_deref(), Some(*value), "{k}");
        }
    });
}

#[gpui::test]
fn a_preferences_file_that_cannot_be_read_is_left_alone(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = root_with(dir.path(), &["acme"]);
    let path = dir.path().join("viewer.ron");
    std::fs::write(&path, "not ron").unwrap();
    let (view, cx) = window(cx, restore(&root), None, Kept::load(Some(path.clone())));
    view.update(cx, |v, cx| v.go(Route::Journal, cx));
    cx.executor()
        .advance_clock(SAVE_EVERY + Duration::from_secs(1));
    cx.run_until_parked();
    assert!(cx.simulate_close());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "not ron");
}

#[gpui::test]
fn it_is_written_now_and_then_and_not_after_the_window_let_go(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = root_with(dir.path(), &["acme"]);
    let path = dir.path().join("viewer.ron");
    let (view, cx) = window(cx, restore(&root), None, Kept::load(Some(path.clone())));
    let page = company_key(&source(&root, "acme").data_dir, "page");
    let read = || {
        std::fs::read_to_string(&path)
            .ok()
            .map(|t| parse_map(&t).unwrap())
    };
    let tick = |cx: &mut VisualTestContext| {
        cx.executor()
            .advance_clock(SAVE_EVERY + Duration::from_secs(1));
        cx.run_until_parked();
    };
    view.update(cx, |v, cx| v.go(Route::Journal, cx));
    assert!(read().is_none(), "nothing before the interval");
    tick(cx);
    assert_eq!(read().unwrap()[&page], "journal");
    // Nothing changed: another window's file is not written over.
    std::fs::write(&path, "{\"other\": \"window\"}").unwrap();
    tick(cx);
    assert_eq!(read().unwrap().len(), 1);
    view.update(cx, |v, cx| v.go(Route::Parties, cx));
    assert!(cx.simulate_close());
    assert_eq!(read().unwrap()[&page], "parties");
    tick(cx);
    assert_eq!(read().unwrap()[&open_key(&root)], "acme");
}

#[gpui::test]
fn the_connect_page_opens_by_itself_once(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = root_with(dir.path(), &["acme"]);
    let none = || Fake::serving(super::connect_tests::roster_of(&[]));
    let (view, cx) = window(cx, restore(&root), Some(none()), Kept::default());
    super::connect_tests::known(&view, cx);
    until(cx, "the Connect page", |cx| {
        view.update(cx, |v, cx| {
            v.pump(cx);
            v.route() == Some(&Route::Connect)
        })
    });
    let kept = view.update(cx, |v, cx| {
        v.go(Route::Overview, cx);
        v.pump(cx);
        assert_eq!(v.route(), Some(&Route::Overview));
        v.save(cx);
        v.kept().get("first_connect_done")
    });
    assert_eq!(kept.as_deref(), Some("1"));
}
