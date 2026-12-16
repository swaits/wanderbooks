//! Active dock prompt routing: when a company's in-app assistant is running,
//! every assistant prompt path uses short active wording ("Ask assistant",
//! "Reconcile", "Request W-9"), opens and focuses that company's dock, and
//! pastes the exact prompt once into the PTY input with no submission and no
//! clipboard write. When no in-app assistant is running (idle, external-only,
//! starting, ended, missing, failed, unavailable), every path keeps honest
//! clipboard copy behavior.

#![cfg(all(unix, feature = "gpui-tests"))]

#[path = "support/gpui.rs"]
mod gpui_support;

use chrono::NaiveDate;
use gpui::{ClipboardItem, Entity, TestAppContext, VisualTestContext, px, size};
use ledger_core::{AccountType, Currency, Role as PartyRole};
use ledger_gui::app::Start;
use ledger_gui::books::Books;
use ledger_gui::connections::Link;
use ledger_gui::data::Source;
use ledger_gui::nav::Route;
use ledger_gui::owner::{Agent, AgentStart, Assistant, Installer, Owner, Roster, TokenRow};
use ledger_gui::pages::parties as pm;
use ledger_gui::pages::reconciliation::reconcile_prompt;
use ledger_gui::ui::dock::AgentDock;
use ledger_gui::ui::lifecycle::Kept;
use ledger_gui::ui::{Launch, WbApp, bind_keys};
use ledger_store::Store;
use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SENTINEL: &str = "sentinel-clipboard-untouched";

fn build_day() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 3, 18).unwrap()
}

/// Later than demo's last reconciliation so at least one bank account is due.
fn view_day() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 5, 15).unwrap()
}

/// Fake owner serving a configurable roster and per-(agent, book) `agent_start` answers.
#[derive(Default)]
struct FakeOwner {
    roster: Mutex<Option<Roster>>,
    answers: Mutex<BTreeMap<(String, String), Result<AgentStart, String>>>,
    default_answer: Mutex<Option<Result<AgentStart, String>>>,
    gate: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
    asked: Mutex<Vec<String>>,
}

impl FakeOwner {
    fn serving(books: &[&str], connected_external: bool) -> Arc<Self> {
        let f = Self::default();
        let assistants = if connected_external {
            books
                .iter()
                .map(|b| Assistant {
                    book: (*b).to_string(),
                    token: "ext".into(),
                    client_name: Some("claude-code".into()),
                    client_version: Some("2.1".into()),
                    model: None,
                    connected_at: "2026-05-15T11:59:00Z".into(),
                    running: 0,
                    last: None,
                })
                .collect()
        } else {
            Vec::new()
        };
        let tokens = books
            .iter()
            .map(|b| TokenRow {
                id: format!("tok-{b}"),
                book: (*b).to_string(),
                name: "ext".into(),
                scopes: vec!["books:read".into(), "books:write".into()],
                created: "2026-03-01T00:00:00Z".into(),
            })
            .collect();
        *f.roster.lock().unwrap() = Some(Roster {
            assistants,
            tokens,
            ..Roster::default()
        });
        Arc::new(f)
    }

    fn set_answer(&self, agent: Agent, book: &str, ans: Result<AgentStart, String>) {
        self.answers
            .lock()
            .unwrap()
            .insert((agent.key().to_string(), book.to_string()), ans);
    }

    fn set_default(&self, ans: Result<AgentStart, String>) {
        *self.default_answer.lock().unwrap() = Some(ans);
    }
}

impl Owner for FakeOwner {
    fn serves(&self) -> bool {
        self.roster.lock().unwrap().is_some()
    }
    fn serve_roster(&self) -> Result<Roster, String> {
        self.roster
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| "no server".into())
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
        _: Option<ledger_gui::owner::Secret>,
    ) -> Result<ledger_gui::owner::RestorePlan, String> {
        Err("not here".into())
    }
    fn restore(&self, _: &ledger_gui::owner::RestorePlan) -> Result<Vec<String>, String> {
        Err("not here".into())
    }
    fn connect(&self, _: Agent, _: &str) -> Result<Vec<String>, String> {
        Err("not here".into())
    }
    fn upgrade_format(&self, _: &str, _: &str) -> Result<Vec<String>, String> {
        Err("not here".into())
    }
    fn agent_start(&self, agent: Agent, book: &str) -> Result<AgentStart, String> {
        let gate = self.gate.lock().unwrap().take();
        if let Some(g) = gate {
            let _ = g.recv();
        }
        self.asked.lock().unwrap().push(format!("{agent:?} {book}"));
        if let Some(ans) = self
            .answers
            .lock()
            .unwrap()
            .get(&(agent.key().to_string(), book.to_string()))
            .cloned()
        {
            return ans;
        }
        self.default_answer
            .lock()
            .unwrap()
            .clone()
            .unwrap_or_else(|| Err("no agent answer configured".into()))
    }
}

/// Stand-in CLI running on a real PTY in raw mode: records exact stdin bytes
/// into `log` without waiting for Enter, so tests observe non-submitted pastes
/// and subsequent keystrokes byte-for-byte.
fn write_capture_agent(dir: &Path, name: &str, log: &Path, bracketed: bool) -> PathBuf {
    let path = dir.join(name);
    let bp = if bracketed {
        r"printf '\033[?2004h'"
    } else {
        ""
    };
    let script = format!(
        "#!/bin/bash\nstty raw -echo\n{bp}\nprintf 'ready %s\\r\\n' {name:?}\nexec cat >> {}\n",
        shell_quote(log)
    );
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

/// Stand-in CLI that announces ready and immediately exits (ended lifecycle).
fn write_exiting_agent(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, "#!/bin/bash\necho ready-and-bye\nexit 0\n").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn shell_quote(p: &Path) -> String {
    let s = p.to_string_lossy();
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn create_book(book_dir: &Path, company_name: &str) {
    std::fs::create_dir_all(book_dir).unwrap();
    std::fs::set_permissions(book_dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    let mut store = Store::create(book_dir, Currency::USD).unwrap();
    store
        .change_settings(
            &[ledger_core::settings::Change {
                key: "company.name".into(),
                value: Some(serde_json::json!(company_name)),
            }],
            &ledger_core::settings::Source {
                decided_by: "test".into(),
                decided_on: build_day(),
                citation: None,
                note: None,
            },
        )
        .unwrap();
    let bank = store
        .add_account(
            "1000",
            "Operating Checking",
            AccountType::Asset,
            None,
            false,
        )
        .unwrap();
    let eq = store
        .add_account("3000", "Owner Equity", AccountType::Equity, None, false)
        .unwrap();
    let e = store.create_entry(build_day(), "Opening deposit").unwrap();
    let amt = ledger_core::Money::new(rust_decimal::Decimal::from(1000), Currency::USD);
    store
        .add_line(e, bank, ledger_core::Side::Debit, amt)
        .unwrap();
    store
        .add_line(e, eq, ledger_core::Side::Credit, amt)
        .unwrap();
    store.post_entry(e).unwrap();
    let _party = store
        .add_party("Riley Chen", &[PartyRole::Contractor])
        .unwrap();
}

fn root_with_books(dir: &Path, companies: &[(&str, &str)]) -> PathBuf {
    let root = dir.join("root");
    std::fs::create_dir_all(root.join(ledger_store::root::BOOKS_DIR)).unwrap();
    for d in [&root, &root.join(ledger_store::root::BOOKS_DIR)] {
        std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    std::fs::write(root.join(ledger_store::root::MARKER_FILE), "").unwrap();
    for (id, name) in companies {
        create_book(&root.join(ledger_store::root::BOOKS_DIR).join(id), name);
    }
    root
}

fn source_for(root: &Path, id: &str) -> Source {
    Source {
        data_dir: root.join(ledger_store::root::BOOKS_DIR).join(id),
        today: Some(view_day()),
    }
}

fn open_books<'a>(
    app: &'a mut TestAppContext,
    root: &Path,
    ids: &[&str],
    owner: Arc<FakeOwner>,
    kept: Kept,
) -> (Entity<WbApp>, &'a mut VisualTestContext) {
    app.update(bind_keys);
    let mut kept = kept;
    kept.set("first_connect_done", "1".into());
    kept.set(&ledger_gui::app::open_key(root), ids.join(","));
    let launch = Launch::Start(Start::Restore {
        root: root.to_path_buf(),
        fallback: source_for(root, ids[0]),
    });
    let owner_dyn: Arc<dyn Owner> = owner;
    let (view, cx) = app.add_window_view(move |window, cx| {
        let v = WbApp::new_kept(launch, Some(owner_dyn), Arc::new(|| {}), kept, cx);
        window.focus(v.focus_handle_ref(), cx);
        v
    });
    cx.simulate_resize(size(px(1440.0), px(920.0)));
    let noon: chrono::DateTime<chrono::Utc> = "2026-05-15T12:00:00Z".parse().unwrap();
    until(cx, "books loaded and server roster known", |cx| {
        cx.executor().advance_clock(Duration::from_millis(600));
        view.update(cx, |v, cx| {
            v.set_now(noon);
            v.pump(cx);
            let _ = v.drive_connections(false, cx);
            v.tabs().len() == ids.len()
                && v.tabs().iter().all(|t| t.books.is_some())
                && (0..v.tabs().len()).all(|i| v.status_of(i).link != Link::Unknown)
        })
    });
    (view, cx)
}

fn until(
    cx: &mut VisualTestContext,
    what: &str,
    mut ok: impl FnMut(&mut VisualTestContext) -> bool,
) {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        if ok(cx) {
            return;
        }
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn until_log_contains(cx: &mut VisualTestContext, log: &Path, needle: &[u8]) -> Vec<u8> {
    let mut got = Vec::new();
    until(cx, "pty log bytes", |_| {
        got = std::fs::read(log).unwrap_or_default();
        got.windows(needle.len()).any(|w| w == needle)
    });
    got
}

fn reset_log(log: &Path) {
    let _ = std::fs::write(log, b"");
}

fn set_sentinel(cx: &mut VisualTestContext) {
    cx.write_to_clipboard(ClipboardItem::new_string(SENTINEL.into()));
}

fn clipboard(cx: &mut VisualTestContext) -> String {
    cx.read_from_clipboard()
        .and_then(|c| c.text())
        .unwrap_or_default()
}

/// Scroll `#page-scroll` so `selector` sits inside the visible scroll viewport,
/// then click its center. Needed at phone height (360x400) and when the dock is
/// open over tall pages.
fn scroll_and_click(cx: &mut VisualTestContext, selector: &str) {
    for _ in 0..8 {
        let target = gpui_support::require_bounds(cx, selector);
        let Some(scroll) = gpui_support::bounds(cx, "page-scroll") else {
            break;
        };
        let cy = target.center().y;
        if cy >= scroll.top() + px(2.0) && cy <= scroll.bottom() - px(2.0) {
            break;
        }
        let dy = scroll.center().y - cy;
        cx.simulate_event(gpui::ScrollEvent {
            position: scroll.center(),
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.0), dy)),
            modifiers: gpui::Modifiers::none(),
            touch_phase: gpui::TouchPhase::Moved,
            source: gpui::ScrollSource::Pointer,
        });
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
    }
    gpui_support::click(cx, selector);
}

fn dock_of(view: &Entity<WbApp>, cx: &mut VisualTestContext, tab: usize) -> Entity<AgentDock> {
    view.read_with(cx, |v, _| v.tabs()[tab].dock.clone().unwrap())
}

fn books_of(view: &Entity<WbApp>, cx: &mut VisualTestContext, tab: usize) -> Arc<Books> {
    view.read_with(cx, |v, _| v.tabs()[tab].books.clone().unwrap())
}

fn ready_agent(dir: &Path, label: &str, program: PathBuf) -> Result<AgentStart, String> {
    Ok(AgentStart::Ready {
        label: label.into(),
        program,
        args: vec![],
        dir: dir.to_path_buf(),
        env: vec![("TERM".into(), "xterm-256color".into())],
    })
}

fn prompt_targets(b: &Books) -> [(Route, &'static str, String, &'static str, &'static str); 4] {
    // 1. Overview attention prompt
    let att_prompt = b.attention[0].prompt.clone();

    // 2. Accounts reconcile prompt
    let (acc_id, due) = b
        .reconcilable_accounts()
        .into_iter()
        .find_map(|id| b.reconciliation_due(id).map(|d| (id, d)))
        .expect("demo books at 2026-05-15 have a bank account due for reconciliation");
    let rec_prompt = reconcile_prompt(b, acc_id, due);

    // 3. Party W-9 prompt
    let party = b
        .ledger
        .parties()
        .find(|p| p.w9.is_none() && pm::w9_status(b, p) == pm::W9Status::Missing)
        .expect("demo books have a party missing W-9");
    let w9 = pm::collect_w9_prompt(b, party);

    // 4. Shared header ask-assistant on Company
    let company_prompt =
        ledger_gui::connect::sentence(b.company_name(), "change a company setting");

    [
        (
            Route::Overview,
            "copy-prompt-0",
            att_prompt,
            "Ask assistant",
            "Copy assistant prompt",
        ),
        (
            Route::Account(acc_id),
            "copy-reconcile-prompt",
            rec_prompt,
            "Reconcile",
            "Copy",
        ),
        (
            Route::Party(party.id),
            "party-w9-prompt",
            w9,
            "Request W-9",
            "Copy assistant prompt",
        ),
        (
            Route::Company,
            "ask-assistant",
            company_prompt,
            "Ask assistant",
            "Ask your assistant",
        ),
    ]
}

fn expect_bracketed(prompt: &str) -> Vec<u8> {
    format!("\x1b[200~{prompt}\x1b[201~").into_bytes()
}

/// Core + Reach: Every prompt path (Overview, Accounts reconcile, Party W-9,
/// shared header incl. Company) × BOTH supported CLIs (Claude Code & Codex) ×
/// open AND collapsed dock + responsive 360x400..1440x920 + exact input once,
/// no submission, focus + edit, no clipboard write, non-prompt value copy preserved.
#[test]
fn running_in_app_agents_route_all_four_prompt_paths_for_both_clis() {
    let mut app = TestAppContext::single();
    let dir = tempfile::tempdir().unwrap();
    let root = root_with_books(dir.path(), &[("acme", "Acme Studio")]);
    let home = dir.path().join("home-acme");
    std::fs::create_dir_all(&home).unwrap();

    let claude_log = dir.path().join("claude.log");
    let codex_log = dir.path().join("codex.log");
    let claude_bin = write_capture_agent(dir.path(), "claude", &claude_log, true);
    let codex_bin = write_capture_agent(dir.path(), "codex", &codex_log, true);

    let owner = FakeOwner::serving(&["acme"], false);
    owner.set_answer(
        Agent::Claude,
        "acme",
        ready_agent(&home, "Claude Code", claude_bin),
    );
    owner.set_answer(Agent::Codex, "acme", ready_agent(&home, "Codex", codex_bin));

    let (view, cx) = open_books(&mut app, &root, &["acme"], owner, Kept::default());
    let dock = dock_of(&view, cx, 0);
    let b = books_of(&view, cx, 0);
    let targets = prompt_targets(&b);

    // Open dock to start Claude Code.
    gpui_support::click(cx, "dock-toggle");
    until(cx, "claude ready", |cx| {
        dock.read_with(cx, |d, _| {
            d.screen().unwrap_or_default().contains("ready claude")
        })
    });

    let mut routed_checks = 0usize;
    for (agent, log) in [(Agent::Claude, &claude_log), (Agent::Codex, &codex_log)] {
        if agent == Agent::Codex {
            gpui_support::click(cx, "dock-codex");
            until(cx, "codex ready", |cx| {
                dock.read_with(cx, |d, _| {
                    d.screen().unwrap_or_default().contains("ready codex")
                })
            });
        }

        for (i, (route, selector, expected_prompt, active_word, _)) in targets.iter().enumerate() {
            // Test both open dock and collapsed dock (no hidden copy when collapsed!).
            for collapsed in [false, true] {
                if collapsed {
                    dock.update(cx, |d, cx| d.set_open(false, cx));
                    cx.update(|w, _| w.refresh());
                    cx.run_until_parked();
                    assert!(dock.read_with(cx, |d, _| !d.is_open()));
                }
                // Check responsive widths (360x400 on alternating paths, 1440x920 on others).
                let (w, h) = if (i + usize::from(collapsed)) % 2 == 1 {
                    (360.0, 400.0)
                } else {
                    (1440.0, 920.0)
                };
                gpui_support::resize(cx, w, h);
                gpui_support::go(&view, cx, route.clone());

                // Active wording in a11y tree: never copy wording, never "agent".
                let tree = gpui_support::a11y_tree(cx);
                let node = tree
                    .by_element_id(selector)
                    .unwrap_or_else(|| panic!("missing a11y node for {selector} on {route:?}"));
                let label = node.label.as_deref().unwrap_or("");
                assert!(
                    label.contains(active_word),
                    "{agent:?} {selector} label={label:?}, want {active_word:?}"
                );
                assert!(
                    !label.to_lowercase().contains("copy"),
                    "{agent:?} {selector} still has copy wording: {label:?}"
                );
                assert!(
                    !label.to_lowercase().contains("agent"),
                    "{agent:?} {selector} must say assistant, not agent: {label:?}"
                );
                let btn_bounds = gpui_support::require_bounds(cx, selector);
                assert!(
                    btn_bounds.right() <= px(w),
                    "{selector} overflowed width {w}: {btn_bounds:?}"
                );

                reset_log(log);
                set_sentinel(cx);
                scroll_and_click(cx, selector);

                // Dock MUST be open and focused, clipboard UNTOUCHED, no "asked" popover.
                assert!(
                    dock.read_with(cx, |d, _| d.is_open()),
                    "{agent:?} {selector} (collapsed={collapsed}) must open dock"
                );
                assert!(
                    cx.update(|window, cx| dock.read(cx).has_keyboard(window)),
                    "{agent:?} {selector} (collapsed={collapsed}) must focus dock"
                );
                assert_eq!(
                    clipboard(cx),
                    SENTINEL,
                    "{agent:?} {selector} (collapsed={collapsed}) must not write clipboard"
                );
                assert!(
                    gpui_support::bounds(cx, "asked").is_none(),
                    "{agent:?} {selector} must not show copy popover"
                );

                // Fake PTY received exact prompt ONCE, NO submission (\r or \n).
                let want = expect_bracketed(expected_prompt);
                let got = until_log_contains(cx, log, &want);
                std::thread::sleep(Duration::from_millis(80));
                let after_wait = std::fs::read(log).unwrap_or_default();
                assert_eq!(
                    after_wait, want,
                    "{agent:?} {selector} must deliver exact prompt once without submit"
                );
                assert!(
                    !after_wait.contains(&b'\r') && !after_wait.contains(&b'\n'),
                    "{agent:?} {selector} auto-submitted! bytes={:?}",
                    String::from_utf8_lossy(&after_wait)
                );

                // User can immediately edit and submit without clicking dock again.
                cx.simulate_input(" +ok");
                gpui_support::keystrokes(cx, "enter");
                let edited = until_log_contains(cx, log, b" +ok\r");
                assert!(edited.ends_with(b" +ok\r"));
                let _ = got;
                routed_checks += 1;
            }
        }
    }
    assert_eq!(routed_checks, 16, "4 paths x 2 CLIs x open/collapsed");

    // Value copy buttons still copy to clipboard while in-app assistant runs!
    gpui_support::resize(cx, 1440.0, 920.0);
    let acc_id = b.reconcilable_accounts()[0];
    gpui_support::go(&view, cx, Route::Account(acc_id));
    reset_log(&codex_log);
    set_sentinel(cx);
    gpui_support::click(cx, "copy-code");
    assert_ne!(
        clipboard(cx),
        SENTINEL,
        "value copy must still use clipboard"
    );
    std::thread::sleep(Duration::from_millis(80));
    assert!(
        std::fs::read(&codex_log).unwrap_or_default().is_empty(),
        "value copy must never paste into dock"
    );

    // Every remaining `ask-assistant` route shows active wording and routes to the dock.
    for (route, what) in [
        (Route::Accounts, "add an account to the chart"),
        (Route::Assets, "add a fixed asset"),
        (Route::Receivables, "create a new invoice"),
        (Route::Payables, "enter a new bill"),
        (Route::Projects, "add a project"),
        (Route::Transactions, "record a new transaction"),
        (Route::Parties, "add a customer or vendor"),
        (Route::Documents, "attach a receipt or document"),
    ] {
        gpui_support::go(&view, cx, route.clone());
        let label = gpui_support::a11y_tree(cx)
            .by_element_id("ask-assistant")
            .and_then(|n| n.label.clone())
            .unwrap_or_default();
        assert_eq!(label, "Ask assistant", "{route:?}");
        reset_log(&codex_log);
        set_sentinel(cx);
        gpui_support::click(cx, "ask-assistant");
        let want = expect_bracketed(&ledger_gui::connect::sentence(b.company_name(), what));
        assert_eq!(until_log_contains(cx, &codex_log, &want), want);
        assert_eq!(clipboard(cx), SENTINEL);
    }
}

/// All non-running states (idle, external-only, starting, ended, missing,
/// failed, unavailable) keep honest copy behavior across all 4 prompt paths.
#[test]
fn non_running_states_keep_honest_clipboard_fallback_across_all_paths() {
    let mut app = TestAppContext::single();
    let dir = tempfile::tempdir().unwrap();
    let root = root_with_books(dir.path(), &[("acme", "Acme Studio")]);
    let home = dir.path().join("home-acme");
    std::fs::create_dir_all(&home).unwrap();

    // 1. External-only connected + Idle in-app dock.
    let owner = FakeOwner::serving(&["acme"], true);
    let (view, cx) = open_books(&mut app, &root, &["acme"], owner.clone(), Kept::default());
    let dock = dock_of(&view, cx, 0);
    let b = books_of(&view, cx, 0);
    let targets = prompt_targets(&b);

    let assert_all_four_copy =
        |view: &Entity<WbApp>, cx: &mut VisualTestContext, state_name: &str| {
            for (route, selector, expected_prompt, _, fallback_word) in &targets {
                gpui_support::go(view, cx, route.clone());
                let tree = gpui_support::a11y_tree(cx);
                let label = tree
                    .by_element_id(selector)
                    .and_then(|n| n.label.as_deref())
                    .unwrap_or("");
                assert!(
                    label.contains(fallback_word),
                    "state={state_name} {selector} label={label:?}, want {fallback_word:?}"
                );
                set_sentinel(cx);
                scroll_and_click(cx, selector);
                assert_eq!(
                    clipboard(cx),
                    *expected_prompt,
                    "state={state_name} {selector} must copy exact prompt"
                );
            }
        };

    // State: Idle + External-only connected.
    assert_all_four_copy(&view, cx, "external-only+idle");

    // State: Starting (gated agent_start).
    let (open_gate, gate_rx) = std::sync::mpsc::channel();
    *owner.gate.lock().unwrap() = Some(gate_rx);
    owner.set_default(Ok(AgentStart::Missing(Installer {
        label: "Claude Code".into(),
        command: "curl -fsSL https://claude.ai/install.sh | bash".into(),
        page: "https://code.claude.com/docs/en/setup".into(),
    })));
    gpui_support::click(cx, "dock-toggle");
    until(cx, "dock starting", |cx| {
        dock.read_with(cx, |d, _| {
            d.shown() == ledger_gui::ui::dock::Shown::Starting
        })
    });
    assert_all_four_copy(&view, cx, "starting");

    // State: Missing (release gate -> Missing installer).
    open_gate.send(()).unwrap();
    until(cx, "dock missing", |cx| {
        dock.read_with(cx, |d, _| {
            matches!(d.shown(), ledger_gui::ui::dock::Shown::Missing(_))
        })
    });
    assert_all_four_copy(&view, cx, "missing");

    // State: Failed.
    owner.set_default(Err("start failed".into()));
    gpui_support::click(cx, "dock-start");
    until(cx, "dock failed", |cx| {
        dock.read_with(cx, |d, _| {
            matches!(d.shown(), ledger_gui::ui::dock::Shown::Failed(_))
        })
    });
    assert_all_four_copy(&view, cx, "failed");

    // State: Ended (exits right after start).
    let exiting = write_exiting_agent(dir.path(), "claude-exit");
    owner.set_default(ready_agent(&home, "Claude Code", exiting));
    gpui_support::click(cx, "dock-start");
    until(cx, "dock exited and Start button returned", |cx| {
        dock.read_with(cx, |d, _| {
            d.screen().unwrap_or_default().contains("ready-and-bye")
        }) && gpui_support::bounds(cx, "dock-start").is_some()
    });
    assert_all_four_copy(&view, cx, "ended");

    // State: Unavailable (not offered).
    let live_log = dir.path().join("unavail.log");
    let live_bin = write_capture_agent(dir.path(), "claude-live", &live_log, true);
    owner.set_default(ready_agent(&home, "Claude Code", live_bin));
    gpui_support::click(cx, "dock-start");
    until(cx, "live running before pretending unavailable", |cx| {
        dock.read_with(cx, |d, _| {
            d.screen().unwrap_or_default().contains("ready claude-live")
        })
    });
    {
        let _hidden = ledger_gui::dock::pretend_not_offered();
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        assert_all_four_copy(&view, cx, "unavailable");
    }
    assert!(
        std::fs::read(&live_log).unwrap_or_default().is_empty(),
        "unavailable dock must receive nothing"
    );
}

/// Cross-company isolation: prompts on company A never reach company B's dock,
/// and an idle tab never routes into another tab's running dock.
#[test]
fn prompts_never_cross_companies() {
    let mut app = TestAppContext::single();
    let dir = tempfile::tempdir().unwrap();
    let root = root_with_books(
        dir.path(),
        &[("acme", "Acme Studio"), ("beta", "Beta Works")],
    );
    let home_a = dir.path().join("home-acme");
    let home_b = dir.path().join("home-beta");
    std::fs::create_dir_all(&home_a).unwrap();
    std::fs::create_dir_all(&home_b).unwrap();

    let log_a = dir.path().join("acme.log");
    let log_b = dir.path().join("beta.log");
    let bin_a = write_capture_agent(dir.path(), "claude-a", &log_a, true);
    let bin_b = write_capture_agent(dir.path(), "claude-b", &log_b, true);

    let owner = FakeOwner::serving(&["acme", "beta"], false);
    owner.set_answer(
        Agent::Claude,
        "acme",
        ready_agent(&home_a, "Claude Code", bin_a),
    );
    owner.set_answer(
        Agent::Claude,
        "beta",
        ready_agent(&home_b, "Claude Code", bin_b),
    );

    let (view, cx) = open_books(&mut app, &root, &["acme", "beta"], owner, Kept::default());
    let dock_a = dock_of(&view, cx, 0);
    let dock_b = dock_of(&view, cx, 1);

    // Start only Acme's dock; Beta stays idle.
    gpui_support::click(cx, "tab-0");
    gpui_support::click(cx, "dock-toggle");
    until(cx, "acme dock ready", |cx| {
        dock_a.read_with(cx, |d, _| {
            d.screen().unwrap_or_default().contains("ready claude-a")
        })
    });

    // Switch to Beta (idle): clicking prompt must copy, NEVER paste into Acme!
    gpui_support::click(cx, "tab-1");
    gpui_support::go(&view, cx, Route::Company);
    set_sentinel(cx);
    gpui_support::click(cx, "ask-assistant");
    assert_ne!(clipboard(cx), SENTINEL, "idle tab Beta must copy");
    std::thread::sleep(Duration::from_millis(80));
    assert!(
        std::fs::read(&log_a).unwrap_or_default().is_empty(),
        "Beta click must never reach Acme's running dock"
    );

    // Now start Beta's dock too: each tab routes strictly to its own dock.
    gpui_support::click(cx, "dock-toggle");
    until(cx, "beta dock ready", |cx| {
        dock_b.read_with(cx, |d, _| {
            d.screen().unwrap_or_default().contains("ready claude-b")
        })
    });

    reset_log(&log_a);
    reset_log(&log_b);
    set_sentinel(cx);
    gpui_support::click(cx, "ask-assistant");
    let beta_books = books_of(&view, cx, 1);
    let beta_want = expect_bracketed(&ledger_gui::connect::sentence(
        beta_books.company_name(),
        "change a company setting",
    ));
    assert_eq!(until_log_contains(cx, &log_b, &beta_want), beta_want);
    assert_eq!(clipboard(cx), SENTINEL);
    assert!(
        std::fs::read(&log_a).unwrap_or_default().is_empty(),
        "Beta route must not leak to Acme"
    );

    // Switch back to Acme and route Overview prompt.
    gpui_support::click(cx, "tab-0");
    gpui_support::go(&view, cx, Route::Overview);
    reset_log(&log_a);
    reset_log(&log_b);
    set_sentinel(cx);
    scroll_and_click(cx, "copy-prompt-0");
    let acme_books = books_of(&view, cx, 0);
    let acme_want = expect_bracketed(&acme_books.attention[0].prompt);
    assert_eq!(until_log_contains(cx, &log_a, &acme_want), acme_want);
    assert_eq!(clipboard(cx), SENTINEL);
    assert!(
        std::fs::read(&log_b).unwrap_or_default().is_empty(),
        "Acme route must not leak to Beta"
    );
}

/// Control & newline injection: untrusted book text containing ESC, bracketed
/// paste breakout (`\x1b[201~`), CR, LF, Ctrl-C, Ctrl-D, C1 CSI, Unicode line
/// separators can never auto-submit or inject terminal controls (both bracketed
/// and non-bracketed PTYs).
#[test]
fn untrusted_control_and_newline_input_never_submits_or_injects() {
    let mut app = TestAppContext::single();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    std::fs::create_dir_all(root.join(ledger_store::root::BOOKS_DIR)).unwrap();
    for d in [&root, &root.join(ledger_store::root::BOOKS_DIR)] {
        std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    std::fs::write(root.join(ledger_store::root::MARKER_FILE), "").unwrap();
    let book_dir = root.join(ledger_store::root::BOOKS_DIR).join("evil");
    std::fs::create_dir_all(&book_dir).unwrap();
    std::fs::set_permissions(&book_dir, std::fs::Permissions::from_mode(0o700)).unwrap();

    // Craft a book and exercise hostile control characters (embedded ESC,
    // bracketed-paste breakout `\x1b[201~`, CR, LF, Ctrl-C, Ctrl-D, C1 CSI,
    // Unicode line/paragraph separators) through WbApp::deliver_prompt on both
    // bracketed and non-bracketed live PTY agents.
    let hostile = "Evil\x1b[201~\r\nDROP\x03\x04\x1b[31m\u{009b}201~\u{2028}\u{2029}Co";
    let mut store = Store::create(&book_dir, Currency::USD).unwrap();
    store
        .change_settings(
            &[ledger_core::settings::Change {
                key: "company.name".into(),
                value: Some(serde_json::json!("Evil Co")),
            }],
            &ledger_core::settings::Source {
                decided_by: "test".into(),
                decided_on: build_day(),
                citation: None,
                note: None,
            },
        )
        .unwrap();
    let bank = store
        .add_account("1000", "Checking", AccountType::Asset, None, false)
        .unwrap();
    let eq = store
        .add_account("3000", "Owner Equity", AccountType::Equity, None, false)
        .unwrap();
    let e = store.create_entry(build_day(), "Opening deposit").unwrap();
    let amt = ledger_core::Money::new(rust_decimal::Decimal::from(100), Currency::USD);
    store
        .add_line(e, bank, ledger_core::Side::Debit, amt)
        .unwrap();
    store
        .add_line(e, eq, ledger_core::Side::Credit, amt)
        .unwrap();
    store.post_entry(e).unwrap();
    let party = store
        .add_party("Contractor Co", &[PartyRole::Contractor])
        .unwrap();
    drop(store);

    let home = dir.path().join("home-evil");
    std::fs::create_dir_all(&home).unwrap();
    let bp_log = dir.path().join("bp.log");
    let raw_log = dir.path().join("raw.log");
    let bp_bin = write_capture_agent(dir.path(), "claude-bp", &bp_log, true);
    let raw_bin = write_capture_agent(dir.path(), "codex-raw", &raw_log, false);

    let owner = FakeOwner::serving(&["evil"], false);
    owner.set_answer(
        Agent::Claude,
        "evil",
        ready_agent(&home, "Claude Code", bp_bin),
    );
    owner.set_answer(Agent::Codex, "evil", ready_agent(&home, "Codex", raw_bin));

    let (view, cx) = open_books(&mut app, &root, &["evil"], owner, Kept::default());
    let dock = dock_of(&view, cx, 0);

    // Start Claude (bracketed paste on).
    gpui_support::click(cx, "dock-toggle");
    until(cx, "bp ready", |cx| {
        dock.read_with(cx, |d, _| {
            d.screen().unwrap_or_default().contains("ready claude-bp")
        })
    });

    for (agent, log, bracketed) in [
        (Agent::Claude, &bp_log, true),
        (Agent::Codex, &raw_log, false),
    ] {
        if agent == Agent::Codex {
            gpui_support::click(cx, "dock-codex");
            until(cx, "raw ready", |cx| {
                dock.read_with(cx, |d, _| {
                    d.screen().unwrap_or_default().contains("ready codex-raw")
                })
            });
        }
        // 1. UI prompt routes deliver without trailing CR/LF on both bracketed & non-bracketed PTYs.
        for (route, selector) in [
            (Route::Company, "ask-assistant"),
            (Route::Party(party), "party-w9-prompt"),
            (Route::Account(bank), "copy-reconcile-prompt"),
        ] {
            gpui_support::go(&view, cx, route.clone());
            reset_log(log);
            scroll_and_click(cx, selector);
            let _ = until_log_contains(cx, log, b"In ");
            std::thread::sleep(Duration::from_millis(60));
            let bytes = std::fs::read(log).unwrap_or_default();
            let inner: &[u8] = if bracketed {
                assert!(
                    bytes.starts_with(b"\x1b[200~") && bytes.ends_with(b"\x1b[201~"),
                    "{agent:?} {selector} missing bracketed wrapper: {bytes:?}"
                );
                &bytes[6..bytes.len() - 6]
            } else {
                &bytes[..]
            };
            assert!(
                !inner.contains(&b'\r') && !inner.contains(&b'\n') && !inner.contains(&0x1b),
                "{agent:?} {selector} leaked CR/LF/ESC: {inner:?}"
            );
        }
        // 2. Hostile untrusted prompt payload: ESC, bracketed-paste breakout, CR, LF,
        //    Ctrl-C, Ctrl-D, C1 CSI, Unicode line separators all neutralized.
        reset_log(log);
        set_sentinel(cx);
        let routed = view.update_in(cx, |v, w, cx| {
            v.deliver_prompt(format!("Prefix {hostile} Suffix"), w, cx)
        });
        assert!(routed);
        assert_eq!(clipboard(cx), SENTINEL);
        let _ = until_log_contains(cx, log, b"Suffix");
        std::thread::sleep(Duration::from_millis(60));
        let bytes = std::fs::read(log).unwrap_or_default();
        let inner: &[u8] = if bracketed {
            assert!(bytes.starts_with(b"\x1b[200~") && bytes.ends_with(b"\x1b[201~"));
            &bytes[6..bytes.len() - 6]
        } else {
            &bytes[..]
        };
        let inner_str = std::str::from_utf8(inner).unwrap();
        assert_eq!(inner_str, "Prefix Evil[201~ DROP[31m201~  Co Suffix");
        assert!(
            !inner_str
                .chars()
                .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')),
            "control/newline leaked: {inner_str:?}"
        );
        assert!(!inner.contains(&b'\r') && !inner.contains(&b'\n') && !inner.contains(&0x1b));
    }
}
