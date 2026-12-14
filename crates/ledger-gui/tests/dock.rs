//! The agent dock (ui/dock.rs, plan P11b, D-27): it runs the chosen agent in
//! the book's books home, the agent's output reaches the panel, keys and
//! Ctrl-C reach the agent, a resize redraws; an agent that isn't installed
//! is offered through its vendor's installer; the dock writes nothing of
//! the books. Linux and macOS (a PTY); Windows is not offered.
//!
//! Pure preference-key checks run by default; full `WbApp` + PTY integration
//! checks run under `gpui-tests` (`src/ui/dock.rs` also unit-tests the
//! standalone `AgentDock` widget).

#![cfg(unix)]

use ledger_gui::owner::Agent;

#[test]
fn dock_agent_preference_keys_round_trip() {
    assert_eq!(Agent::from_key("codex"), Some(Agent::Codex));
    assert_eq!(Agent::from_key("claude"), Some(Agent::Claude));
    assert_eq!(Agent::from_key("unknown"), None);
    assert_eq!(Agent::Claude.key(), "claude");
    assert_eq!(Agent::Codex.key(), "codex");
}

#[cfg(feature = "gpui-tests")]
#[path = "support/gpui.rs"]
mod gpui_support;

#[cfg(feature = "gpui-tests")]
mod gpui_tests {
    use super::gpui_support;

    use chrono::NaiveDate;
    use gpui::{Entity, TestAppContext, VisualTestContext, px, size};
    use ledger_core::Currency;
    use ledger_gui::app::Start;
    use ledger_gui::data::Source;
    use ledger_gui::owner::{Agent, AgentStart, Installer, Owner, RestorePlan};
    use ledger_gui::ui::dock::{AgentDock, Shown};
    use ledger_gui::ui::lifecycle::Kept;
    use ledger_gui::ui::{Launch, WbApp, bind_keys};
    use ledger_store::Store;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    /// An owner that only answers `agent_start`, and remembers what it was asked.
    #[derive(Default)]
    struct Fake {
        answer: Mutex<Option<Result<AgentStart, String>>>,
        asked: Mutex<Vec<String>>,
    }

    impl Owner for Fake {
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
        ) -> Result<RestorePlan, String> {
            Err("not here".into())
        }
        fn restore(&self, _: &RestorePlan) -> Result<Vec<String>, String> {
            Err("not here".into())
        }
        fn connect(&self, _: Agent, _: &str) -> Result<Vec<String>, String> {
            Err("not here".into())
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
                .unwrap_or_else(|| Err("no answer set".into()))
        }
    }

    /// Books in a data root, named `acme`.
    fn books() -> (tempfile::TempDir, PathBuf, Source) {
        let dir = tempfile::Builder::new()
            .prefix("wb-gui-dock-")
            .tempdir()
            .unwrap();
        std::fs::write(dir.path().join(ledger_store::root::MARKER_FILE), b"").unwrap();
        let book = dir.path().join("books").join("acme");
        std::fs::create_dir_all(&book).unwrap();
        drop(Store::create(&book, Currency::USD).unwrap());
        let source = Source {
            data_dir: book.clone(),
            today: NaiveDate::from_ymd_opt(2026, 10, 15),
        };
        (dir, book, source)
    }

    /// A stand-in `claude`: says where it is, answers a typed line, and reports
    /// Ctrl-C and a resize (`stty size`) without ending.
    fn fake_claude(dir: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("claude");
        std::fs::write(
            &path,
            r#"#!/bin/bash
echo "fake-agent in $(basename "$(pwd)")"
trap 'echo got-interrupt' INT
trap 'echo "size $(stty size)"' WINCH
echo ready
# A whole second: macOS's /bin/bash is 3.2, whose `read -t` takes no
# fraction (the portable job found it).
while true; do
  if read -r -t 1 line; then echo "you-said: $line"; fi
done
"#,
        )
        .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    fn open_with(
        cx: &mut TestAppContext,
        source: Source,
        owner: Arc<dyn Owner>,
        kept: Kept,
    ) -> (Entity<WbApp>, &mut VisualTestContext) {
        cx.update(bind_keys);
        let launch = Launch::Start(Start::Only(source));
        let (view, cx) = cx.add_window_view(move |window, cx| {
            let app = WbApp::new_kept(launch, Some(owner), Arc::new(|| {}), kept, cx);
            window.focus(app.focus_handle_ref(), cx);
            app
        });
        cx.simulate_resize(size(px(1200.0), px(900.0)));
        until(cx, "books loaded", |cx| {
            view.update(cx, |app, cx| {
                app.pump(cx);
                app.tab().is_some_and(|t| t.books.is_some())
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
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
            if ok(cx) {
                return;
            }
            assert!(Instant::now() < end, "never: {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn until_screen(dock: &Entity<AgentDock>, cx: &mut VisualTestContext, want: &str) -> String {
        until(cx, want, |cx| {
            dock.read_with(cx, |d, _| d.screen().unwrap_or_default().contains(want))
        });
        dock.read_with(cx, |d, _| d.screen().unwrap_or_default())
    }

    #[test]
    fn dock_runs_the_chosen_agent() {
        let mut app = TestAppContext::single();
        let cx = &mut app;
        let fake = Arc::new(Fake::default());
        let tools = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        let home = home.path().join("acme");
        std::fs::create_dir_all(&home).unwrap();
        *fake.answer.lock().unwrap() = Some(Ok(AgentStart::Ready {
            label: "Claude Code".into(),
            program: fake_claude(tools.path()),
            args: vec![],
            dir: home,
            env: vec![("TERM".into(), "xterm-256color".into())],
        }));
        let (_dir, book, source) = books();
        let before = std::fs::read(book.join("journal.jsonl")).ok();
        let (view, cx) = open_with(cx, source, fake.clone(), Kept::default());
        let dock = view.read_with(cx, |app, _| app.tab().unwrap().dock.clone().unwrap());

        assert!(
            dock.read_with(cx, |d, _| !d.is_open() && d.screen().is_none()),
            "nothing runs until the dock is opened"
        );
        assert!(fake.asked.lock().unwrap().is_empty());

        // Opened: the chosen agent (Claude Code, the default) is started for
        // this book, in its books home; its output reaches the panel.
        gpui_support::click(cx, "dock-toggle");
        let screen = until_screen(&dock, cx, "ready");
        assert!(
            fake.asked
                .lock()
                .unwrap()
                .contains(&"Claude acme".to_string())
        );
        assert!(screen.contains("fake-agent in acme"), "{screen}");

        // Typed text reaches it once the terminal is focused.
        gpui_support::click(cx, "dock-terminal");
        cx.simulate_input("hello");
        gpui_support::keystrokes(cx, "enter");
        until_screen(&dock, cx, "you-said: hello");

        // Ctrl-C reaches the agent as an interrupt, and it goes on.
        gpui_support::keystrokes(cx, "ctrl-c");
        until_screen(&dock, cx, "got-interrupt");

        // A resize redraws: the program is told the new size.
        let before_size = dock.read_with(cx, |d, _| d.cells()).unwrap();
        gpui_support::resize(cx, 800.0, 900.0);
        until(cx, "smaller dock terminal", |cx| {
            dock.read_with(cx, |d, _| d.cells())
                .is_some_and(|after| after.cols < before_size.cols)
        });
        let after = dock.read_with(cx, |d, _| d.cells()).unwrap();
        assert!(
            after.cols < before_size.cols,
            "{before_size:?} -> {after:?}"
        );
        until_screen(&dock, cx, &format!("size {} {}", after.rows, after.cols));

        // Closing the window ends the agent with it (the session is dropped).
        let watch = view.read_with(cx, |app, _| app.tab().unwrap().jobs().watch());
        drop(dock);
        drop(view);
        cx.update(|w, _| w.remove_window());
        cx.run_until_parked();
        assert!(
            watch.wait_ended(Duration::from_secs(10)),
            "dock jobs still running: {:?}",
            watch.running()
        );
        // The dock wrote nothing of the books.
        assert_eq!(std::fs::read(book.join("journal.jsonl")).ok(), before);
    }

    #[test]
    fn agent_missing_offers_the_installer() {
        let mut app = TestAppContext::single();
        let cx = &mut app;
        let fake = Arc::new(Fake::default());
        *fake.answer.lock().unwrap() = Some(Ok(AgentStart::Missing(Installer {
            label: "Claude Code".into(),
            command: "curl -fsSL https://claude.ai/install.sh | bash".into(),
            page: "https://code.claude.com/docs/en/setup".into(),
        })));
        let (_dir, _book, source) = books();
        let (view, cx) = open_with(cx, source, fake, Kept::default());
        let dock = view.read_with(cx, |app, _| app.tab().unwrap().dock.clone().unwrap());

        gpui_support::click(cx, "dock-toggle");
        until(cx, "missing installer shown", |cx| {
            dock.read_with(cx, |d, _| matches!(d.shown(), Shown::Missing(_)))
        });
        dock.read_with(cx, |d, _| match d.shown() {
            Shown::Missing(inst) => {
                assert_eq!(inst.label, "Claude Code");
                assert_eq!(
                    inst.command,
                    "curl -fsSL https://claude.ai/install.sh | bash"
                );
                assert_eq!(inst.page, "https://code.claude.com/docs/en/setup");
            }
            other => panic!("expected Shown::Missing, got {other:?}"),
        });
        gpui_support::require_bounds(cx, "dock-copy");
        gpui_support::click(cx, "dock-copy");
        assert_eq!(
            cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
            Some("curl -fsSL https://claude.ai/install.sh | bash")
        );
        // Nothing runs; nothing was installed by the app.
        assert!(dock.read_with(cx, |d, _| d.screen().is_none()));
    }

    #[test]
    fn a_chosen_agent_and_an_open_dock_are_kept() {
        let mut app = TestAppContext::single();
        let cx = &mut app;
        let fake = Arc::new(Fake::default());
        *fake.answer.lock().unwrap() = Some(Ok(AgentStart::Missing(Installer {
            label: "Codex".into(),
            command: "npm i -g @openai/codex".into(),
            page: "https://example.invalid".into(),
        })));
        let (_dir1, _book1, source1) = books();
        let kept = Kept::in_memory([
            ("dock_agent".to_string(), "codex".to_string()),
            ("dock_open".to_string(), "true".to_string()),
        ]);
        let (view, vcx) = open_with(cx, source1, fake.clone(), kept);
        view.update(vcx, |app, cx| {
            let dock = app.tab().unwrap().dock.as_ref().unwrap().read(cx);
            assert_eq!(dock.agent(), Agent::Codex);
            assert!(dock.is_open());
            app.save(cx);
            assert_eq!(app.kept().get("dock_agent").as_deref(), Some("codex"));
            assert_eq!(app.kept().get("dock_open").as_deref(), Some("true"));
        });
        drop(view);
        vcx.update(|w, _| w.remove_window());
        vcx.run_until_parked();

        let (_dir2, _book2, source2) = books();
        let (view2, vcx2) = open_with(cx, source2, fake, Kept::default());
        view2.read_with(vcx2, |app, cx| {
            let dock = app.tab().unwrap().dock.as_ref().unwrap().read(cx);
            assert_eq!(dock.agent(), Agent::Claude, "Claude Code is the default");
            assert!(!dock.is_open());
        });
    }
}
