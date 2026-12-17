//! The agent dock's neutral PTY session and terminal emulation (plan P11b,
//! D-27): runs Claude Code (the default) or Codex in the book's books home
//! over a real PTY, toolkit-free.
//!
//! ```text
//! GOAL: the owner talks to the agent that keeps the books without leaving
//!       the app, and never has to: any other agent, anywhere, reaches the
//!       same books through the MCP.
//! SOURCE: D-27 (the dock, the books home, "never required"); D-32 (no
//!         helper, no confinement: the agent is an ordinary child process
//!         of the viewer's program, started through the [`Owner`]); D-54;
//!         Q-7 (Codex asks about trusting the folder itself).
//! INVARIANTS:
//!   1. The dock writes nothing of the books. The agent it runs writes
//!      through the books server like any other agent; the viewer stays
//!      read-only (tests/read_only.rs).
//!   2. The agent runs in the book's books home, a folder holding only its
//!      pointer and settings; the dock never runs anything in the data
//!      root and never marks a folder trusted.
//!   3. An agent that isn't installed is offered through its vendor's
//!      installer (a command to copy and a page); nothing is installed by
//!      the app and no agent is bundled.
//!   4. Keystrokes go to the agent only while the dock has the keyboard
//!      (a click gives it, a click elsewhere takes it away): the viewer's
//!      own shortcuts work everywhere else. Ctrl-C is the agent's.
//!   5. The terminal is as large as the panel: resizing the panel resizes
//!      the agent's terminal, which redraws.
//!   6. The agent chosen and whether the dock is open are the viewer's
//!      preferences, remembered; they are not the books'.
//!   7. Offered only where it has been checked to work (Linux and macOS):
//!      a ConPTY agent on Windows must pass the four checks (it starts,
//!      `/login` works, resize redraws, Ctrl-C reaches it) before it is.
//!   8. The agent belongs to its tab. A session dropped (its tab closed,
//!      the agent restarted) is shut down, its child hung up on (SIGHUP)
//!      and reaped, its terminal closed; one that has not gone
//!      [`AGENT_GRACE`] later is killed (SIGKILL, that pid alone, which
//!      this dock started) and reaped. Keep draining output until then.
//!      A final write can block on a full terminal, and macOS may also
//!      wait for output to drain on exit. On Windows the agent ends when its
//!      pty is dropped; no kill after a grace (its pty type has no child
//!      handle). The reaping is a thread of the tab's, so the tab can say
//!      when nothing of its agent is left.
//!   9. An agent's last output is never lost to the viewer reading its
//!      screen: the dock holds the terminal only with the PTY thread's
//!      lease ([`Session::locked`]), so that thread's read of output
//!      followed by the agent's hang-up always parses what it read.
//! ```

use alacritty_terminal::event::{Event as TermEvent, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config, Term, TermMode, point_to_viewport, viewport_to_point};
use alacritty_terminal::tty;
use alacritty_terminal::vte::ansi::{Color as TermColor, NamedColor, Rgb};
use std::borrow::Cow;
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

thread_local! {
    /// Set by a test, for its own thread only (each test runs on one).
    static HIDDEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether the dock is offered on this system (INVARIANT 7).
pub fn offered() -> bool {
    cfg!(unix) && !HIDDEN.get()
}

/// A test seam: while the returned guard lives, this thread's windows draw
/// as they do on a system that offers no dock (Windows), whatever system
/// this is, so that a picture of that window can be blessed anywhere. It
/// touches no other thread, so tests running side by side do not see it.
pub fn pretend_not_offered() -> impl Drop {
    struct Hidden;
    impl Drop for Hidden {
        fn drop(&mut self) {
            HIDDEN.set(false);
        }
    }
    HIDDEN.set(true);
    Hidden
}

/// A size in character cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cells {
    /// Columns.
    pub cols: u16,
    /// Rows.
    pub rows: u16,
}

impl Dimensions for Cells {
    fn total_lines(&self) -> usize {
        self.rows as usize
    }
    fn screen_lines(&self) -> usize {
        self.rows as usize
    }
    fn columns(&self) -> usize {
        self.cols as usize
    }
}

/// What the terminal tells the dock: it listens for the emulator's events.
#[derive(Clone)]
struct Proxy {
    wake: Arc<dyn Fn() + Send + Sync>,
    to_pty: Arc<Mutex<Option<EventLoopSender>>>,
    size: Arc<Mutex<WindowSize>>,
    exited: Arc<AtomicBool>,
    title: Arc<Mutex<String>>,
}

impl Proxy {
    fn write(&self, text: String) {
        if let Some(tx) = self
            .to_pty
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            let _ = tx.send(Msg::Input(Cow::Owned(text.into_bytes())));
        }
    }
}

impl EventListener for Proxy {
    fn send_event(&self, event: TermEvent) {
        match event {
            TermEvent::Wakeup | TermEvent::Bell => (self.wake)(),
            // The terminal's own answers to the program's questions.
            TermEvent::PtyWrite(text) => self.write(text),
            TermEvent::TextAreaSizeRequest(format) => {
                let size = *self.size.lock().unwrap_or_else(|e| e.into_inner());
                self.write(format(size));
            }
            TermEvent::Title(t) => {
                *self.title.lock().unwrap_or_else(|e| e.into_inner()) = t;
                (self.wake)();
            }
            TermEvent::ResetTitle => {
                self.title.lock().unwrap_or_else(|e| e.into_inner()).clear();
            }
            TermEvent::ChildExit(_) | TermEvent::Exit => {
                self.exited.store(true, Ordering::SeqCst);
                (self.wake)();
            }
            _ => {}
        }
    }
}

type PtyThread = std::thread::JoinHandle<(
    EventLoop<tty::Pty, Proxy>,
    alacritty_terminal::event_loop::State,
)>;

/// An agent running on a terminal of its own.
pub struct Session {
    term: Arc<FairMutex<Term<Proxy>>>,
    to_pty: EventLoopSender,
    size: Arc<Mutex<WindowSize>>,
    cells: Cells,
    exited: Arc<AtomicBool>,
    title: Arc<Mutex<String>>,
    /// The child's pid, where it is known (Unix); Windows has none.
    pid: Option<u32>,
    /// A nonblocking handle for draining output during shutdown (Unix).
    output: Option<std::fs::File>,
    /// Waits for the event loop's thread to end and drops what it returns,
    /// the PTY with it (which hangs up on the child and reaps it).
    end: Option<PtyThread>,
    /// The session's count in its tab's threads, until it is reaped.
    ticket: Option<crate::jobs::Ticket>,
}

/// How long a dropped session's child has to end after the hang-up before
/// it is killed (INVARIANT 8).
pub const AGENT_GRACE: std::time::Duration = std::time::Duration::from_secs(2);

/// End a dropped session's child: wait for its hang-up to be answered,
/// kill it if it is not within [`AGENT_GRACE`], and reap it, reading what
/// it writes meanwhile (INVARIANT 8).
fn reap(
    end: PtyThread,
    pid: Option<u32>,
    output: Option<std::fs::File>,
    ticket: Option<crate::jobs::Ticket>,
) {
    let work = move || {
        // Dropped last, after the terminal's last handle.
        let _ticket = ticket;
        let Some(mut output) = output else {
            // ConPTY has no separate child handle or output to drain.
            drop(end.join());
            return;
        };
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        // The hang-up and the wait for the child are the PTY's drop: it
        // blocks for as long as the child does not end.
        let dropper = std::thread::Builder::new()
            .name("dock-pty-drop".into())
            .spawn(move || {
                drop(end.join());
                let _ = done_tx.send(());
            });
        let Ok(dropper) = dropper else {
            return;
        };
        let grace_ends = Instant::now() + AGENT_GRACE;
        let mut to_kill = pid;
        let mut pause = Duration::ZERO;
        let mut buf = [0; 16 * 1024];
        while done_rx.recv_timeout(pause) == Err(RecvTimeoutError::Timeout) {
            if Instant::now() >= grace_ends
                && let Some(pid) = to_kill.take()
            {
                kill(pid);
            }
            // One read a turn, so endless output does not put off the kill.
            pause = match output.read(&mut buf) {
                Ok(1..) => Duration::ZERO,
                #[cfg(unix)]
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => wait_for_output(&output),
                // EOF or a terminal error: just wait for the child.
                _ => Duration::from_millis(10),
            };
        }
        let _ = dropper.join();
    };
    // Without a thread to do it on, it is not done at all (the process is
    // ending, or the system is out of threads): the PTY's own drop at
    // thread end still hangs up.
    let _ = std::thread::Builder::new()
        .name("dock-reaper".into())
        .spawn(work);
}

/// Sleeping between bursts can use up the grace just refilling a small
/// macOS PTY buffer. Wake as soon as it refills, checking the deadline
/// at least every 10 ms even when the child is silent.
#[cfg(unix)]
fn wait_for_output(output: &std::fs::File) -> Duration {
    use std::os::fd::AsRawFd;
    let mut fd = libc::pollfd {
        fd: output.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: one writable pollfd, borrowing a live descriptor for this call.
    let ready = unsafe { libc::poll(&mut fd, 1, 10) };
    if ready == 0 || fd.revents & libc::POLLIN != 0 {
        Duration::ZERO
    } else {
        // Hang-up or a persistent poll error must not cause a busy loop.
        Duration::from_millis(10)
    }
}

/// SIGKILL the child this dock started and has hung up on.
#[cfg(unix)]
fn kill(pid: u32) {
    if let Ok(pid) = libc::pid_t::try_from(pid) {
        // SAFETY: a plain signal to the pid of a child this process
        // started and has not yet reaped (its PTY's drop is still
        // waiting for it).
        unsafe {
            libc::kill(pid, libc::SIGKILL);
        }
    }
}

/// Windows: alacritty_terminal's ConPTY exposes no child handle or pid
/// (only a exit watcher), so there is nothing to kill after a grace; the
/// agent ends when its pty is dropped.
#[cfg(not(unix))]
fn kill(_pid: u32) {}

/// The terminal, held by its lease for as long as it is held (see
/// [`Session::locked`]). The terminal is dropped before the lease, so the
/// PTY thread is let in only once the terminal is free.
struct Held<G, L> {
    term: G,
    _lease: L,
}

impl<G: std::ops::Deref<Target = Term<Proxy>>, L> std::ops::Deref for Held<G, L> {
    type Target = Term<Proxy>;
    fn deref(&self) -> &Term<Proxy> {
        &self.term
    }
}

impl<G: std::ops::DerefMut<Target = Term<Proxy>>, L> std::ops::DerefMut for Held<G, L> {
    fn deref_mut(&mut self) -> &mut Term<Proxy> {
        &mut self.term
    }
}

impl Session {
    /// Lock the terminal for the dock's own reading and writing of it.
    ///
    /// Take the PTY thread's lease before the lock and keep it until the
    /// lock is let go. The PTY thread takes the lease first of all, then
    /// only *tries* the lock for each read and, when it is held, reads on
    /// without parsing; if the next read is the hang-up of an agent that
    /// has just ended (`EIO` on Linux), alacritty_terminal 0.26 returns
    /// that error with the bytes read so far unparsed, and the agent's
    /// last output (its goodbye, or its error) is lost. Holding the lease
    /// means the lock is never held while the PTY thread has the lease,
    /// so its try never fails. Never call this with the terminal already
    /// held on the same thread.
    fn locked(&self) -> Held<impl std::ops::DerefMut<Target = Term<Proxy>>, impl Sized> {
        let lease = self.term.lease();
        let term = self.term.lock_unfair();
        Held {
            term,
            _lease: lease,
        }
    }
    /// Run `program args` in `dir` with `env` added, on a terminal of `cells`;
    /// `wake` is called when there is something new to draw.
    pub fn spawn(
        program: &std::path::Path,
        args: &[String],
        dir: &std::path::Path,
        env: &[(String, String)],
        cells: Cells,
        wake: Arc<dyn Fn() + Send + Sync>,
        jobs: &crate::jobs::Spawner,
    ) -> Result<Session, String> {
        let window = WindowSize {
            num_lines: cells.rows,
            num_cols: cells.cols,
            cell_width: 1,
            cell_height: 1,
        };
        let options = tty::Options {
            shell: Some(tty::Shell::new(
                program.to_string_lossy().into_owned(),
                args.to_vec(),
            )),
            working_directory: Some(dir.to_path_buf()),
            drain_on_exit: true,
            env: env.iter().cloned().collect(),
            #[cfg(windows)]
            escape_args: true,
        };
        let ticket = jobs.ticket("dock agent", crate::jobs::Hold::Free);
        let pty = tty::new(&options, window, 0).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        let pid = Some(pty.child().id());
        #[cfg(not(unix))]
        let pid = None;
        #[cfg(unix)]
        let output = Some(pty.file().try_clone().map_err(|e| e.to_string())?);
        #[cfg(not(unix))]
        let output = None;
        let exited = Arc::new(AtomicBool::new(false));
        let to_pty = Arc::new(Mutex::new(None));
        let size = Arc::new(Mutex::new(window));
        let title = Arc::new(Mutex::new(String::new()));
        let proxy = Proxy {
            wake,
            to_pty: to_pty.clone(),
            size: size.clone(),
            exited: exited.clone(),
            title: title.clone(),
        };
        let term = Arc::new(FairMutex::new(Term::new(
            Config::default(),
            &cells,
            proxy.clone(),
        )));
        let event_loop =
            EventLoop::new(term.clone(), proxy, pty, true, false).map_err(|e| e.to_string())?;
        let sender = event_loop.channel();
        *to_pty.lock().unwrap_or_else(|e| e.into_inner()) = Some(sender.clone());
        // Its thread ends on Shutdown, and its terminal's child with it
        // (its drop, reaped by `reap`).
        let handle = event_loop.spawn();
        Ok(Session {
            term,
            to_pty: sender,
            size,
            cells,
            exited,
            title,
            pid,
            output,
            end: Some(handle),
            ticket: Some(ticket),
        })
    }

    /// Send keystrokes (or anything else the program is to read).
    pub fn write(&self, bytes: impl Into<Cow<'static, [u8]>>) {
        let bytes = bytes.into();
        if !bytes.is_empty() {
            let _ = self.to_pty.send(Msg::Input(bytes));
        }
    }

    /// Make the terminal `cells` large (the program is told, and redraws).
    pub fn resize(&mut self, cells: Cells) {
        if cells == self.cells || cells.cols == 0 || cells.rows == 0 {
            return;
        }
        self.cells = cells;
        let window = WindowSize {
            num_lines: cells.rows,
            num_cols: cells.cols,
            cell_width: 1,
            cell_height: 1,
        };
        *self.size.lock().unwrap_or_else(|e| e.into_inner()) = window;
        self.locked().resize(cells);
        let _ = self.to_pty.send(Msg::Resize(window));
    }

    /// The terminal's size now.
    pub fn cells(&self) -> Cells {
        self.cells
    }

    /// Whether the program has ended.
    pub fn exited(&self) -> bool {
        self.exited.load(Ordering::SeqCst)
            || self
                .end
                .as_ref()
                .is_none_or(std::thread::JoinHandle::is_finished)
    }

    /// The window title the program set, if any.
    pub fn title(&self) -> String {
        self.title.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The screen as text, a line each, trailing blanks cut (tests and
    /// accessibility).
    pub fn text(&self) -> String {
        let term = self.locked();
        let (rows, cols) = (term.screen_lines(), term.columns());
        let mut out = Vec::new();
        for line in 0..rows {
            let start = Point::new(Line(line as i32), Column(0));
            let end = Point::new(Line(line as i32), Column(cols - 1));
            out.push(term.bounds_to_string(start, end).trim_end().to_string());
        }
        out.join("\n")
    }

    /// The program's application-cursor and bracketed-paste modes.
    pub fn modes(&self) -> (bool, bool) {
        let mode = *self.locked().mode();
        (
            mode.contains(TermMode::APP_CURSOR),
            mode.contains(TermMode::BRACKETED_PASTE),
        )
    }

    /// Send a key's bytes, the view back at the bottom first (typing
    /// scrolls back down, as a terminal does).
    pub fn type_key(&self, bytes: Vec<u8>) {
        self.locked().scroll_display(Scroll::Bottom);
        self.write(bytes);
    }

    /// Paste `text` as the program asked for it (bracketed or not).
    pub fn paste(&self, text: &str) {
        let (_, bracketed) = self.modes();
        self.write(paste_bytes(text, bracketed));
    }

    /// A freshly spawned process may still flush its input or read a menu.
    /// Only the agent can signal that its input accepts bracketed pastes.
    pub fn accepts_prompts(&self) -> bool {
        !self.exited() && self.modes().1
    }

    /// Queue a single paste for editing. If the agent is no longer accepting
    /// pastes, let the caller offer a copy instead of typing raw keystrokes.
    pub fn paste_prompt(&self, text: &str) -> bool {
        let bytes = prompt_paste_bytes(text);
        let mut term = self.locked();
        if bytes.is_empty() || self.exited() || !term.mode().contains(TermMode::BRACKETED_PASTE) {
            return false;
        }
        term.scroll_display(Scroll::Bottom);
        term.selection = None;
        self.to_pty.send(Msg::Input(Cow::Owned(bytes))).is_ok()
    }

    /// Start a selection at a cell of the screen (`line` from the top).
    pub fn select_from(&self, line: usize, col: usize) {
        let mut term = self.locked();
        let at = self.viewport_point(&term, line, col);
        term.selection = Some(Selection::new(SelectionType::Simple, at, Side::Left));
    }

    /// Stretch the selection to a cell of the screen.
    pub fn select_to(&self, line: usize, col: usize) {
        let mut term = self.locked();
        let at = self.viewport_point(&term, line, col);
        if let Some(sel) = term.selection.as_mut() {
            sel.update(at, Side::Right);
        }
    }

    /// Drop the selection.
    pub fn clear_selection(&self) {
        self.locked().selection = None;
    }

    /// The selected text, if any.
    pub fn selection_text(&self) -> Option<String> {
        self.locked().selection_to_string()
    }

    /// Scroll the view by `lines` (up is positive).
    pub fn scroll(&self, lines: i32) {
        if lines != 0 {
            self.locked().scroll_display(Scroll::Delta(lines));
        }
    }

    fn viewport_point(&self, term: &Term<Proxy>, line: usize, col: usize) -> Point {
        let col = col.min(self.cells.cols.saturating_sub(1) as usize);
        let line = line.min(self.cells.rows.saturating_sub(1) as usize);
        viewport_to_point(term.grid().display_offset(), Point::new(line, Column(col)))
    }

    /// The screen as it is to be drawn: every cell's character, colors and
    /// look, the selection, and the cursor. Colors come from `fg` and `bg`
    /// (the theme's) and the 16-color table for `dark`.
    pub fn screen_cells(&self, dark: bool, fg: Rgb, bg: Rgb) -> Screen {
        let term = self.locked();
        let content = term.renderable_content();
        let offset = content.display_offset;
        let mut cells = Vec::new();
        for cell_at in content.display_iter {
            let Some(vp) = point_to_viewport(offset, cell_at.point) else {
                continue;
            };
            let flags = cell_at.cell.flags;
            if flags.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }
            let bold = flags.contains(Flags::BOLD);
            let mut cfg = term_rgb(cell_at.cell.fg, dark, fg, bg, bold);
            let mut cbg = term_rgb(cell_at.cell.bg, dark, fg, bg, false);
            if flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut cfg, &mut cbg);
            }
            if flags.contains(Flags::DIM) {
                cfg.1 *= 0.7;
            }
            let c = cell_at.cell.c;
            cells.push(ScreenCell {
                line: vp.line,
                col: vp.column.0,
                c: if c == '\0' || flags.contains(Flags::HIDDEN) {
                    ' '
                } else {
                    c
                },
                fg: cfg,
                bg: (cbg.0 != bg).then_some(cbg),
                wide: flags.contains(Flags::WIDE_CHAR),
                underline: flags.intersects(Flags::ALL_UNDERLINES),
                selected: content
                    .selection
                    .is_some_and(|sel| sel.contains(cell_at.point)),
            });
        }
        let cursor = (content.mode.contains(TermMode::SHOW_CURSOR))
            .then(|| point_to_viewport(offset, content.cursor.point))
            .flatten()
            .map(|vp| (vp.line, vp.column.0));
        Screen {
            cells,
            cursor,
            size: self.cells,
        }
    }
}

/// One cell of the screen, as it is to be drawn ([`Session::screen_cells`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenCell {
    /// Its line, from the top of the view.
    pub line: usize,
    /// Its column.
    pub col: usize,
    /// The character (a blank for none or hidden).
    pub c: char,
    /// Its color and opacity.
    pub fg: (Rgb, f32),
    /// Its background, where not the terminal's own.
    pub bg: Option<(Rgb, f32)>,
    /// Two columns wide.
    pub wide: bool,
    /// Underlined.
    pub underline: bool,
    /// Inside the selection.
    pub selected: bool,
}

/// The screen to draw: its cells, the cursor (line, column) where shown.
#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    /// The cells, line by line.
    pub cells: Vec<ScreenCell>,
    /// Where the cursor is, if it is shown.
    pub cursor: Option<(usize, usize)>,
    /// The terminal's size.
    pub size: Cells,
}

/// What a paste sends: line ends as Return, wrapped in the bracketed-paste
/// marks when the program asked for them.
pub fn paste_bytes(text: &str, bracketed: bool) -> Vec<u8> {
    let t = text.replace("\r\n", "\r").replace('\n', "\r");
    if bracketed {
        format!("\x1b[200~{t}\x1b[201~").into_bytes()
    } else {
        t.into_bytes()
    }
}

/// Bytes for inserting a prompt into an assistant's input without submitting
/// it: line breaks become spaces and control characters (including ESC and C1
/// controls) are stripped so untrusted text can never inject keys or Enter.
fn prompt_paste_bytes(text: &str) -> Vec<u8> {
    let clean: String = text
        .replace("\r\n", "\n")
        .chars()
        .filter_map(|c| match c {
            '\r' | '\n' | '\t' | '\u{0085}' | '\u{2028}' | '\u{2029}' => Some(' '),
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect();
    if clean.is_empty() {
        Vec::new()
    } else {
        paste_bytes(&clean, true)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.to_pty.send(Msg::Shutdown);
        if let Some(end) = self.end.take() {
            reap(end, self.pid, self.output.take(), self.ticket.take());
        }
    }
}

/// A key as a terminal knows it, whatever toolkit reported it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TermKey {
    Enter,
    Backspace,
    Tab,
    Escape,
    Up,
    Down,
    Right,
    Left,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    Delete,
    /// F1 to F12.
    F(u8),
    Space,
    /// A key that types a character (its unshifted name).
    Char(char),
}

/// The modifiers a terminal sends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TermMods {
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
}

/// The bytes a key sends to a program on a terminal (None: nothing, or the
/// key's text comes separately as typed text).
pub fn term_key_bytes(key: TermKey, mods: TermMods, app_cursor: bool) -> Option<Vec<u8>> {
    // xterm's modifier parameter: 1 + shift 1 + alt 2 + ctrl 4.
    let param = 1 + u8::from(mods.shift) + 2 * u8::from(mods.alt) + 4 * u8::from(mods.ctrl);
    let csi = |final_byte: char| -> Vec<u8> {
        if param == 1 {
            format!("\x1b[{final_byte}").into_bytes()
        } else {
            format!("\x1b[1;{param}{final_byte}").into_bytes()
        }
    };
    let arrow = |final_byte: char| -> Vec<u8> {
        if param == 1 && app_cursor {
            format!("\x1bO{final_byte}").into_bytes()
        } else {
            csi(final_byte)
        }
    };
    let tilde = |n: u8| -> Vec<u8> {
        if param == 1 {
            format!("\x1b[{n}~").into_bytes()
        } else {
            format!("\x1b[{n};{param}~").into_bytes()
        }
    };
    let with_alt = |mut b: Vec<u8>| {
        if mods.alt {
            b.insert(0, 0x1b);
        }
        b
    };
    Some(match key {
        TermKey::Enter if mods.shift => b"\n".to_vec(),
        TermKey::Enter => with_alt(b"\r".to_vec()),
        TermKey::Backspace if mods.ctrl => vec![0x08],
        TermKey::Backspace => with_alt(vec![0x7f]),
        TermKey::Tab if mods.shift => b"\x1b[Z".to_vec(),
        TermKey::Tab => b"\t".to_vec(),
        TermKey::Escape => vec![0x1b],
        TermKey::Up => arrow('A'),
        TermKey::Down => arrow('B'),
        TermKey::Right => arrow('C'),
        TermKey::Left => arrow('D'),
        TermKey::Home => arrow('H'),
        TermKey::End => arrow('F'),
        TermKey::PageUp => tilde(5),
        TermKey::PageDown => tilde(6),
        TermKey::Insert => tilde(2),
        TermKey::Delete => tilde(3),
        TermKey::F(1) => b"\x1bOP".to_vec(),
        TermKey::F(2) => b"\x1bOQ".to_vec(),
        TermKey::F(3) => b"\x1bOR".to_vec(),
        TermKey::F(4) => b"\x1bOS".to_vec(),
        TermKey::F(n @ 5..=12) => tilde([15, 17, 18, 19, 20, 21, 23, 24][usize::from(n - 5)]),
        TermKey::F(_) => return None,
        TermKey::Space if mods.ctrl => vec![0],
        TermKey::Space => return None,
        // Ctrl-A to Ctrl-Z (Ctrl-C included: it is the agent's, INVARIANT 4),
        // Alt adding the escape; text typed with Alt is the key's too.
        TermKey::Char(c) if mods.ctrl || mods.alt => {
            if mods.ctrl && c.is_ascii_alphabetic() {
                with_alt(vec![c.to_ascii_lowercase() as u8 - b'a' + 1])
            } else if mods.ctrl {
                match c {
                    '[' => vec![0x1b],
                    '\\' => vec![0x1c],
                    ']' => vec![0x1d],
                    '/' => vec![0x1f],
                    _ => return None,
                }
            } else {
                let c = if mods.shift {
                    c.to_ascii_uppercase()
                } else {
                    c.to_ascii_lowercase()
                };
                with_alt(c.to_string().into_bytes())
            }
        }
        TermKey::Char(_) => return None,
    })
}

/// The 16 colors of the terminal's palette, dark or light.
pub fn ansi16_rgb(dark: bool) -> [Rgb; 16] {
    let c = |r, g, b| Rgb { r, g, b };
    if dark {
        [
            c(0x1c, 0x1c, 0x22),
            c(0xe0, 0x6c, 0x75),
            c(0x7f, 0xc0, 0x6e),
            c(0xe5, 0xc0, 0x7b),
            c(0x61, 0xaf, 0xef),
            c(0xc6, 0x78, 0xdd),
            c(0x56, 0xb6, 0xc2),
            c(0xc8, 0xcc, 0xd4),
            c(0x5c, 0x63, 0x70),
            c(0xf0, 0x8b, 0x93),
            c(0x98, 0xd3, 0x87),
            c(0xf0, 0xd0, 0x8f),
            c(0x7b, 0xc0, 0xf8),
            c(0xd8, 0x92, 0xea),
            c(0x73, 0xcb, 0xd6),
            c(0xf2, 0xf4, 0xf8),
        ]
    } else {
        [
            c(0x1b, 0x1b, 0x1f),
            c(0xb9, 0x1c, 0x1c),
            c(0x15, 0x80, 0x3d),
            c(0x8a, 0x5a, 0x00),
            c(0x1d, 0x4e, 0xd8),
            c(0x86, 0x25, 0xa8),
            c(0x0e, 0x74, 0x90),
            c(0x6b, 0x6b, 0x74),
            c(0x4a, 0x4a, 0x52),
            c(0xdc, 0x26, 0x26),
            c(0x16, 0xa3, 0x4a),
            c(0xa1, 0x62, 0x07),
            c(0x25, 0x63, 0xeb),
            c(0xa8, 0x55, 0xf7),
            c(0x08, 0x91, 0xb2),
            c(0x9c, 0x9c, 0xa4),
        ]
    }
}

/// A color the terminal asks for, toolkit-free: the color and its opacity.
pub fn term_rgb(c: TermColor, dark: bool, fg: Rgb, bg: Rgb, bold: bool) -> (Rgb, f32) {
    let table = ansi16_rgb(dark);
    let solid = |c: Rgb| (c, 1.0);
    match c {
        TermColor::Spec(rgb) => solid(rgb),
        TermColor::Indexed(i) => solid(match i {
            0..=7 if bold => table[i as usize + 8],
            0..=15 => table[i as usize],
            16..=231 => {
                let n = i - 16;
                let level = |v: u8| if v == 0 { 0 } else { 55 + 40 * v };
                Rgb {
                    r: level(n / 36),
                    g: level(n % 36 / 6),
                    b: level(n % 6),
                }
            }
            _ => {
                let v = 8 + 10 * (i - 232);
                Rgb { r: v, g: v, b: v }
            }
        }),
        TermColor::Named(n) => match n {
            NamedColor::Foreground | NamedColor::BrightForeground | NamedColor::Cursor => solid(fg),
            NamedColor::Background => solid(bg),
            NamedColor::DimForeground => (fg, 0.6),
            n if (n as usize) < 8 && bold => solid(table[n as usize + 8]),
            n if (n as usize) < 16 => solid(table[n as usize]),
            n => {
                let i = (n as usize).saturating_sub(NamedColor::DimBlack as usize);
                (table[i.min(7)], 0.7)
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_become_what_a_terminal_sends() {
        let none = TermMods::default();
        let ctrl = TermMods { ctrl: true, ..none };
        let shift = TermMods {
            shift: true,
            ..none
        };
        let alt = TermMods { alt: true, ..none };
        assert_eq!(
            term_key_bytes(TermKey::Char('c'), ctrl, false),
            Some(vec![3])
        );
        assert_eq!(
            term_key_bytes(TermKey::Char('d'), ctrl, false),
            Some(vec![4])
        );
        assert_eq!(
            term_key_bytes(TermKey::Char('a'), ctrl, false),
            Some(vec![1])
        );
        assert_eq!(
            term_key_bytes(TermKey::Enter, none, false),
            Some(b"\r".to_vec())
        );
        assert_eq!(
            term_key_bytes(TermKey::Backspace, none, false),
            Some(vec![0x7f])
        );
        assert_eq!(
            term_key_bytes(TermKey::Escape, none, false),
            Some(vec![0x1b])
        );
        assert_eq!(
            term_key_bytes(TermKey::Up, none, false),
            Some(b"\x1b[A".to_vec())
        );
        assert_eq!(
            term_key_bytes(TermKey::Up, none, true),
            Some(b"\x1bOA".to_vec())
        );
        assert_eq!(
            term_key_bytes(TermKey::Left, ctrl, true),
            Some(b"\x1b[1;5D".to_vec()),
            "a modifier takes the arrow out of application mode"
        );
        assert_eq!(
            term_key_bytes(TermKey::Delete, none, false),
            Some(b"\x1b[3~".to_vec())
        );
        assert_eq!(
            term_key_bytes(TermKey::Tab, shift, false),
            Some(b"\x1b[Z".to_vec())
        );
        assert_eq!(
            term_key_bytes(TermKey::Char('b'), alt, false),
            Some(b"\x1bb".to_vec())
        );
        // Plain letters are typed text, not keys.
        assert_eq!(term_key_bytes(TermKey::Char('a'), none, false), None);
        assert_eq!(term_key_bytes(TermKey::Space, none, false), None);
    }

    #[test]
    fn prompt_paste_strips_controls_and_never_submits() {
        let plain = "In my Wanderbooks books for Acme, please add an account.";
        assert_eq!(
            prompt_paste_bytes(plain),
            format!("\x1b[200~{plain}\x1b[201~").into_bytes()
        );

        let hostile =
            "A\x1b[201~\r\nB\rC\nD\tE\x03\x04\x1b[31m\x7f\u{0085}\u{009b}201~\u{2028}\u{2029}F";
        let bp = prompt_paste_bytes(hostile);
        assert!(bp.starts_with(b"\x1b[200~") && bp.ends_with(b"\x1b[201~"));
        let inner = std::str::from_utf8(&bp[6..bp.len() - 6]).unwrap();
        assert_eq!(inner, "A[201~ B C D E[31m 201~  F");
        assert!(!inner.chars().any(|c| c.is_control()));

        assert!(prompt_paste_bytes("").is_empty());
        assert!(prompt_paste_bytes("\x1b\x03\x04").is_empty());
    }

    #[test]
    fn colors_follow_the_terminals_palette() {
        let fg = Rgb {
            r: 255,
            g: 255,
            b: 255,
        };
        let bg = Rgb { r: 0, g: 0, b: 0 };
        let red = term_rgb(TermColor::Named(NamedColor::Red), true, fg, bg, false);
        assert_eq!(red, (ansi16_rgb(true)[1], 1.0));
        let bold_red = term_rgb(TermColor::Named(NamedColor::Red), true, fg, bg, true);
        assert_eq!(bold_red, (ansi16_rgb(true)[9], 1.0));
        assert_eq!(
            term_rgb(
                TermColor::Named(NamedColor::Foreground),
                true,
                fg,
                bg,
                false
            ),
            (fg, 1.0)
        );
        assert_eq!(
            term_rgb(
                TermColor::Spec(Rgb { r: 1, g: 2, b: 3 }),
                true,
                fg,
                bg,
                false
            ),
            (Rgb { r: 1, g: 2, b: 3 }, 1.0)
        );
        // The 6x6x6 cube and the grays.
        assert_eq!(
            term_rgb(TermColor::Indexed(16), true, fg, bg, false),
            (Rgb { r: 0, g: 0, b: 0 }, 1.0)
        );
        assert_eq!(
            term_rgb(TermColor::Indexed(231), true, fg, bg, false),
            (
                Rgb {
                    r: 255,
                    g: 255,
                    b: 255
                },
                1.0
            )
        );
        assert_eq!(
            term_rgb(TermColor::Indexed(232), true, fg, bg, false),
            (Rgb { r: 8, g: 8, b: 8 }, 1.0)
        );
    }

    /// Output written just before the agent ends reaches the screen even
    /// while the viewer holds the terminal (the screen being drawn) as the
    /// agent writes and exits (INVARIANT 9). Without the lease, the PTY
    /// thread's read took the output, found the terminal held, read again,
    /// met the hang-up and dropped what it had read.
    #[cfg(target_os = "linux")]
    #[test]
    fn last_output_survives_the_terminal_being_held_as_the_agent_ends() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("bye");
        std::fs::write(&program, "#!/bin/bash\necho ready-and-bye\nexit 0\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let jobs = crate::jobs::Jobs::new();
        let session = Session::spawn(
            &program,
            &[],
            dir.path(),
            &[("TERM".into(), "xterm-256color".into())],
            Cells { cols: 80, rows: 24 },
            Arc::new(|| {}),
            &jobs.spawner(),
        )
        .unwrap();
        let pid = libc::id_t::from(session.pid.unwrap());
        {
            // Held across the agent's write and its end: wait (without
            // reaping it) until the child has ended.
            let _held = session.locked();
            let end = Instant::now() + Duration::from_secs(20);
            loop {
                // SAFETY: a zeroed siginfo_t is a valid out-parameter, and
                // WNOWAIT leaves the child for the PTY thread to reap.
                let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
                let got = unsafe {
                    libc::waitid(
                        libc::P_PID,
                        pid,
                        &mut info,
                        libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
                    )
                };
                // Already reaped (ECHILD) is as good as ended.
                // SAFETY: waitid filled `info` in when it returned 0.
                if got != 0 || unsafe { info.si_pid() } != 0 {
                    break;
                }
                assert!(Instant::now() < end, "the agent never ended");
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        let end = Instant::now() + Duration::from_secs(20);
        while !(session.exited() && session.text().contains("ready-and-bye")) {
            assert!(
                Instant::now() < end,
                "the agent's last output was lost: exited={} screen={:?}",
                session.exited(),
                session.text().trim()
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
