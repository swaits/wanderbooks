//! Headless tests of the practice company's first run and guide, over a
//! fake Owner and synthetic books in a temp data root: never the live
//! books. They prove: the practice id is made by the app, never guessed from
//! a name; a real book never shows the guide; every guide button only
//! prepares a request (the books and the owner are untouched); a fresh
//! book says it is empty, not "all clear".

use super::app::{Launch, WbApp};
use crate::data::Source;
use crate::nav::Route;
use crate::owner::{Agent, FirstRun, Owner, RestorePlan};
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, px, size};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Fake {
    root: PathBuf,
    asked: Mutex<Vec<String>>,
    state: Mutex<FirstRun>,
}

impl Fake {
    fn new(root: &Path, state: FirstRun) -> Arc<Self> {
        Arc::new(Fake {
            root: root.to_path_buf(),
            asked: Mutex::default(),
            state: Mutex::new(state),
        })
    }
    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

impl Owner for Fake {
    fn new_books(&self, id: &str, cur: &str) -> Result<String, String> {
        self.asked.lock().unwrap().push(format!("new {id} {cur}"));
        let dir = self.root.join("books").join(id);
        if dir.exists() {
            return Err("a book with that id already exists".into());
        }
        std::fs::create_dir_all(&dir).unwrap();
        drop(ledger_store::Store::create(&dir, ledger_core::Currency::USD).unwrap());
        self.state.lock().unwrap().books.push(id.into());
        Ok(format!("Made \"{id}\"."))
    }
    fn back_up_now(&self, _: &str) -> Result<Vec<String>, String> {
        Err("not here".into())
    }
    fn plan_restore(
        &self,
        _: &str,
        _: Option<String>,
        _: bool,
        _: Option<crate::owner::Secret>,
    ) -> Result<RestorePlan, String> {
        Err("not here".into())
    }
    fn restore(&self, _: &RestorePlan) -> Result<Vec<String>, String> {
        Err("not here".into())
    }
    fn connect(&self, agent: Agent, book: &str) -> Result<Vec<String>, String> {
        self.asked
            .lock()
            .unwrap()
            .push(format!("connect {agent:?} {book}"));
        Ok(vec!["Connected.".into()])
    }
    fn upgrade_format(&self, _: &str, _: &str) -> Result<Vec<String>, String> {
        Err("not here".into())
    }
    fn first_run(&self) -> FirstRun {
        self.state.lock().unwrap().clone()
    }
}

/// A private data root with the given books.
fn root(books: &[&str]) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::Builder::new()
        .prefix("wb-gpui-practice-")
        .tempdir()
        .unwrap();
    std::fs::write(dir.path().join(ledger_store::root::MARKER_FILE), b"").unwrap();
    std::fs::create_dir_all(dir.path().join("books")).unwrap();
    for id in books {
        let b = dir.path().join("books").join(id);
        std::fs::create_dir_all(&b).unwrap();
        drop(ledger_store::Store::create(&b, ledger_core::Currency::USD).unwrap());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for d in [dir.path().to_path_buf(), dir.path().join("books")] {
            std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
    }
    let p = dir.path().to_path_buf();
    (dir, p)
}

fn settle(view: &Entity<WbApp>, cx: &mut VisualTestContext, until: impl Fn(&WbApp) -> bool) {
    for _ in 0..300 {
        cx.run_until_parked();
        view.update(cx, |a, cx| a.pump(cx));
        cx.run_until_parked();
        if view.read_with(cx, |a, _| until(a)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("never settled");
}

fn click(cx: &mut VisualTestContext, sel: &'static str) {
    cx.run_until_parked();
    let b = cx
        .debug_bounds(sel)
        .unwrap_or_else(|| panic!("nothing drawn as `{sel}`"));
    cx.simulate_click(b.center(), Modifiers::none());
    cx.run_until_parked();
}

fn labels(cx: &mut VisualTestContext) -> Vec<String> {
    cx.simulate_accessibility_activation();
    cx.run_until_parked();
    let json = cx
        .update(|w, _| w.debug_a11y_tree_json())
        .expect("a11y tree populated");
    let raw: serde_json::Value = serde_json::from_str(&json).unwrap();
    raw.get("nodes")
        .and_then(|v| v.as_object())
        .map(|map| {
            map.values()
                .filter_map(|n| n.pointer("/aria/label").and_then(|l| l.as_str()))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn open_only(
    cx: &mut TestAppContext,
    owner: Arc<dyn Owner>,
    dir: PathBuf,
) -> (Entity<WbApp>, &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(move |_, cx| {
        WbApp::new_with(
            Launch::Start(crate::app::Start::Only(Source {
                data_dir: dir,
                today: None,
            })),
            Some(owner),
            Arc::new(|| {}),
            cx,
        )
    });
    cx.simulate_resize(size(px(1440.0), px(1400.0)));
    settle(&view, cx, |a| a.tab().is_some_and(|t| t.books.is_some()));
    (view, cx)
}

fn identity(dir: &Path) -> String {
    ledger_store::Snapshot::load(dir)
        .unwrap()
        .books_id()
        .unwrap()
}

/// Every file under `dir` with its bytes.
fn files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else {
                out.push((p.clone(), std::fs::read(&p).unwrap_or_default()));
            }
        }
    }
    out.sort();
    out
}

#[gpui::test]
fn first_run_makes_a_marked_practice_company_and_the_guide_only_prepares_requests(
    cx: &mut TestAppContext,
) {
    let (_dir, root) = root(&[]);
    let first = FirstRun {
        root: true,
        passphrase_set: true,
        books: vec![],
    };
    let fake = Fake::new(&root, first.clone());
    let owner: Arc<dyn Owner> = fake.clone();
    let r = root.clone();
    let today = chrono::NaiveDate::from_ymd_opt(2026, 3, 18).unwrap();
    let (view, cx) = cx.add_window_view(move |_, cx| {
        WbApp::new_with(
            Launch::FirstRun {
                root: Some(r),
                today: Some(today),
                state: first,
            },
            Some(owner),
            Arc::new(|| {}),
            cx,
        )
    });
    cx.simulate_resize(size(px(1440.0), px(1400.0)));
    cx.run_until_parked();
    click(cx, "welcome-make-practice");
    settle(&view, cx, |a| !a.welcome().unwrap().busy());
    assert_eq!(fake.asked(), vec!["new practice-20260318 USD".to_string()]);
    click(cx, "welcome-connect-claude");
    settle(&view, cx, |a| !a.welcome().unwrap().busy());
    assert!(
        fake.asked()
            .contains(&"connect Claude practice-20260318".to_string())
    );
    click(cx, "welcome-open");
    settle(&view, cx, |a| a.tab().is_some_and(|t| t.books.is_some()));

    // The guide is there, and the company is marked by the app, not by name.
    let dir = root.join("books").join("practice-20260318");
    assert!(view.read_with(cx, |a, _| a.is_practice(&dir, Some(&identity(&dir)))));
    assert!(cx.debug_bounds("practice-guide").is_some());
    let said = labels(cx);
    assert!(
        said.iter()
            .any(|l| l.contains("Check this name") && l.contains("practice-20260318")),
        "scope is stated with the company: {said:?}"
    );
    assert!(
        said.iter().all(|l| !l.starts_with("All clear")),
        "a fresh book is not all clear"
    );
    assert!(said.iter().any(|l| l.starts_with("Nothing to check yet")));

    // Every guide button prepares a request and writes nothing.
    let before = files(&dir);
    let asked = fake.asked();
    for (sel, needle) in [
        ("practice-set-up", "books.start"),
        ("practice-expense", "draft only"),
        ("practice-receipt", "books.attach_receipt"),
        ("practice-review", "I approve that exact draft"),
    ] {
        click(cx, sel);
        let text = cx
            .read_from_clipboard()
            .and_then(|c| c.text())
            .unwrap_or_default();
        assert!(text.starts_with("Use the Wanderbooks book "), "{text}");
        assert!(text.contains("practice-20260318"), "{text}");
        assert!(text.contains("never in any other"), "{text}");
        assert!(text.contains(needle), "{sel}: {text}");
    }
    assert_eq!(fake.asked(), asked, "the owner was asked nothing");
    assert_eq!(files(&dir), before, "the books were not written");
}

#[gpui::test]
fn a_book_is_practice_only_when_the_app_made_it_so(cx: &mut TestAppContext) {
    // A real book named like a practice one is never taken for one.
    let (_dir, root) = root(&["practice-20260101", "acme"]);
    let fake = Fake::new(&root, FirstRun::default());
    let dir = root.join("books").join("practice-20260101");
    let (view, cx) = open_only(cx, fake.clone(), dir.clone());
    assert!(!view.read_with(cx, |a, _| a.is_practice(&dir, Some(&identity(&dir)))));
    assert!(cx.debug_bounds("practice-guide").is_none());
    assert!(cx.debug_bounds("practice-scope").is_none());
    assert!(fake.asked().is_empty());
}

#[gpui::test]
fn a_fresh_company_says_it_is_empty_not_all_clear_or_no_match(cx: &mut TestAppContext) {
    let (_dir, root) = root(&["acme"]);
    let fake = Fake::new(&root, FirstRun::default());
    let (view, cx) = open_only(cx, fake, root.join("books").join("acme"));
    let said = labels(cx);
    assert!(said.iter().any(|l| l.starts_with("Nothing to check yet")));
    assert!(said.iter().all(|l| !l.starts_with("All clear")));
    view.update(cx, |a, cx| a.go(Route::Transactions, cx));
    cx.run_until_parked();
    let said = labels(cx);
    assert!(said.iter().any(|l| l == "No entries yet"), "{said:?}");
    assert!(said.iter().all(|l| l != "No matching entries"));
}

/// The guide fits four widths in both schemes: nothing runs past the
/// window or out of its card (no clipping, no sideways scroll).
#[gpui::test]
fn the_guide_fits_four_widths_in_both_schemes(cx: &mut TestAppContext) {
    use super::theme::Mode;
    let (_dir, root) = root(&["practice-20260318"]);
    let fake = Fake::new(&root, FirstRun::default());
    let dir = root.join("books").join("practice-20260318");
    let (view, cx) = open_only(cx, fake, dir.clone());
    view.update(cx, |a, _| a.mark_practice(&dir, identity(&dir)));
    for dark in [false, true] {
        view.update(cx, |a, cx| {
            a.set_mode(if dark { Mode::Dark } else { Mode::Light }, cx)
        });
        for width in [360.0_f32, 600.0, 900.0, 1440.0] {
            cx.simulate_resize(size(px(width), px(1600.0)));
            cx.run_until_parked();
            let guide = cx.debug_bounds("practice-guide").expect("guide drawn");
            let win = width;
            assert!(
                f32::from(guide.right()) <= win + 0.5 && f32::from(guide.left()) >= 0.0,
                "{width} dark={dark}: guide {guide:?} is outside the window"
            );
            for sel in [
                "practice-step-0",
                "practice-step-1",
                "practice-step-2",
                "practice-step-3",
                "practice-set-up",
                "practice-expense",
                "practice-receipt",
                "practice-review",
                "practice-scope",
            ] {
                let b = cx.debug_bounds(sel).unwrap_or_else(|| panic!("{sel} gone"));
                assert!(
                    b.left() >= guide.left() - px(0.5) && b.right() <= guide.right() + px(0.5),
                    "{width} dark={dark}: {sel} {b:?} leaves its card {guide:?}"
                );
            }
        }
    }
}

#[gpui::test]
fn replacing_a_practice_company_at_the_same_path_cannot_mark_the_new_book(cx: &mut TestAppContext) {
    let (_temp, root) = root(&["practice-20260318"]);
    let dir = root.join("books").join("practice-20260318");
    let (view, cx) = open_only(cx, Fake::new(&root, FirstRun::default()), dir.clone());
    view.update(cx, |a, _| a.mark_practice(&dir, identity(&dir)));
    assert!(view.read_with(cx, |a, _| a.is_practice(&dir, Some(&identity(&dir)))));
    std::fs::rename(&dir, root.join("retired")).unwrap();
    drop(ledger_store::Store::create(&dir, ledger_core::Currency::USD).unwrap());
    assert!(!view.read_with(cx, |a, _| a.is_practice(&dir, Some(&identity(&dir)))));
}

#[gpui::test]
fn a_failed_create_cannot_claim_someone_elses_company(cx: &mut TestAppContext) {
    let (_tmp, root) = root(&["practice-20260318"]);
    // Another creator acquired our short name between listing and submission.
    let first = FirstRun {
        root: true,
        passphrase_set: true,
        books: vec![],
    };
    let fake = Fake::new(
        &root,
        FirstRun {
            books: vec!["practice-20260318".into()],
            ..first.clone()
        },
    );
    let dir = root.join("books").join("practice-20260318");
    let before = files(&dir);
    let (view, cx) = cx.add_window_view(move |_, cx| {
        WbApp::new_with(
            Launch::FirstRun {
                root: Some(root),
                today: chrono::NaiveDate::from_ymd_opt(2026, 3, 18),
                state: first,
            },
            Some(fake),
            Arc::new(|| {}),
            cx,
        )
    });
    cx.simulate_resize(size(px(1440.0), px(1400.0)));
    cx.run_until_parked();
    click(cx, "welcome-make-practice");
    settle(&view, cx, |a| !a.welcome().unwrap().busy());
    assert!(view.read_with(cx, |a, _| matches!(a.welcome().unwrap().said, Some(Err(_)))));
    assert!(!view.read_with(cx, |a, _| a.is_practice(&dir, Some(&identity(&dir)))));
    assert!(cx.debug_bounds("welcome-connect-claude").is_none());
    assert!(cx.debug_bounds("welcome-open").is_none());
    click(cx, "welcome-make-practice");
    settle(&view, cx, |a| !a.welcome().unwrap().busy());
    click(cx, "welcome-own-assistant");
    click(cx, "welcome-open");
    settle(&view, cx, |a| a.tab().is_some_and(|t| t.books.is_some()));
    assert!(view.read_with(cx, |a, _| {
        a.first_connect_done()
            && a.tab()
                .unwrap()
                .source
                .data_dir
                .ends_with("practice-20260318-2")
    }));
    assert!(cx.debug_bounds("practice-guide").is_some());
    assert_eq!(before, files(&dir));
}

#[gpui::test]
fn practice_connect_and_open_stay_on_the_created_book_with_a_concurrent_company(
    cx: &mut TestAppContext,
) {
    let (_dir, root) = root(&["acme"]);
    let first = FirstRun {
        root: true,
        passphrase_set: true,
        books: vec![],
    };
    let fake = Fake::new(
        &root,
        FirstRun {
            books: vec!["acme".into()],
            ..first.clone()
        },
    );
    let owner: Arc<dyn Owner> = fake.clone();
    let (view, cx) = cx.add_window_view(move |_, cx| {
        WbApp::new_with(
            Launch::FirstRun {
                root: Some(root),
                today: chrono::NaiveDate::from_ymd_opt(2026, 3, 18),
                state: first,
            },
            Some(owner),
            Arc::new(|| {}),
            cx,
        )
    });
    cx.simulate_resize(size(px(1440.0), px(1400.0)));
    cx.run_until_parked();
    click(cx, "welcome-make-practice");
    settle(&view, cx, |a| !a.welcome().unwrap().busy());
    click(cx, "welcome-connect-codex");
    settle(&view, cx, |a| !a.welcome().unwrap().busy());
    assert_eq!(
        fake.asked(),
        vec![
            "new practice-20260318 USD",
            "connect Codex practice-20260318"
        ]
    );
    click(cx, "welcome-open");
    settle(&view, cx, |a| a.tab().is_some_and(|t| t.books.is_some()));
    assert!(view.read_with(cx, |a, _| {
        a.tab()
            .unwrap()
            .source
            .data_dir
            .ends_with("practice-20260318")
    }));
    assert!(cx.debug_bounds("practice-guide").is_some());
    assert!(
        view.read_with(cx, |a, _| a.first_connect_done()),
        "setup already offered an assistant"
    );
}
