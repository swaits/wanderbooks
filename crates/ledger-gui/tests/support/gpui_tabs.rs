//! Reusable headless GPUI support for `tests/tabs.rs`.
//!
//! Uses only disposable temporary data roots and in-memory preferences
//! (`Kept`), never live user books or preferences.

#![allow(dead_code)]

#[path = "gpui.rs"]
pub mod gpui_support;

use chrono::NaiveDate;
use gpui::{Entity, Size, TestAppContext, VisualTestContext, px, size};
use ledger_core::settings::{Change, Source as Decided};
use ledger_core::{AccountId, AccountType, Currency, Money, Side};
use ledger_gui::app::Start;
use ledger_gui::data::Source;
use ledger_gui::owner::{Agent, AgentStart, Owner, RestorePlan};
use ledger_gui::ui::app::guard_close;
use ledger_gui::ui::lifecycle::Kept;
use ledger_gui::ui::{Launch, WbApp, bind_keys};
use ledger_store::Store;
use ledger_store::root::{BookId, Root};
use rust_decimal::Decimal;
use std::collections::{BTreeMap, HashMap};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime};

pub fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 10, 15).unwrap()
}

pub fn d(y: i32, m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, day).unwrap()
}

/// A data root of its own, with companies made in it.
pub struct World {
    pub _dir: tempfile::TempDir,
    pub root: PathBuf,
}

/// A company made in a [`World`].
pub struct Co {
    pub data: PathBuf,
    pub cash: AccountId,
    pub capital: AccountId,
    pub rent: AccountId,
}

impl World {
    pub fn new() -> World {
        World::named("wb-gui-tabs-")
    }

    /// A world whose temporary folder's name starts with `prefix`.
    pub fn named(prefix: &str) -> World {
        let dir = tempfile::Builder::new().prefix(prefix).tempdir().unwrap();
        let home = dir.path().join("home");
        std::fs::create_dir_all(&home).unwrap();
        let root = dir.path().join("root");
        Root::setup(&home, Some(&root), None).unwrap();
        World { _dir: dir, root }
    }

    /// A company `id` named `name`: its owner put in `capital` cents, it
    /// paid `rent` cents of rent, on dates in the year of "today".
    pub fn company(&self, id: &str, name: &str, capital: i64, rent: i64) -> Co {
        let root = Root::find(Some(&self.root)).unwrap();
        let mut s = root
            .create_book(&BookId::parse(id).unwrap(), Currency::USD)
            .unwrap();
        let mut add = |code: &str, n: &str, ty| s.add_account(code, n, ty, None, false).unwrap();
        let cash = add("1000", "Cash", AccountType::Asset);
        let capital_acct = add("3000", "Owner Capital", AccountType::Equity);
        let rent_acct = add("6000", "Rent", AccountType::Expense);
        s.change_settings(
            &[Change {
                key: "company.name".into(),
                value: Some(serde_json::json!(name)),
            }],
            &Decided {
                decided_by: "Test".into(),
                decided_on: today(),
                citation: None,
                note: None,
            },
        )
        .unwrap();
        post(
            &mut s,
            "Owner contribution",
            d(2026, 9, 1),
            cash,
            capital_acct,
            capital,
        );
        post(&mut s, "Office rent", d(2026, 10, 1), rent_acct, cash, rent);
        drop(s);
        Co {
            data: root.book_dir(&BookId::parse(id).unwrap()),
            cash,
            capital: capital_acct,
            rent: rent_acct,
        }
    }

    pub fn open_key(&self) -> String {
        ledger_gui::app::open_key(&self.root)
    }

    pub fn active_key(&self) -> String {
        ledger_gui::app::active_key(&self.root)
    }

    pub fn kept_key(&self, id: &str, thing: &str) -> String {
        ledger_gui::app::company_key(&self.root.join("books").join(id), thing)
    }

    /// Preferences written with the plain names tests give them
    /// (`open_companies`, `active_company`, `company.<id>.<thing>`), filed
    /// under this world's root.
    pub fn filed(&self, plain: HashMap<String, String>) -> HashMap<String, String> {
        plain
            .into_iter()
            .map(|(k, v)| {
                let key = match k.as_str() {
                    "open_companies" => self.open_key(),
                    "active_company" => self.active_key(),
                    _ => match k.strip_prefix("company.").and_then(|r| r.split_once('.')) {
                        Some((id, thing)) if !thing.contains('.') => self.kept_key(id, thing),
                        _ => k,
                    },
                };
                (key, v)
            })
            .collect()
    }

    pub fn source(&self, id: &str) -> Source {
        Source {
            data_dir: self
                .root
                .join("books")
                .join(BookId::parse(id).unwrap().as_str()),
            today: Some(today()),
        }
    }
}

/// Post Dr `dr` / Cr `cr` `cents` on `date`, with a receipt.
pub fn post(s: &mut Store, what: &str, date: NaiveDate, dr: AccountId, cr: AccountId, cents: i64) {
    let usd = Money::new(Decimal::new(cents, 2), Currency::USD);
    let e = s.create_entry(date, what).unwrap();
    s.add_line(e, dr, Side::Debit, usd).unwrap();
    s.add_line(e, cr, Side::Credit, usd).unwrap();
    s.attach_receipt(Some(e), "r.pdf", "application/pdf", b"%PDF r", None)
        .unwrap();
    s.post_entry(e).unwrap();
}

pub fn prefs(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    let mut kept = HashMap::new();
    kept.insert("first_connect_done".to_string(), "1".to_string());
    for (k, v) in pairs {
        kept.insert((*k).to_string(), (*v).to_string());
    }
    kept
}

pub fn kept_from(map: &HashMap<String, String>) -> Kept {
    Kept::in_memory(map.iter().map(|(k, v)| (k.clone(), v.clone())))
}

pub fn saved_map(view: &Entity<WbApp>, cx: &mut VisualTestContext) -> HashMap<String, String> {
    view.update(cx, |app, cx| {
        app.save(cx);
        let kept = app.kept();
        // Read all known keys from a snapshot via write_map / parse_map.
        let out = HashMap::new();
        // `Kept` only exposes `get(key)` publicly; copy known keys on demand
        // or inspect directly via `kept().get(k)`.
        let _ = kept;
        out
    })
}

pub fn start_no_wait<'a>(
    cx: &'a mut TestAppContext,
    world: &World,
    kept: HashMap<String, String>,
    win_size: Size<gpui::Pixels>,
    owner: Option<Arc<dyn Owner>>,
) -> (Entity<WbApp>, &'a mut VisualTestContext) {
    start_as_is_no_wait(cx, world, world.filed(kept), win_size, owner)
}

pub fn start_as_is_no_wait<'a>(
    cx: &'a mut TestAppContext,
    world: &World,
    kept: HashMap<String, String>,
    win_size: Size<gpui::Pixels>,
    owner: Option<Arc<dyn Owner>>,
) -> (Entity<WbApp>, &'a mut VisualTestContext) {
    cx.update(bind_keys);
    let root = world.root.clone();
    let fallback = world.source("alpha");
    let launch = Launch::Start(Start::Restore { root, fallback });
    let kept = kept_from(&kept);
    let (view, vcx) = cx.add_window_view(move |window, cx| {
        let app = WbApp::new_kept(launch, owner, Arc::new(|| {}), kept, cx);
        window.focus(app.focus_handle_ref(), cx);
        app
    });
    vcx.update(|window, cx| guard_close(&view, window, cx));
    vcx.simulate_resize(win_size);
    vcx.run_until_parked();
    (view, vcx)
}

pub fn start<'a>(
    cx: &'a mut TestAppContext,
    world: &World,
    kept: HashMap<String, String>,
    win_size: Size<gpui::Pixels>,
) -> (Entity<WbApp>, &'a mut VisualTestContext) {
    let (view, vcx) = start_no_wait(cx, world, kept, win_size, None);
    loaded(&view, vcx);
    (view, vcx)
}

pub fn start_as_is<'a>(
    cx: &'a mut TestAppContext,
    world: &World,
    kept: HashMap<String, String>,
    win_size: Size<gpui::Pixels>,
) -> (Entity<WbApp>, &'a mut VisualTestContext) {
    let (view, vcx) = start_as_is_no_wait(cx, world, kept, win_size, None);
    loaded(&view, vcx);
    (view, vcx)
}

pub fn start_with_prefs<'a>(
    cx: &'a mut TestAppContext,
    world: &World,
    pairs: &[(&str, &str)],
) -> (Entity<WbApp>, &'a mut VisualTestContext) {
    start(cx, world, prefs(pairs), size(px(1280.0), px(800.0)))
}

/// Start `WbApp` with `names` as companies `co-0..` in `world`, under
/// `Start::Restore` so `root` is set and the tab bar is always visible.
pub fn shown<'a>(
    cx: &'a mut TestAppContext,
    world: &World,
    names: &[&str],
    dark: bool,
    win_size: Size<gpui::Pixels>,
) -> (Entity<WbApp>, &'a mut VisualTestContext) {
    let ids: Vec<String> = (0..names.len()).map(|i| format!("co-{i}")).collect();
    for (id, name) in ids.iter().zip(names) {
        world.company(id, name, 1_000_000, 123_456);
    }
    let list = ids.join(",");
    let mode = if dark { "true" } else { "false" };
    cx.update(bind_keys);
    let fallback = world.source(&ids[0]);
    let root = world.root.clone();
    let kept = kept_from(&world.filed(prefs(&[
        ("open_companies", &list),
        ("active_company", &ids[0]),
        ("dark", mode),
        (
            "scheme",
            if dark {
                "Wanderbooks/Dark"
            } else {
                "Wanderbooks/Light"
            },
        ),
    ])));
    let launch = Launch::Start(Start::Restore { root, fallback });
    let (view, vcx) = cx.add_window_view(move |window, cx| {
        let app = WbApp::new_kept(launch, None, Arc::new(|| {}), kept, cx);
        window.focus(app.focus_handle_ref(), cx);
        app
    });
    vcx.update(|window, cx| guard_close(&view, window, cx));
    vcx.simulate_resize(win_size);
    loaded(&view, vcx);
    (view, vcx)
}

pub fn pump_until(
    view: &Entity<WbApp>,
    cx: &mut VisualTestContext,
    what: &str,
    ok: impl Fn(&WbApp) -> bool,
) {
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        view.update(cx, |app, cx| app.pump(cx));
        cx.run_until_parked();
        if view.read_with(cx, |app, _| ok(app)) {
            return;
        }
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

pub fn loaded(view: &Entity<WbApp>, cx: &mut VisualTestContext) {
    pump_until(view, cx, "every tab's books load", |app| {
        !app.tabs().is_empty() && app.tabs().iter().all(|t| t.books.is_some())
    });
    cx.run_until_parked();
}

pub fn titles(view: &Entity<WbApp>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |app, _| app.tabs().iter().map(|t| t.title()).collect())
}

pub fn show_tab(view: &Entity<WbApp>, cx: &mut VisualTestContext, name: &str) {
    let idx = view
        .read_with(cx, |app, _| {
            app.tabs().iter().position(|t| t.company_name() == name)
        })
        .unwrap_or_else(|| panic!("no tab named `{name}`"));
    gpui_support::click(cx, &format!("tab-{idx}"));
}

pub fn close_tab(view: &Entity<WbApp>, cx: &mut VisualTestContext, name: &str) {
    let idx = view
        .read_with(cx, |app, _| {
            app.tabs().iter().position(|t| t.company_name() == name)
        })
        .unwrap_or_else(|| panic!("no tab named `{name}`"));
    gpui_support::click(cx, &format!("tab-close-{idx}"));
}

pub fn shows(cx: &mut VisualTestContext, needle: &str) -> bool {
    gpui_support::a11y_tree(cx).has_label_containing(needle)
}

pub fn three() -> (World, Co, Co, Co) {
    let w = World::new();
    let a = w.company("alpha", "Alpha Co", 1_000_000, 123_456);
    let b = w.company("beta", "Beta Co", 2_500_000, 77_777);
    let g = w.company("gamma", "Gamma Co", 500_000, 5_000);
    (w, a, b, g)
}

pub fn close_window(vcx: &mut VisualTestContext) {
    vcx.update(|w, _| w.remove_window());
    vcx.run_until_parked();
}

/// A latch: opened once, it stays open; waiters block until then.
#[derive(Default)]
pub struct Latch {
    open: Mutex<bool>,
    changed: Condvar,
}

impl Latch {
    pub fn open(&self) {
        *self.open.lock().unwrap() = true;
        self.changed.notify_all();
    }

    pub fn is_open(&self) -> bool {
        *self.open.lock().unwrap()
    }

    pub fn wait(&self) -> bool {
        let end = Instant::now() + Duration::from_secs(120);
        let mut open = self.open.lock().unwrap();
        while !*open {
            let Some(left) = end.checked_duration_since(Instant::now()) else {
                return false;
            };
            open = self.changed.wait_timeout(open, left).unwrap().0;
        }
        true
    }
}

/// An owner whose changing calls (`restore`, `back_up_now`, `agent_start`)
/// signal entry and wait to be released.
pub struct Gated {
    pub entered: Latch,
    pub release: Latch,
    pub start: Mutex<Option<AgentStart>>,
    pub asked: Mutex<Vec<String>>,
}

impl Gated {
    pub fn new() -> Arc<Gated> {
        Arc::new(Gated {
            entered: Latch::default(),
            release: Latch::default(),
            start: Mutex::new(None),
            asked: Mutex::new(Vec::new()),
        })
    }

    fn block(&self) {
        self.entered.open();
        assert!(self.release.wait(), "the test never let the call go");
    }
}

impl Owner for Gated {
    fn new_books(&self, _: &str, _: &str) -> Result<String, String> {
        Err("not here".into())
    }
    fn back_up_now(&self, _: &str) -> Result<Vec<String>, String> {
        self.block();
        Ok(vec!["Backed up.".into()])
    }
    fn plan_restore(
        &self,
        source: &str,
        id: Option<String>,
        replace: bool,
        passphrase: Option<ledger_gui::owner::Secret>,
    ) -> Result<RestorePlan, String> {
        Ok(RestorePlan {
            source: source.to_string(),
            passphrase,
            id: id.unwrap_or_else(|| "alpha".into()),
            replace,
            head: (7, "ab".repeat(32)),
            lines: vec!["The backup is whole: through event 7.".into()],
        })
    }
    fn restore(&self, plan: &RestorePlan) -> Result<Vec<String>, String> {
        self.block();
        Ok(vec![format!("Restored as \"{}\".", plan.id)])
    }
    fn connect(&self, _: Agent, _: &str) -> Result<Vec<String>, String> {
        Err("not here".into())
    }
    fn upgrade_format(&self, _: &str, _: &str) -> Result<Vec<String>, String> {
        Err("not here".into())
    }
    fn agent_start(&self, _: Agent, book: &str) -> Result<AgentStart, String> {
        self.asked.lock().unwrap().push(book.to_string());
        self.block();
        self.start
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| "no agent set".to_string())
    }
}

#[cfg(unix)]
pub fn alive(pid: u32) -> bool {
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

#[cfg(unix)]
pub fn agent_script(pidfile: &Path, body: &str) -> AgentStart {
    AgentStart::Ready {
        label: "Claude Code".into(),
        program: PathBuf::from("/bin/sh"),
        args: vec![
            "-c".into(),
            format!(
                "{body} echo $$ > '{}'; {}",
                pidfile.display(),
                "while true; do sleep 1; done"
            ),
        ],
        dir: pidfile.parent().unwrap().to_path_buf(),
        env: vec![("TERM".into(), "xterm-256color".into())],
    }
}

pub fn next_second() {
    let now = chrono::Utc::now().timestamp();
    while chrono::Utc::now().timestamp() == now {
        std::thread::yield_now();
    }
}

pub type Tree = BTreeMap<PathBuf, (Vec<u8>, u64, SystemTime)>;

pub fn tree(root: &Path) -> Tree {
    fn walk(root: &Path, d: &Path, out: &mut Tree) {
        for e in std::fs::read_dir(d).unwrap() {
            let p = e.unwrap().path();
            let m = std::fs::symlink_metadata(&p).unwrap();
            if m.is_dir() {
                walk(root, &p, out);
            } else {
                out.insert(
                    p.strip_prefix(root).unwrap().to_path_buf(),
                    (std::fs::read(&p).unwrap(), m.len(), m.modified().unwrap()),
                );
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

#[cfg(unix)]
pub fn set_read_only(root: &Path, read_only: bool) {
    fn walk(p: &Path, ro: bool) {
        let m = std::fs::symlink_metadata(p).unwrap();
        if m.is_dir() {
            if !ro {
                std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            for e in std::fs::read_dir(p).unwrap() {
                walk(&e.unwrap().path(), ro);
            }
            if ro {
                std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o555)).unwrap();
            }
        } else {
            let mode = if ro { 0o444 } else { 0o644 };
            std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode)).unwrap();
        }
    }
    walk(root, read_only);
}

#[cfg(unix)]
pub struct Writable(pub PathBuf);

#[cfg(unix)]
impl Drop for Writable {
    fn drop(&mut self) {
        if self.0.exists() {
            set_read_only(&self.0, false);
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}
