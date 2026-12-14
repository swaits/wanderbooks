//! The GPUI shell's tab lifecycle, offscreen: a fake owner, a stand-in
//! agent on a real PTY, demo books in a temp root. Never the live books,
//! never a real agent, never the live preferences (Kept is in memory).

use super::app::{Launch, WbApp, guard_close};
use super::dock::{DEFAULT_HEIGHT, Shown};
use super::lifecycle::{Dialog, Kept};
use crate::data::Source;
use crate::jobs::Hold;
use crate::owner::{Agent, AgentStart, Owner};
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, px, size};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn today() -> chrono::NaiveDate {
    chrono::NaiveDate::from_ymd_opt(2026, 3, 18).unwrap()
}

/// Answers `agent_start` with the stand-in agent and counts the asks; with
/// a roster, it is a books server too (offline: every answer is this
/// struct's), and records what the window asked of it.
#[derive(Default)]
pub(super) struct Fake {
    answer: Mutex<Option<AgentStart>>,
    asked: Mutex<Vec<String>>,
    /// Some: it serves, and this is who is connected.
    pub(super) roster: Mutex<Option<crate::owner::Roster>>,
    /// What the window asked of the server, in order.
    pub(super) calls: Mutex<Vec<String>>,
    /// The web half of the Connect page.
    pub(super) web: Mutex<Option<crate::owner::WebConnect>>,
}

impl Fake {
    pub(super) fn serving(roster: crate::owner::Roster) -> Arc<Fake> {
        let f = Fake::default();
        *f.roster.lock().unwrap() = Some(roster);
        Arc::new(f)
    }

    pub(super) fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    fn call(&self, what: String) {
        self.calls.lock().unwrap().push(what);
    }
}

impl Owner for Fake {
    fn serves(&self) -> bool {
        self.roster.lock().unwrap().is_some()
    }
    fn serve_roster(&self) -> Result<crate::owner::Roster, String> {
        self.roster
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| "no server".into())
    }
    fn serve_revoke(&self, book: &str, name: &str, id: &str) -> Result<String, String> {
        self.call(format!("revoke {book} {name} {id}"));
        if let Some(r) = self.roster.lock().unwrap().as_mut() {
            r.tokens.retain(|t| t.id != id);
            r.assistants
                .retain(|a| !(a.book == book && a.token == name));
        }
        Ok("revoked".into())
    }
    fn web_decide(&self, id: &str, approve: bool, post: bool) -> Result<String, String> {
        self.call(format!("web_decide {id} {approve} {post}"));
        if let Some(r) = self.roster.lock().unwrap().as_mut() {
            r.web_pending.retain(|w| w.id != id);
        }
        Ok("answered".into())
    }
    fn web_set_post(&self, id: &str, post: bool) -> Result<String, String> {
        self.call(format!("web_set_post {id} {post}"));
        Ok("changed".into())
    }
    fn web_state(&self, _: &str) -> Option<crate::owner::WebConnect> {
        self.web.lock().unwrap().clone()
    }
    fn web_turn_on(&self, book: &str) -> Result<String, String> {
        self.call(format!("web_turn_on {book}"));
        Ok("on".into())
    }
    fn web_turn_off(&self, book: &str) -> Result<String, String> {
        self.call(format!("web_turn_off {book}"));
        Ok("off".into())
    }
    fn web_new_address(&self, book: &str) -> Result<String, String> {
        self.call(format!("web_new_address {book}"));
        Ok("new".into())
    }
    fn command_line(&self, words: &[&str]) -> Result<String, String> {
        Ok(format!("/opt/wanderbooks {}", words.join(" ")))
    }
    fn make_key(&self, book: &str) -> Result<bool, String> {
        self.call(format!("make_key {book}"));
        Ok(true)
    }
    fn new_books(&self, _: &str, _: &str) -> Result<String, String> {
        Err("not here".into())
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
    ) -> Result<crate::owner::RestorePlan, String> {
        Err("not here".into())
    }
    fn restore(&self, _: &crate::owner::RestorePlan) -> Result<Vec<String>, String> {
        Err("not here".into())
    }
    fn connect(&self, agent: Agent, book: &str) -> Result<Vec<String>, String> {
        self.call(format!("connect {agent:?} {book}"));
        Ok(vec!["connected.".into()])
    }
    fn upgrade_format(&self, _: &str, _: &str) -> Result<Vec<String>, String> {
        Err("not here".into())
    }
    fn agent_start(&self, agent: Agent, book: &str) -> Result<AgentStart, String> {
        self.asked.lock().unwrap().push(format!("{agent:?} {book}"));
        self.answer
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| "no answer".into())
    }
}

/// The stand-in agent: says it is ready and its pid, and waits.
pub(super) fn fake_agent(dir: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("claude");
    std::fs::write(
        &path,
        "#!/bin/bash\necho \"ready pid $$\"\nwhile true; do read -r -t 1 line; done\n",
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

/// A data root in `dir` holding the demo books as `ids`.
pub(super) fn root_with(dir: &Path, ids: &[&str]) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let root = dir.join("root");
    std::fs::create_dir_all(root.join(ledger_store::root::BOOKS_DIR)).unwrap();
    for d in [&root, &root.join(ledger_store::root::BOOKS_DIR)] {
        std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    std::fs::write(root.join(ledger_store::root::MARKER_FILE), "").unwrap();
    for id in ids {
        let scratch = dir.join(format!("build-{id}"));
        crate::demo::build(&scratch, today()).unwrap();
        let book = root.join(ledger_store::root::BOOKS_DIR).join(id);
        std::fs::rename(scratch.join("books-data"), &book).unwrap();
        std::fs::set_permissions(&book, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    root
}

pub(super) fn source(root: &Path, id: &str) -> Source {
    Source {
        data_dir: root.join(ledger_store::root::BOOKS_DIR).join(id),
        today: Some(today()),
    }
}

pub(super) fn window(
    app: &mut TestAppContext,
    launch: Launch,
    owner: Option<Arc<dyn Owner>>,
    kept: Kept,
) -> (Entity<WbApp>, &mut VisualTestContext) {
    let (view, cx) = app.add_window_view(move |window, cx| {
        let v = WbApp::new_kept(launch, owner, Arc::new(|| {}), kept, cx);
        let _ = window;
        v
    });
    cx.update(|window, cx| guard_close(&view, window, cx));
    cx.simulate_resize(size(px(1440.0), px(920.0)));
    cx.run_until_parked();
    (view, cx)
}

/// Draw and give the threads real time until `ok`.
pub(super) fn until(
    cx: &mut VisualTestContext,
    what: &str,
    mut ok: impl FnMut(&mut VisualTestContext) -> bool,
) {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        if ok(cx) {
            return;
        }
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

pub(super) fn click(cx: &mut VisualTestContext, sel: &'static str) {
    cx.run_until_parked();
    let b = cx
        .debug_bounds(sel)
        .unwrap_or_else(|| panic!("nothing drawn as `{sel}`"));
    cx.simulate_click(b.center(), Modifiers::none());
    cx.run_until_parked();
}

fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 only asks whether the pid exists.
    unsafe { libc::kill(pid, 0) == 0 }
}

#[test]
fn a_dock_per_tab_starts_only_when_opened_and_its_agent_ends_with_the_tab() {
    let mut app = TestAppContext::single();
    let dir = tempfile::tempdir().unwrap();
    let root = root_with(dir.path(), &["acme", "beta"]);
    let tools = tempfile::tempdir().unwrap();
    let fake = Arc::new(Fake::default());
    *fake.answer.lock().unwrap() = Some(AgentStart::Ready {
        label: "Claude Code".into(),
        program: fake_agent(tools.path()),
        args: vec![],
        dir: tools.path().to_path_buf(),
        env: vec![("TERM".into(), "xterm-256color".into())],
    });
    let kept = Kept::in_memory([
        (crate::app::open_key(&root), "acme,beta".to_string()),
        (crate::app::active_key(&root), "acme".to_string()),
        ("dock_height".to_string(), "333".to_string()),
    ]);
    let launch = Launch::Start(crate::app::Start::Restore {
        root: root.clone(),
        fallback: source(&root, "acme"),
    });
    let owner: Arc<dyn Owner> = fake.clone();
    let (view, cx) = window(&mut app, launch, Some(owner), kept);

    // Restored: both companies, in order, the kept one in front; a dock
    // each, closed, at the kept height, nothing asked of the owner.
    let (n, front, docks) = view.read_with(cx, |v, _| {
        (
            v.tabs().len(),
            v.active(),
            v.tabs()
                .iter()
                .filter_map(|t| t.dock.clone())
                .collect::<Vec<_>>(),
        )
    });
    assert_eq!((n, front, docks.len()), (2, 0, 2));
    for d in &docks {
        let (open, h) = d.read_with(cx, |d, _| (d.is_open(), d.height()));
        assert!(!open);
        assert_eq!(h, 333.0);
    }
    assert!(cx.debug_bounds("agent-dock").is_some());
    assert!(fake.asked.lock().unwrap().is_empty());

    // Measure shutdown of running sessions separately from initial loading.
    until(cx, "both companies loaded", |cx| {
        view.update(cx, |v, cx| {
            v.pump(cx);
            v.tabs().iter().all(|t| t.books.is_some())
        })
    });
    // Opened deliberately: the stand-in starts, for the front company.
    docks[0].update(cx, |d, cx| d.set_open(true, cx));
    until(cx, "the agent runs", |cx| {
        docks[0].read_with(cx, |d, _| {
            d.screen().unwrap_or_default().contains("ready pid")
        })
    });
    assert_eq!(*fake.asked.lock().unwrap(), vec!["Claude acme".to_string()]);
    assert_eq!(docks[1].read_with(cx, |d, _| d.shown()), Shown::Idle);
    let pid: i32 = docks[0]
        .read_with(cx, |d, _| d.screen().unwrap())
        .split_whitespace()
        .skip_while(|w| *w != "pid")
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    assert!(alive(pid));

    // A resize is every tab's height, and kept.
    docks[0].update(cx, |d, cx| {
        d.set_height(400.0, cx);
        cx.emit(super::dock::DockEvent::Resized(400.0));
    });
    cx.run_until_parked();
    assert_eq!(docks[1].read_with(cx, |d, _| d.height()), 400.0);
    assert_eq!(view.read_with(cx, |v, _| v.dock_height()), 400.0);

    // Closing the tab ends its agent: hung up, reaped, within the grace.
    let watch = view.read_with(cx, |v, _| v.tabs()[0].jobs().watch());
    drop(docks);
    view.update(cx, |v, cx| v.ask_close(0, cx));
    cx.run_until_parked();
    assert!(
        watch.wait_ended(crate::dock::AGENT_GRACE + Duration::from_secs(3)),
        "tab jobs still running: {:?}",
        watch.running()
    );
    assert!(!alive(pid), "the agent outlived its tab");
    let kept = view.read_with(cx, |v, _| v.kept().clone());
    assert_eq!(
        kept.get(&crate::app::open_key(&root)).as_deref(),
        Some("beta")
    );
    assert_eq!(kept.get("dock_height").as_deref(), Some("400"));
}

#[gpui::test]
fn a_start_naming_a_company_opens_it_alone_and_writes_no_open_list(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = root_with(dir.path(), &["acme"]);
    let kept = Kept::in_memory([(crate::app::open_key(&root), "zed".to_string())]);
    let launch = Launch::Start(crate::app::Start::Only(source(&root, "acme")));
    let (view, cx) = window(cx, launch, None, kept);
    view.update(cx, |v, cx| {
        assert_eq!(v.tabs().len(), 1);
        // No owner: no dock.
        assert!(v.tabs()[0].dock.is_none());
        v.save(cx);
    });
    let kept = view.read_with(cx, |v, _| v.kept().clone());
    assert_eq!(
        kept.get(&crate::app::open_key(&root)).as_deref(),
        Some("zed")
    );
    assert_eq!(
        kept.get("dock_height").as_deref(),
        Some(DEFAULT_HEIGHT.to_string().as_str())
    );
}

#[gpui::test]
fn a_gone_company_is_skipped_and_none_left_opens_the_fallback(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = root_with(dir.path(), &["acme"]);
    let kept = Kept::in_memory([(crate::app::open_key(&root), "gone,gone".to_string())]);
    let launch = Launch::Start(crate::app::Start::Restore {
        root: root.clone(),
        fallback: source(&root, "acme"),
    });
    let (view, cx) = window(cx, launch, None, kept);
    let dirs: Vec<PathBuf> = view.read_with(cx, |v, _| {
        v.tabs().iter().map(|t| t.source.data_dir.clone()).collect()
    });
    assert_eq!(dirs, vec![source(&root, "acme").data_dir]);
}

#[gpui::test]
fn a_job_that_changes_the_books_holds_its_tab_and_the_window(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = root_with(dir.path(), &["acme"]);
    let launch = Launch::Start(crate::app::Start::Only(source(&root, "acme")));
    let (view, cx) = window(cx, launch, None, Kept::default());
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    view.read_with(cx, |v, _| {
        assert!(v.tabs()[0].jobs().spawner().spawn(
            "restore",
            Hold::Keep("Restoring these books".into()),
            move |_| {
                let _ = rx.recv();
            }
        ));
    });
    view.update(cx, |v, cx| v.ask_close(0, cx));
    assert_eq!(view.read_with(cx, |v, _| v.tabs().len()), 1);
    assert!(!cx.simulate_close(), "the window closed under a restore");
    assert!(matches!(
        view.read_with(cx, |v, _| v.dialog().clone()),
        Dialog::Held(_)
    ));
    assert!(cx.debug_bounds("dialog").is_some());
    // "Wait" only takes the dialog away.
    click(cx, "dialog-wait");
    assert_eq!(view.read_with(cx, |v, _| v.dialog().clone()), Dialog::Off);
    assert!(!cx.simulate_close());
    // The job ends: the dialog goes by itself, the window stays.
    tx.send(()).unwrap();
    until(cx, "the dialog goes", |cx| {
        cx.executor().advance_clock(Duration::from_millis(150));
        view.read_with(cx, |v, _| *v.dialog() == Dialog::Off)
    });
    assert_eq!(view.read_with(cx, |v, _| v.tabs().len()), 1);
    // Now it closes.
    assert!(cx.simulate_close());
}

#[gpui::test]
fn an_assistant_connected_is_warned_of_before_a_close(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = root_with(dir.path(), &["acme", "beta"]);
    let kept = Kept::in_memory([(crate::app::open_key(&root), "acme,beta".to_string())]);
    let launch = Launch::Start(crate::app::Start::Restore {
        root: root.clone(),
        fallback: source(&root, "acme"),
    });
    let owner = Fake::serving(super::connect_tests::roster_of(&["acme", "beta"]));
    let (view, cx) = window(cx, launch, Some(owner.clone()), kept);
    super::connect_tests::known(&view, cx);
    // The warning is the server's answer: never stubbed.
    assert_eq!(
        view.read_with(cx, |v, _| v.assistant_word(1)).as_deref(),
        Some("Claude Code connected")
    );
    // A tab: kept open, then closed.
    view.update(cx, |v, cx| v.ask_close(1, cx));
    assert!(matches!(
        view.read_with(cx, |v, _| v.dialog().clone()),
        Dialog::WarnTab(..)
    ));
    click(cx, "dialog-keep");
    assert_eq!(view.read_with(cx, |v, _| v.tabs().len()), 2);
    view.update(cx, |v, cx| v.ask_close(1, cx));
    click(cx, "dialog-close");
    assert_eq!(view.read_with(cx, |v, _| v.tabs().len()), 1);
    // The window: warned, kept; warned again, closed.
    assert!(!cx.simulate_close());
    assert!(matches!(
        view.read_with(cx, |v, _| v.dialog().clone()),
        Dialog::WarnWindow(_)
    ));
    click(cx, "dialog-keep");
    assert_eq!(view.read_with(cx, |v, _| v.dialog().clone()), Dialog::Off);
    assert!(!cx.simulate_close());
    click(cx, "dialog-close");
    // Confirmed: the server closes, then the window goes, its tabs with it.
    until(cx, "the window goes", |cx| {
        cx.executor().advance_clock(Duration::from_millis(150));
        view.read_with(cx, |v, _| v.tabs().is_empty())
    });
}

#[gpui::test]
fn the_dialog_fits_a_narrow_window(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = root_with(dir.path(), &["acme"]);
    let launch = Launch::Start(crate::app::Start::Only(source(&root, "acme")));
    let owner = Fake::serving(super::connect_tests::roster_of(&["acme"]));
    let (view, cx) = window(cx, launch, Some(owner), Kept::default());
    super::connect_tests::known(&view, cx);
    cx.simulate_resize(size(px(360.0), px(400.0)));
    assert!(!cx.simulate_close());
    cx.run_until_parked();
    let d = cx.debug_bounds("dialog").expect("the dialog");
    assert!(d.origin.x >= px(0.0) && d.right() <= px(360.0), "{d:?}");
    assert!(cx.debug_bounds("dialog-close").is_some());
}
