//! The agent dock in GPUI: the panel along the bottom of a company's tab
//! that runs Claude Code or Codex on a terminal of its own.
//!
//! ```text
//! GOAL: the GPUI viewer's dock, with every rule of the egui one
//!       (crate::dock, INVARIANTS 1-9): the same Session (a real PTY, the
//!       same lifecycle, reaping and grace), the same key bytes, the same
//!       colors; only the drawing and the input routing are GPUI's.
//! SOURCE: D-27, D-32, D-54 (crate::dock).
//! INVARIANTS:
//!   1. Nothing of the books is written; the owner is asked for the start
//!      only, off the UI thread, as one of the tab's jobs (crate::dock 8).
//!   2. The child is started on the UI thread, while rendering (the tab is
//!      shown), once the start's answer is in; a stopped job sends none.
//!   3. Keys go to the agent only while the terminal has focus and an
//!      agent runs: a keystroke interceptor takes them before any binding,
//!      Ctrl-C included; Cmd shortcuts other than copy and paste stay the
//!      viewer's. A click outside the terminal takes the keyboard away.
//!   4. The terminal is the size of the space it is drawn in (resize).
//!   5. Open, agent and height are reported as events for the app to keep
//!      (crate::dock 6 and 9); the entity keeps nothing itself.
//!   6. Not offered where crate::dock::offered() says no: nothing drawn,
//!      nothing started.
//! ```
//!
//! # Use
//!
//! ```ignore
//! let dock = cx.new(|cx| AgentDock::new(owner, tab_jobs.spawner(), colors, cx));
//! dock.update(cx, |d, cx| d.set_book(Some("acme".into()), cx));
//! cx.subscribe(&dock, |this, _, e: &DockEvent, cx| this.keep(e, cx)).detach();
//! // render: a child at the bottom of the tab, full width; it sizes itself.
//! // Viewer shortcuts: skip them while `dock.read(cx).has_keyboard(window)`.
//! ```

use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

use alacritty_terminal::vte::ansi::Rgb;
use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, EventEmitter, FocusHandle, Focusable, Font,
    FontWeight, Hsla, IntoElement, Keystroke, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels,
    Point, Render, Rgba, Role, ScrollEvent, SharedString, Subscription, Task, TextRun, Window,
    canvas, div, fill, font, point, prelude::*, px, size,
};

use crate::dock::{Cells, Screen, Session, TermKey, TermMods, term_key_bytes};
use crate::jobs::{Hold, Spawner};
use crate::owner::{Agent, AgentStart, Installer, Owner};

/// The terminal's font size and line height, in pixels.
const FONT_SIZE: f32 = 13.0;
const LINE_HEIGHT: f32 = 17.0;
/// The header's height: the whole dock when it is closed.
pub const HEADER_HEIGHT: f32 = 34.0;
/// The open dock's height when the app has kept none.
pub const DEFAULT_HEIGHT: f32 = 280.0;
/// Narrower than this, the header drops its hint and the program's title.
const NARROW: f32 = 520.0;

/// The dock's colors, from the app's theme (the egui dock's palette names).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DockColors {
    pub surface: Hsla,
    pub border: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub faint: Hsla,
    pub accent: Hsla,
    pub warning: Hsla,
    pub selected: Hsla,
    /// Dark theme: the terminal's 16 colors are the dark set.
    pub dark: bool,
}

/// What the app keeps (crate::dock INVARIANTS 6 and 9).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DockEvent {
    Opened(bool),
    AgentChosen(Agent),
    Resized(f32),
    PromptAvailabilityChanged,
}

/// What the dock is doing.
enum State {
    Idle,
    Starting(Receiver<Result<AgentStart, String>>),
    Running(Box<Session>),
    Missing(Installer),
    Failed(String),
}

/// What is shown of the state (tests and accessibility).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shown {
    Idle,
    Starting,
    Running,
    Missing(Installer),
    Failed(String),
}

/// A drag of the dock's top edge.
struct ResizeDrag;

impl Render for ResizeDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// The dock of one company's tab.
pub struct AgentDock {
    open: bool,
    agent: Agent,
    height: f32,
    state: State,
    book: Option<String>,
    owner: Arc<dyn Owner>,
    jobs: Spawner,
    colors: DockColors,
    focus: FocusHandle,
    wake: async_channel::Sender<()>,
    /// Where the terminal was last drawn, and its cell.
    grid: Option<(Bounds<Pixels>, f32, f32)>,
    /// The cell a press began in, until a drag makes it a selection.
    anchor: Option<(usize, usize)>,
    active: bool,
    _keys: Subscription,
    _wake: Task<()>,
}

impl EventEmitter<DockEvent> for AgentDock {}

impl Focusable for AgentDock {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl AgentDock {
    /// A closed dock for a tab whose threads are `jobs`, with Claude Code
    /// chosen; `owner` finds the agent.
    pub fn new(
        owner: Arc<dyn Owner>,
        jobs: Spawner,
        colors: DockColors,
        cx: &mut Context<Self>,
    ) -> Self {
        let (wake, woken) = async_channel::bounded::<()>(1);
        let task = cx.spawn(async move |this, cx| {
            while woken.recv().await.is_ok() {
                if this
                    .update(cx, |d, cx| {
                        d.sync_active(cx);
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        let weak = cx.weak_entity();
        let keys = cx.intercept_keystrokes(move |event, window, cx| {
            let Some(dock) = weak.upgrade() else {
                return;
            };
            if dock.update(cx, |d, cx| d.key(&event.keystroke, window, cx)) {
                cx.stop_propagation();
            }
        });
        AgentDock {
            open: false,
            agent: Agent::Claude,
            height: DEFAULT_HEIGHT,
            state: State::Idle,
            book: None,
            owner,
            jobs,
            colors,
            focus: cx.focus_handle(),
            wake,
            grid: None,
            anchor: None,
            active: false,
            _keys: keys,
            _wake: task,
        }
    }

    /// Whether the panel is open.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// The agent chosen.
    pub fn agent(&self) -> Agent {
        self.agent
    }

    /// The open panel's height.
    pub fn height(&self) -> f32 {
        self.height
    }

    /// Open or close the panel (as kept, or by the owner).
    pub fn set_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.open != open {
            self.open = open;
            cx.emit(DockEvent::Opened(open));
            cx.notify();
        }
    }

    /// Choose the agent; a running one is replaced by it.
    pub fn set_agent(&mut self, agent: Agent, cx: &mut Context<Self>) {
        if self.agent != agent {
            self.agent = agent;
            cx.emit(DockEvent::AgentChosen(agent));
            if !matches!(self.state, State::Idle) {
                self.restart(cx);
            }
            cx.notify();
        }
    }

    /// The open panel's height, as the app keeps it for every tab.
    pub fn set_height(&mut self, height: f32, cx: &mut Context<Self>) {
        self.height = height.clamp(120.0, 2000.0);
        cx.notify();
    }

    /// Follow the theme.
    pub fn set_colors(&mut self, colors: DockColors, cx: &mut Context<Self>) {
        self.colors = colors;
        cx.notify();
    }

    /// The book whose agent this is; another book drops the last one's.
    pub fn set_book(&mut self, book: Option<String>, cx: &mut Context<Self>) {
        if self.book != book {
            self.state = State::Idle;
            self.book = book;
            self.sync_active(cx);
            cx.notify();
        }
    }

    /// Whether this company’s running assistant is ready for a paste.
    pub(super) fn accepts_prompts_for(&self, book: Option<&str>) -> bool {
        crate::dock::offered()
            && book.is_some()
            && self.book.as_deref() == book
            && matches!(&self.state, State::Running(s) if s.accepts_prompts())
    }

    fn sync_active(&mut self, cx: &mut Context<Self>) {
        let now = self.accepts_prompts_for(self.book.as_deref());
        if self.active != now {
            self.active = now;
            cx.emit(DockEvent::PromptAvailabilityChanged);
        }
    }

    /// Open and focus this dock and paste `text` into its running assistant
    /// for `book` without submitting. Returns `false` if none is running.
    pub(super) fn paste_prompt(
        &mut self,
        book: Option<&str>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.accepts_prompts_for(book)
            || !matches!(&self.state, State::Running(s) if s.paste_prompt(text))
        {
            self.sync_active(cx);
            return false;
        }
        self.set_open(true, cx);
        window.focus(&self.focus, cx);
        cx.notify();
        true
    }

    /// Whether the dock has the keyboard: the viewer's shortcuts wait.
    pub fn has_keyboard(&self, window: &Window) -> bool {
        self.open && matches!(self.state, State::Running(_)) && self.focus.is_focused(window)
    }

    /// What is shown.
    pub fn shown(&self) -> Shown {
        match &self.state {
            State::Idle => Shown::Idle,
            State::Starting(_) => Shown::Starting,
            State::Running(_) => Shown::Running,
            State::Missing(i) => Shown::Missing(i.clone()),
            State::Failed(why) => Shown::Failed(why.clone()),
        }
    }

    /// The running agent's screen as text.
    pub fn screen(&self) -> Option<String> {
        match &self.state {
            State::Running(s) => Some(s.text()),
            _ => None,
        }
    }

    /// The running agent's terminal size.
    pub fn cells(&self) -> Option<Cells> {
        match &self.state {
            State::Running(s) => Some(s.cells()),
            _ => None,
        }
    }

    /// Start the agent over (the Start and Restart buttons).
    pub fn restart(&mut self, cx: &mut Context<Self>) {
        self.state = State::Idle;
        self.sync_active(cx);
        self.start(cx);
    }

    /// Ask the owner for the agent, off the UI thread, as a tab job.
    fn start(&mut self, cx: &mut Context<Self>) {
        let Some(book) = self.book.clone() else {
            return;
        };
        if !crate::dock::offered() {
            return;
        }
        let (tx, rx) = channel();
        let (owner, agent, wake) = (self.owner.clone(), self.agent, self.wake.clone());
        let started = self.jobs.spawn("agent start", Hold::Free, move |stop| {
            if stop.requested() {
                return;
            }
            let answer = owner.agent_start(agent, &book);
            // Its tab closed meanwhile: the answer is nobody's.
            if stop.requested() {
                return;
            }
            let _ = tx.send(answer);
            let _ = wake.try_send(());
        });
        self.state = if started {
            State::Starting(rx)
        } else {
            State::Failed("the system gave no thread to start it".into())
        };
        cx.notify();
    }

    /// Take the start's answer, if it is in: the child starts here, on the
    /// UI thread, while the tab is drawn.
    fn take_answer(&mut self) {
        let State::Starting(rx) = &self.state else {
            return;
        };
        let Ok(answer) = rx.try_recv() else {
            return;
        };
        self.state = match answer {
            Ok(AgentStart::Ready {
                program,
                args,
                dir,
                env,
                ..
            }) => {
                let wake = self.wake.clone();
                let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
                    let _ = wake.try_send(());
                });
                let cells = self.grid_cells().unwrap_or(Cells {
                    cols: 100,
                    rows: 24,
                });
                match Session::spawn(&program, &args, &dir, &env, cells, wake, &self.jobs) {
                    Ok(s) => State::Running(Box::new(s)),
                    Err(why) => State::Failed(why),
                }
            }
            Ok(AgentStart::Missing(i)) => State::Missing(i),
            Err(why) => State::Failed(why),
        };
    }

    fn grid_cells(&self) -> Option<Cells> {
        let (bounds, cw, ch) = self.grid?;
        Some(cells_in(
            bounds.size.width.into(),
            bounds.size.height.into(),
            cw,
            ch,
        ))
    }

    /// A keystroke while this window is focused: the agent's if the
    /// terminal has the keyboard (true: it was taken).
    fn key(&mut self, ks: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.has_keyboard(window) {
            return false;
        }
        let State::Running(session) = &self.state else {
            return false;
        };
        let m = ks.modifiers;
        let key = ks.key.as_str();
        let mac = cfg!(target_os = "macos");
        let copy = (m.control && m.shift && key == "c") || (mac && m.platform && key == "c");
        let paste = (m.control && m.shift && key == "v")
            || (!mac && m.control && !m.shift && key == "v")
            || (mac && m.platform && key == "v");
        if copy {
            if let Some(text) = session.selection_text() {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
            return true;
        }
        if paste {
            if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                session.paste(&text);
            }
            return true;
        }
        // The viewer's own Cmd shortcuts (macOS) stay the viewer's.
        if m.platform || m.function {
            return false;
        }
        let mods = TermMods {
            shift: m.shift,
            alt: m.alt,
            ctrl: m.control,
        };
        let (app_cursor, _) = session.modes();
        if let Some(k) = term_key(key)
            && let Some(bytes) = term_key_bytes(k, mods, app_cursor)
        {
            session.type_key(bytes);
        } else if !m.control
            && !m.alt
            && let Some(text) = ks.key_char.as_deref().filter(|t| !t.is_empty())
        {
            session.type_key(text.as_bytes().to_vec());
        }
        if let State::Running(s) = &self.state {
            s.clear_selection();
        }
        cx.notify();
        true
    }

    fn cell_at(&self, pos: Point<Pixels>) -> Option<(usize, usize)> {
        let (bounds, cw, ch) = self.grid?;
        let x = f32::from(pos.x - bounds.origin.x).max(0.0);
        let y = f32::from(pos.y - bounds.origin.y).max(0.0);
        Some(((y / ch).floor() as usize, (x / cw).floor() as usize))
    }

    fn mouse_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.anchor = self.cell_at(e.position);
        if let State::Running(s) = &self.state {
            s.clear_selection();
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn mouse_move(&mut self, e: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if e.pressed_button != Some(MouseButton::Left) {
            return;
        }
        let (State::Running(s), Some(at)) = (&self.state, self.cell_at(e.position)) else {
            return;
        };
        if let Some(anchor) = self.anchor.take() {
            s.select_from(anchor.0, anchor.1);
        }
        s.select_to(at.0, at.1);
        cx.notify();
    }

    fn scroll(&mut self, e: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        if let State::Running(s) = &self.state {
            let dy = f32::from(e.delta.pixel_delta(px(LINE_HEIGHT)).y);
            s.scroll((dy / LINE_HEIGHT).round() as i32);
            cx.notify();
        }
    }

    fn header(&mut self, narrow: bool, cx: &mut Context<Self>) -> gpui::Div {
        let c = self.colors;
        let open = self.open;
        let running = matches!(self.state, State::Running(_));
        let ended = matches!(&self.state, State::Running(s) if s.exited());
        let starting = matches!(self.state, State::Starting(_));
        let title = match &self.state {
            State::Running(s) if !narrow => s.title(),
            _ => String::new(),
        };
        let button = |id: &'static str, label: SharedString, aria: SharedString| {
            div()
                .id(id)
                .debug_selector(move || id.to_string())
                .role(Role::Button)
                .aria_label(aria)
                .cursor(CursorStyle::PointingHand)
                .px(px(8.))
                .py(px(2.))
                .rounded(px(5.))
                .border_1()
                .border_color(c.border)
                .text_color(c.text)
                .flex_none()
                .child(label)
        };
        let mut row = div()
            .h(px(HEADER_HEIGHT))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(8.))
            .overflow_hidden()
            .text_size(px(12.5))
            .child(
                button(
                    "dock-toggle",
                    if open { "▼" } else { "▲" }.into(),
                    if open {
                        "Collapse the assistant panel"
                    } else {
                        "Open the assistant panel"
                    }
                    .into(),
                )
                .border_color(gpui::transparent_black())
                .aria_expanded(open)
                .on_click(cx.listener(|this, _, _, cx| this.set_open(!this.open, cx))),
            )
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c.text)
                    .child("Assistant"),
            );
        for (id, agent) in [("dock-claude", Agent::Claude), ("dock-codex", Agent::Codex)] {
            let chosen = self.agent == agent;
            row = row.child(
                button(
                    id,
                    agent.label().into(),
                    format!("Run {} in this book's books home", agent.label()).into(),
                )
                .aria_selected(chosen)
                .when(chosen, |d| d.bg(c.selected).border_color(c.accent))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.agent != agent {
                        this.set_agent(agent, cx);
                        this.set_open(true, cx);
                        this.restart(cx);
                    }
                })),
            );
        }
        if open {
            if (ended || !running) && !starting {
                row = row.child(
                    button("dock-start", "Start".into(), "Start the assistant".into())
                        .on_click(cx.listener(|this, _, _, cx| this.restart(cx))),
                );
            }
            if running && !ended {
                row = row.child(
                    button("dock-restart", "↻".into(), "Restart the assistant".into())
                        .on_click(cx.listener(|this, _, _, cx| this.restart(cx))),
                );
            }
            if !title.is_empty() {
                row = row.child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_size(px(12.))
                        .text_color(c.faint)
                        .child(title),
                );
            }
        } else if !narrow {
            row = row.child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_size(px(12.))
                    .text_color(c.faint)
                    .child("Optional: any assistant can use these books"),
            );
        }
        row
    }

    fn body(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let c = self.colors;
        let note = |text: String, color: Hsla| {
            div()
                .px(px(12.))
                .py(px(6.))
                .text_size(px(13.))
                .text_color(color)
                .child(text)
        };
        match &self.state {
            State::Idle => div().into_any_element(),
            State::Starting(_) => {
                note("Starting the assistant…".into(), c.muted).into_any_element()
            }
            State::Failed(why) => note(format!("⚠ {why}"), c.warning).into_any_element(),
            State::Missing(i) => {
                let command = i.command.clone();
                let page = i.page.clone();
                div()
                    .px(px(12.))
                    .py(px(6.))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .text_size(px(13.))
                    .text_color(c.text)
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("{} isn't installed here.", i.label)),
                    )
                    .child(
                        "Install it with its vendor's installer, in a terminal, then press Start:",
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .font(mono())
                                    .px(px(6.))
                                    .py(px(2.))
                                    .rounded(px(4.))
                                    .bg(c.selected)
                                    .child(i.command.clone()),
                            )
                            .child(
                                div()
                                    .id("dock-copy")
                                    .debug_selector(|| "dock-copy".to_string())
                                    .role(Role::Button)
                                    .aria_label("Copy")
                                    .cursor(CursorStyle::PointingHand)
                                    .px(px(8.))
                                    .py(px(2.))
                                    .rounded(px(5.))
                                    .border_1()
                                    .border_color(c.border)
                                    .child("Copy")
                                    .on_click(move |_, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            command.clone(),
                                        ))
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .id("dock-page")
                            .role(Role::Link)
                            .cursor(CursorStyle::PointingHand)
                            .text_color(c.accent)
                            .child(format!("{} instructions", i.label))
                            .on_click(move |_, _, cx| cx.open_url(&page)),
                    )
                    .child(div().text_color(c.faint).child(
                        "You never need this: any assistant you run yourself reaches the same books.",
                    ))
                    .into_any_element()
            }
            State::Running(_) => self.terminal(cx).into_any_element(),
        }
    }

    fn terminal(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let c = self.colors;
        let this = cx.entity();
        div()
            .id("dock-terminal")
            .debug_selector(|| "dock-terminal".to_string())
            .role(Role::Terminal)
            .aria_label("Assistant terminal")
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .flex_1()
            .min_h_0()
            .w_full()
            .px(px(6.))
            .pb(px(4.))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_scroll(cx.listener(Self::scroll))
            .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                if this.focus.is_focused(window) {
                    window.blur(cx);
                    cx.notify();
                }
            }))
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let ts = window.text_system();
                        let id = ts.resolve_font(&mono());
                        let cw = ts
                            .em_advance(id, px(FONT_SIZE))
                            .map(f32::from)
                            .unwrap_or(FONT_SIZE * 0.6)
                            .max(1.0);
                        this.update(cx, |d, _| {
                            d.grid = Some((bounds, cw, LINE_HEIGHT));
                            let cells = d.grid_cells();
                            match &mut d.state {
                                State::Running(s) => {
                                    if let Some(cells) = cells {
                                        s.resize(cells);
                                    }
                                    Some((
                                        s.screen_cells(c.dark, rgb8(c.text), rgb8(c.surface)),
                                        cw,
                                    ))
                                }
                                _ => None,
                            }
                        })
                    },
                    move |bounds, screen, window, cx| {
                        if let Some((screen, cw)) = screen {
                            let focused = window.focused(cx).is_some();
                            paint_screen(&screen, bounds, cw, &c, focused, window, cx);
                        }
                    },
                )
                .size_full(),
            )
    }
}

/// The columns and rows that fit `w` by `h` pixels of `cw` by `ch` cells.
fn cells_in(w: f32, h: f32, cw: f32, ch: f32) -> Cells {
    Cells {
        cols: ((w / cw).floor() as i64).clamp(2, 1000) as u16,
        rows: ((h / ch).floor() as i64).clamp(1, 500) as u16,
    }
}

/// GPUI's key names, as the terminal knows them.
fn term_key(key: &str) -> Option<TermKey> {
    Some(match key {
        "enter" => TermKey::Enter,
        "backspace" => TermKey::Backspace,
        "tab" => TermKey::Tab,
        "escape" => TermKey::Escape,
        "up" => TermKey::Up,
        "down" => TermKey::Down,
        "left" => TermKey::Left,
        "right" => TermKey::Right,
        "home" => TermKey::Home,
        "end" => TermKey::End,
        "pageup" => TermKey::PageUp,
        "pagedown" => TermKey::PageDown,
        "insert" => TermKey::Insert,
        "delete" => TermKey::Delete,
        "space" => TermKey::Space,
        k if k.len() > 1 && k.starts_with('f') => TermKey::F(k[1..].parse().ok()?),
        k => {
            let mut chars = k.chars();
            let c = chars.next()?;
            if chars.next().is_some() {
                return None;
            }
            TermKey::Char(c)
        }
    })
}

fn mono() -> Font {
    font("Hack")
}

fn rgb8(c: Hsla) -> Rgb {
    let c: Rgba = c.into();
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Rgb {
        r: b(c.r),
        g: b(c.g),
        b: b(c.b),
    }
}

fn hsla((Rgb { r, g, b }, alpha): (Rgb, f32)) -> Hsla {
    Rgba {
        r: f32::from(r) / 255.0,
        g: f32::from(g) / 255.0,
        b: f32::from(b) / 255.0,
        a: alpha,
    }
    .into()
}

/// Draw the screen: backgrounds, then each run of like cells at its
/// column, then the cursor (hollow when the keyboard is elsewhere).
fn paint_screen(
    screen: &Screen,
    bounds: Bounds<Pixels>,
    cw: f32,
    c: &DockColors,
    focused: bool,
    window: &mut Window,
    cx: &mut App,
) {
    window.paint_quad(fill(bounds, c.surface));
    let at = |line: usize, col: usize| {
        bounds.origin + point(px(col as f32 * cw), px(line as f32 * LINE_HEIGHT))
    };
    let mut i = 0;
    let cells = &screen.cells;
    while i < cells.len() {
        let first = cells[i];
        let style = |x: &crate::dock::ScreenCell| {
            if x.selected {
                (c.text, Some(c.selected), x.underline)
            } else {
                (hsla(x.fg), x.bg.map(hsla), x.underline)
            }
        };
        let mut text = String::new();
        let mut j = i;
        let mut cols = 0;
        while j < cells.len() {
            let x = cells[j];
            if x.line != first.line
                || x.col != first.col + cols
                || style(&x) != style(&first)
                || (j > i && (x.wide || cells[j - 1].wide))
            {
                break;
            }
            text.push(x.c);
            cols += if x.wide { 2 } else { 1 };
            j += 1;
        }
        let (fg, bg, underline) = style(&first);
        let origin = at(first.line, first.col);
        if let Some(bg) = bg {
            window.paint_quad(fill(
                Bounds::new(origin, size(px(cols as f32 * cw), px(LINE_HEIGHT))),
                bg,
            ));
        }
        if !text.trim().is_empty() {
            let run = TextRun {
                len: text.len(),
                font: mono(),
                color: fg,
                background_color: None,
                underline: underline.then_some(gpui::UnderlineStyle {
                    thickness: px(1.),
                    color: Some(fg),
                    wavy: false,
                }),
                strikethrough: None,
            };
            let line = window
                .text_system()
                .shape_line(text.into(), px(FONT_SIZE), &[run], None);
            let _ = line.paint(
                origin,
                px(LINE_HEIGHT),
                gpui::TextAlign::Left,
                None,
                window,
                cx,
            );
        }
        i = j;
    }
    if let Some((line, col)) = screen.cursor {
        let r = Bounds::new(at(line, col), size(px(cw), px(LINE_HEIGHT)));
        if focused {
            window.paint_quad(fill(r, c.accent.opacity(0.8)));
        } else {
            window.paint_quad(gpui::outline(r, c.accent, gpui::BorderStyle::Solid));
        }
    }
}

impl Render for AgentDock {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !crate::dock::offered() {
            self.sync_active(cx);
            return div().id("agent-dock");
        }
        self.take_answer();
        self.sync_active(cx);
        if self.open && matches!(self.state, State::Idle) {
            self.start(cx);
        }
        let c = self.colors;
        let viewport = window.viewport_size();
        let narrow = f32::from(viewport.width) < NARROW;
        // Never taller than the window leaves room for.
        let room = (f32::from(viewport.height) - 60.0).max(120.0);
        let height = if self.open {
            self.height.min(room)
        } else {
            HEADER_HEIGHT
        };
        let header = self.header(narrow, cx);
        let mut dock = div()
            .id("agent-dock")
            .debug_selector(|| "agent-dock".to_string())
            .role(Role::Group)
            .aria_label("Assistant")
            .w_full()
            .h(px(height))
            .flex_none()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(c.surface)
            .border_t_1()
            .border_color(c.border)
            .text_color(c.text);
        if self.open {
            dock = dock
                .on_drag_move::<ResizeDrag>(cx.listener(
                    |this, e: &gpui::DragMoveEvent<ResizeDrag>, _, cx| {
                        let h = f32::from(e.bounds.bottom() - e.event.position.y);
                        this.set_height(h, cx);
                        cx.emit(DockEvent::Resized(this.height));
                    },
                ))
                .child(
                    div()
                        .id("dock-resize")
                        .h(px(4.))
                        .w_full()
                        .flex_none()
                        .cursor(CursorStyle::ResizeRow)
                        .on_drag(ResizeDrag, |_, _, _, cx| cx.new(|_| ResizeDrag)),
                );
        }
        dock = dock.child(header);
        if self.open {
            dock = dock.child(self.body(cx));
        }
        dock
    }
}

#[cfg(all(test, feature = "gpui-tests", unix))]
mod tests {
    use super::*;
    use crate::jobs::Jobs;
    use gpui::{Entity, TestAppContext, VisualTestContext, rgb};
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    /// An owner that answers `agent_start` only, after `gate` opens.
    #[derive(Default)]
    struct Fake {
        answer: Mutex<Option<Result<AgentStart, String>>>,
        asked: Mutex<Vec<String>>,
        gate: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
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
            _: Option<crate::owner::Secret>,
        ) -> Result<crate::owner::RestorePlan, String> {
            Err("not here".into())
        }
        fn restore(&self, _: &crate::owner::RestorePlan) -> Result<Vec<String>, String> {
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
            if let Some(gate) = gate {
                let _ = gate.recv();
            }
            self.asked.lock().unwrap().push(format!("{agent:?} {book}"));
            self.answer
                .lock()
                .unwrap()
                .clone()
                .unwrap_or_else(|| Err("no answer set".into()))
        }
    }

    /// The safe local stand-in agent: echoes, reports Ctrl-C and a resize.
    fn fake_agent(dir: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("claude");
        std::fs::write(
            &path,
            r#"#!/bin/bash
echo "fake-agent in $(basename "$(pwd)")"
trap 'echo got-interrupt' INT
# Keep the signal handler free of subprocesses. Query the PTY from
# the normal read loop, after the viewer sends the resize and probe.
trap 'echo got-winch' WINCH
echo ready
while true; do
  if read -r -t 1 line; then
    case "$line" in
      probe-size) echo "size $(stty size)" ;;
      *) echo "you-said: $line" ;;
    esac
  fi
done
"#,
        )
        .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    fn colors() -> DockColors {
        DockColors {
            surface: rgb(0x1c1c22).into(),
            border: rgb(0x33333a).into(),
            text: rgb(0xe6e6ea).into(),
            muted: rgb(0xa0a0a8).into(),
            faint: rgb(0x7a7a82).into(),
            accent: rgb(0x61afef).into(),
            warning: rgb(0xe5c07b).into(),
            selected: rgb(0x2a3a55).into(),
            dark: true,
        }
    }

    struct Host {
        dock: Entity<AgentDock>,
        events: Vec<DockEvent>,
        /// A key the viewer binds, to see the dock keep it.
        viewer_keys: usize,
        /// The page beside the dock, which a click focuses.
        page: FocusHandle,
    }

    gpui::actions!(dock_test, [ViewerShortcut]);

    impl Render for Host {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .key_context("Viewer")
                .on_action(cx.listener(|h, _: &ViewerShortcut, _, _| h.viewer_keys += 1))
                .size_full()
                .flex()
                .flex_col()
                .child(
                    div()
                        .id("page")
                        .debug_selector(|| "page".to_string())
                        .track_focus(&self.page)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|h, _, window, cx| window.focus(&h.page, cx)),
                        )
                        .flex_1(),
                )
                .child(self.dock.clone())
        }
    }

    fn open<'a>(
        app: &'a mut TestAppContext,
        fake: Arc<Fake>,
        jobs: &Jobs,
    ) -> (Entity<Host>, Entity<AgentDock>, &'a mut VisualTestContext) {
        let spawner = jobs.spawner();
        app.update(|cx| {
            cx.bind_keys([
                gpui::KeyBinding::new("ctrl-c", ViewerShortcut, Some("Viewer")),
                gpui::KeyBinding::new("j", ViewerShortcut, Some("Viewer")),
            ])
        });
        let (host, cx) = app.add_window_view(|window, cx| {
            let dock = cx.new(|cx| AgentDock::new(fake, spawner, colors(), cx));
            let page = cx.focus_handle();
            window.focus(&page, cx);
            cx.subscribe(&dock, |h: &mut Host, _, e, _| h.events.push(*e))
                .detach();
            Host {
                dock,
                events: Vec::new(),
                viewer_keys: 0,
                page,
            }
        });
        cx.simulate_resize(size(px(1200.), px(900.)));
        cx.run_until_parked();
        let dock = cx.read(|cx| host.read(cx).dock.clone());
        (host, dock, cx)
    }

    /// Draw, and give the PTY's threads real time, until `ok`.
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

    fn screen(dock: &Entity<AgentDock>, cx: &mut VisualTestContext) -> String {
        cx.read(|cx| dock.read(cx).screen()).unwrap_or_default()
    }

    fn until_screen(dock: &Entity<AgentDock>, cx: &mut VisualTestContext, want: &str) {
        until(cx, want, |cx| screen(dock, cx).contains(want));
    }

    fn ready(fake: &Fake, tools: &Path, home: &Path) {
        *fake.answer.lock().unwrap() = Some(Ok(AgentStart::Ready {
            label: "Claude Code".into(),
            program: fake_agent(tools),
            args: vec![],
            dir: home.to_path_buf(),
            env: vec![("TERM".into(), "xterm-256color".into())],
        }));
    }

    #[test]
    fn runs_the_agent_keys_ctrl_c_resize_paste_copy() {
        let mut app = TestAppContext::single();
        let fake = Arc::new(Fake::default());
        let tools = tempfile::tempdir().unwrap();
        let homes = tempfile::tempdir().unwrap();
        let home = homes.path().join("acme");
        std::fs::create_dir_all(&home).unwrap();
        ready(&fake, tools.path(), &home);
        let jobs = Jobs::new();
        let (host, dock, cx) = open(&mut app, fake.clone(), &jobs);
        dock.update(cx, |d, cx| d.set_book(Some("acme".into()), cx));
        cx.run_until_parked();
        assert_eq!(
            cx.read(|cx| dock.read(cx).shown()),
            Shown::Idle,
            "closed: nothing runs"
        );
        assert!(fake.asked.lock().unwrap().is_empty());

        // Opened: the chosen agent starts in the book's books home.
        dock.update(cx, |d, cx| d.set_open(true, cx));
        until_screen(&dock, cx, "ready");
        assert_eq!(*fake.asked.lock().unwrap(), vec!["Claude acme".to_string()]);
        assert!(screen(&dock, cx).contains("fake-agent in acme"));
        assert!(cx.read(|cx| host.read(cx).events.contains(&DockEvent::Opened(true))));

        // Not focused: keys are the viewer's.
        cx.simulate_keystrokes("j");
        assert_eq!(cx.read(|cx| host.read(cx).viewer_keys), 1);

        // A click in the terminal gives it the keyboard.
        let term = cx.debug_bounds("dock-terminal").expect("terminal drawn");
        cx.simulate_click(term.center(), gpui::Modifiers::none());
        assert!(cx.update(|window, cx| dock.read(cx).has_keyboard(window)));
        cx.simulate_input("hello j");
        cx.simulate_keystrokes("enter");
        until_screen(&dock, cx, "you-said: hello j");
        assert_eq!(
            cx.read(|cx| host.read(cx).viewer_keys),
            1,
            "the viewer's binding did not see the keys"
        );

        // Ctrl-C is the agent's, never the viewer's binding.
        cx.simulate_keystrokes("ctrl-c");
        until_screen(&dock, cx, "got-interrupt");
        assert_eq!(cx.read(|cx| host.read(cx).viewer_keys), 1);

        // A paste reaches it, line ends as Return.
        cx.write_to_clipboard(ClipboardItem::new_string("pasted\n".into()));
        cx.simulate_keystrokes("ctrl-shift-v");
        until_screen(&dock, cx, "you-said: pasted");

        // A drag selects; Ctrl-Shift-C copies the selection.
        let b = cx.debug_bounds("dock-terminal").unwrap();
        let top = b.origin + point(px(8.), px(2.));
        cx.simulate_mouse_down(top, MouseButton::Left, gpui::Modifiers::none());
        cx.simulate_mouse_move(
            top + point(px(120.), px(0.)),
            Some(MouseButton::Left),
            gpui::Modifiers::none(),
        );
        cx.simulate_mouse_up(
            top + point(px(120.), px(0.)),
            MouseButton::Left,
            gpui::Modifiers::none(),
        );
        cx.simulate_keystrokes("ctrl-shift-c");
        let copied = cx
            .read_from_clipboard()
            .and_then(|c| c.text())
            .unwrap_or_default();
        assert!(copied.starts_with("fake-agent"), "copied {copied:?}");

        // A resize redraws: the program is told the new size.
        let before = cx.read(|cx| dock.read(cx).cells()).unwrap();
        cx.simulate_resize(size(px(700.), px(900.)));
        until(cx, "a smaller terminal", |cx| {
            cx.read(|cx| dock.read(cx).cells()).unwrap().cols < before.cols
        });
        let after = cx.read(|cx| dock.read(cx).cells()).unwrap();
        until_screen(&dock, cx, "got-winch");
        cx.simulate_input("probe-size");
        cx.simulate_keystrokes("enter");
        until_screen(&dock, cx, &format!("size {} {}", after.rows, after.cols));

        // Phone width: still drawn, at least two columns, header kept.
        cx.simulate_resize(size(px(360.), px(400.)));
        until(cx, "a phone-width terminal", |cx| {
            cx.read(|cx| dock.read(cx).cells()).unwrap().cols < after.cols
        });
        let dock_b = cx.debug_bounds("agent-dock").unwrap();
        assert!(f32::from(dock_b.size.width) <= 360.0);
        assert!(cx.debug_bounds("dock-toggle").is_some());

        // A click elsewhere takes the keyboard away: keys are the viewer's.
        let page = cx.debug_bounds("page").unwrap();
        cx.simulate_click(page.center(), gpui::Modifiers::none());
        assert!(!cx.update(|window, cx| dock.read(cx).has_keyboard(window)));
        cx.simulate_keystrokes("j");
        assert_eq!(cx.read(|cx| host.read(cx).viewer_keys), 2);

        // Closing the tab: the session is reaped, nothing of it left.
        let watch = jobs.watch();
        let view = dock.downgrade();
        drop(dock);
        drop(host);
        cx.update(|window, _| window.remove_window());
        cx.run_until_parked();
        assert!(
            view.upgrade().is_none(),
            "the closed window let its dock go"
        );
        drop(jobs);
        assert!(
            watch.wait_ended(Duration::from_secs(10)),
            "the agent's threads ended: {:?}",
            watch.running()
        );
    }

    /// Run `script` as an agent in `home` until it says ready, drop its
    /// session, and wait for its tab's threads: how long that took. The
    /// script leaves its pid in `pid`; nothing of it may be left.
    fn dropped(script: &str, home: &Path) -> Duration {
        let jobs = Jobs::new();
        let session = crate::dock::Session::spawn(
            Path::new("/bin/bash"),
            &["-c".into(), format!("echo $$ > pid\n{script}")],
            home,
            &[],
            Cells { cols: 80, rows: 24 },
            Arc::new(|| {}),
            &jobs.spawner(),
        )
        .unwrap();
        let end = Instant::now() + Duration::from_secs(20);
        while !session.text().contains("ready") {
            assert!(Instant::now() < end, "never ready: {}", session.text());
            std::thread::sleep(Duration::from_millis(5));
        }
        let watch = jobs.watch();
        let start = Instant::now();
        drop(session);
        assert!(
            watch.wait_ended(Duration::from_secs(10)),
            "still running: {:?}",
            watch.running()
        );
        let took = start.elapsed();
        let pid = std::fs::read_to_string(home.join("pid")).unwrap();
        // SAFETY: signal 0 only asks whether the pid exists.
        let gone = unsafe { libc::kill(pid.trim().parse().unwrap(), 0) } == -1;
        assert!(gone, "the child was reaped");
        took
    }

    /// What an agent writes as it is hung up on is read: unread, it blocks
    /// the write (anywhere), or the exit itself (macOS drains a session
    /// leader's terminal as it exits, where a SIGKILL comes too late).
    #[test]
    fn a_dropped_agents_last_output_never_blocks_its_end() {
        for bytes in [1, 300_000] {
            let home = tempfile::tempdir().unwrap();
            let took = dropped(
                &format!(
                    "trap 'printf %{bytes}s x; echo bye > bye; exit' HUP\n\
                     echo ready; while :; do sleep 0.05; done"
                ),
                home.path(),
            );
            assert!(
                home.path().join("bye").exists(),
                "agent did not finish writing {bytes} bytes before exit after {took:?}"
            );
        }
    }

    /// One that ignores the hang-up and never stops writing is still killed
    /// after the grace, and not before: reading it must not put that off.
    #[test]
    fn a_dropped_agent_that_ignores_the_hang_up_is_killed() {
        for last in ["echo noise", "sleep 0.05"] {
            let home = tempfile::tempdir().unwrap();
            let took = dropped(
                &format!("trap '' HUP\necho ready\nwhile :; do echo ready; {last}; done"),
                home.path(),
            );
            assert!(took >= crate::dock::AGENT_GRACE, "killed early: {took:?}");
        }
    }

    #[test]
    fn missing_agent_offers_the_installer() {
        let mut app = TestAppContext::single();
        let fake = Arc::new(Fake::default());
        *fake.answer.lock().unwrap() = Some(Ok(AgentStart::Missing(Installer {
            label: "Claude Code".into(),
            command: "curl -fsSL https://claude.ai/install.sh | bash".into(),
            page: "https://code.claude.com/docs/en/setup".into(),
        })));
        let jobs = Jobs::new();
        let (_, dock, cx) = open(&mut app, fake, &jobs);
        dock.update(cx, |d, cx| {
            d.set_book(Some("acme".into()), cx);
            d.set_open(true, cx);
        });
        until(cx, "the installer", |cx| {
            matches!(cx.read(|cx| dock.read(cx).shown()), Shown::Missing(_))
        });
        let copy = cx.debug_bounds("dock-copy").expect("a Copy button");
        cx.simulate_click(copy.center(), gpui::Modifiers::none());
        assert_eq!(
            cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
            Some("curl -fsSL https://claude.ai/install.sh | bash")
        );
        assert!(
            cx.read(|cx| dock.read(cx).screen()).is_none(),
            "nothing runs"
        );
    }

    #[test]
    fn a_tab_closed_mid_start_starts_nothing() {
        let mut app = TestAppContext::single();
        let fake = Arc::new(Fake::default());
        let tools = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        ready(&fake, tools.path(), home.path());
        let (open_gate, gate) = std::sync::mpsc::channel();
        *fake.gate.lock().unwrap() = Some(gate);
        let jobs = Jobs::new();
        let watch = jobs.watch();
        let (_, dock, cx) = open(&mut app, fake.clone(), &jobs);
        dock.update(cx, |d, cx| {
            d.set_book(Some("acme".into()), cx);
            d.set_open(true, cx);
        });
        until(cx, "starting", |cx| {
            cx.read(|cx| dock.read(cx).shown()) == Shown::Starting
        });
        // The tab closes while the owner is still finding the agent.
        drop(jobs);
        open_gate.send(()).unwrap();
        assert!(watch.wait_ended(Duration::from_secs(10)));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        assert_eq!(cx.read(|cx| dock.read(cx).shown()), Shown::Starting);
        assert!(cx.read(|cx| dock.read(cx).screen()).is_none(), "no child");
    }

    #[test]
    fn another_book_or_agent_drops_the_last_session() {
        let mut app = TestAppContext::single();
        let fake = Arc::new(Fake::default());
        let tools = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        ready(&fake, tools.path(), home.path());
        let jobs = Jobs::new();
        let (host, dock, cx) = open(&mut app, fake.clone(), &jobs);
        dock.update(cx, |d, cx| {
            d.set_book(Some("acme".into()), cx);
            d.set_open(true, cx);
        });
        until_screen(&dock, cx, "ready");
        // The Codex chip: chosen, reported, started over for it.
        let codex = cx.debug_bounds("dock-codex").unwrap();
        cx.simulate_click(codex.center(), gpui::Modifiers::none());
        assert!(cx.read(|cx| {
            host.read(cx)
                .events
                .contains(&DockEvent::AgentChosen(Agent::Codex))
        }));
        until(cx, "codex asked", |_| {
            fake.asked
                .lock()
                .unwrap()
                .contains(&"Codex acme".to_string())
        });
        until_screen(&dock, cx, "ready");
        // Another book: the last one's session is dropped, a new one asked.
        dock.update(cx, |d, cx| d.set_book(Some("other".into()), cx));
        until(cx, "other asked", |_| {
            fake.asked
                .lock()
                .unwrap()
                .contains(&"Codex other".to_string())
        });
        // Closed: header only.
        dock.update(cx, |d, cx| d.set_open(false, cx));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let b = cx.debug_bounds("agent-dock").unwrap();
        assert_eq!(f32::from(b.size.height), HEADER_HEIGHT);
    }

    #[test]
    fn not_offered_draws_and_starts_nothing() {
        let _hidden = crate::dock::pretend_not_offered();
        let mut app = TestAppContext::single();
        let fake = Arc::new(Fake::default());
        let jobs = Jobs::new();
        let (_, dock, cx) = open(&mut app, fake.clone(), &jobs);
        dock.update(cx, |d, cx| {
            d.set_book(Some("acme".into()), cx);
            d.set_open(true, cx);
        });
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        assert!(cx.debug_bounds("dock-toggle").is_none());
        assert_eq!(cx.read(|cx| dock.read(cx).shown()), Shown::Idle);
        assert!(fake.asked.lock().unwrap().is_empty());
    }

    #[test]
    fn gpui_key_names_map_like_egui() {
        let none = TermMods::default();
        let ctrl = TermMods { ctrl: true, ..none };
        let b = |k: &str, m| term_key(k).and_then(|k| term_key_bytes(k, m, false));
        assert_eq!(b("c", ctrl), Some(vec![3]));
        assert_eq!(b("enter", none), Some(b"\r".to_vec()));
        assert_eq!(b("up", none), Some(b"\x1b[A".to_vec()));
        assert_eq!(b("f5", none), Some(b"\x1b[15~".to_vec()));
        assert_eq!(b("f12", none), Some(b"\x1b[24~".to_vec()));
        assert_eq!(b("a", none), None, "typed text comes as text");
        assert_eq!(
            cells_in(1000.0, 170.0, 8.0, 17.0),
            Cells {
                cols: 125,
                rows: 10
            }
        );
        assert_eq!(cells_in(1.0, 1.0, 8.0, 17.0), Cells { cols: 2, rows: 1 });
    }
}
