//! The GPUI viewer's shell: the window's root view, [`WbApp`]. It holds one
//! [`Tab`] per open company (its loader, its books, its history, its pages'
//! state), and draws the tab bar, the sidebar (a rail of icons when
//! narrow), the top bar with Back and Forward, and the page of the route
//! in front (ui/page.rs).
//!
//! ```text
//! GOAL: the egui viewer's shell, drawn natively: the same books, the
//!       same routes, the same history, nothing made up.
//! SOURCE: WB-app (the viewer's product rules: docs/spec/claims/);
//!         CONVENTION (browser history: nav.rs).
//! INVARIANTS:
//!   1. A tab's books come only from its loader (data.rs): each update
//!      wakes the window through a jobs::Wake, and the window takes it
//!      at once (pump). No page draws a number the books do not hold.
//!   2. Back and Forward (top bar, Alt+Left/Right, the mouse's back and
//!      forward buttons) move the front tab's Nav only.
//!   3. Loading, a failed load, and a route not ported yet are each said
//!      as such, never drawn as an empty page that looks finished.
//!   4. Reload drops the tab's loader (letting go of the books) and starts
//!      a new one over the same Source.
//! ```

use super::kit::{self, Tone};
use super::page::{self, PageCx, PageState};
use super::theme::{COMPACT_BELOW, Mode, Palette, RAIL_W, SIDEBAR_W, ui_font};
use crate::books::Books;
use crate::data::{Loader, Source, Update};
use crate::jobs::{Jobs, Wake};
use crate::nav::{Nav, Route, Section};
use egui_phosphor::regular as icon;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, Context, FocusHandle, Focusable, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, NavigationDirection, ParentElement, Render, Role, ScrollHandle,
    SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};
use std::sync::Arc;

/// One open company.
pub struct Tab {
    /// Where its books come from.
    pub source: Source,
    /// Its loader, while it has one (dropped on close and on reload).
    loader: Option<Loader>,
    /// The tab's background jobs (the loader's thread is one).
    jobs: Jobs,
    /// The books as last loaded.
    pub books: Option<Arc<Books>>,
    /// Why the last load failed, until one succeeds.
    pub error: Option<String>,
    /// Where the tab is, and how it got there.
    pub nav: Nav,
    /// Its pages' state (what is expanded, what was copied, ranges).
    pub pages: PageState,
    /// Updates taken from the loader, for "Live · N updates".
    pub updates: usize,
}

impl Tab {
    /// A tab over `source`, its loader started and waking with `wake`.
    pub fn open(source: Source, wake: Wake) -> Tab {
        let jobs = Jobs::new();
        let loader = Some(Loader::spawn_in(source.clone(), wake, &jobs.spawner()));
        Tab {
            source,
            loader,
            jobs,
            books: None,
            error: None,
            nav: Nav::new(Route::Overview),
            pages: PageState::default(),
            updates: 0,
        }
    }

    /// A tab over books already loaded, with no loader (tests,
    /// screenshots).
    pub fn with_books(books: Arc<Books>) -> Tab {
        Tab {
            source: Source {
                data_dir: books.data_dir.clone(),
                today: Some(books.today),
            },
            loader: None,
            jobs: Jobs::new(),
            books: Some(books),
            error: None,
            nav: Nav::new(Route::Overview),
            pages: PageState::default(),
            updates: 0,
        }
    }

    /// Take what the loader has sent (INVARIANT 1). Whether anything came.
    pub fn pump(&mut self) -> bool {
        let updates = self.loader.as_ref().map(Loader::poll).unwrap_or_default();
        let any = !updates.is_empty();
        for u in updates {
            match u {
                Update::Books(b) => {
                    self.books = Some(b);
                    self.error = None;
                    self.updates += 1;
                }
                Update::Error(e) => self.error = Some(e),
                // books.show (the agent's "look here") is not followed by
                // the GPUI viewer yet: company.rs `show` is egui's.
                Update::Show(_) => {}
            }
        }
        any
    }

    /// Start over: a new loader over the same books (INVARIANT 4).
    pub fn reload(&mut self, wake: Wake) {
        self.loader = None;
        self.error = None;
        self.loader = Some(Loader::spawn_in(
            self.source.clone(),
            wake,
            &self.jobs.spawner(),
        ));
    }

    /// Whether the tab is still waiting for its first books.
    pub fn loading(&self) -> bool {
        self.books.is_none() && self.error.is_none()
    }

    /// The tab's title: the company's name, else its folder's.
    pub fn title(&self) -> String {
        if let Some(b) = &self.books {
            return b.company_name().to_string();
        }
        self.source
            .data_dir
            .parent()
            .and_then(|d| d.file_name())
            .or_else(|| self.source.data_dir.file_name())
            .map_or_else(|| "Books".into(), |n| n.to_string_lossy().into_owned())
    }

    /// Its background work, for a close that waits on it.
    pub fn jobs(&self) -> &Jobs {
        &self.jobs
    }
}

/// What the window opens with.
pub enum Launch {
    /// Companies to show (app.rs Start).
    Start(crate::app::Start),
    /// No books yet: the first-run page (welcome.rs), not ported yet.
    FirstRun,
}

/// The window's root view.
pub struct WbApp {
    tabs: Vec<Tab>,
    active: usize,
    mode: Mode,
    focus: FocusHandle,
    scroll: ScrollHandle,
    wake: Wake,
    /// The books server the window runs, if it runs one (serving.rs).
    serving: Option<crate::serving::Serving>,
    first_run: bool,
    _pump: Option<gpui::Task<()>>,
}

impl WbApp {
    /// The live app: the companies `launch` names, each loading.
    pub fn new(launch: Launch, cx: &mut Context<Self>) -> Self {
        let (tx, rx) = async_channel::unbounded::<()>();
        let wake: Wake = Arc::new(move || {
            let _ = tx.try_send(());
        });
        let pump = cx.spawn(async move |this, cx| {
            while rx.recv().await.is_ok() {
                // Several wakes are one look.
                while rx.try_recv().is_ok() {}
                if this.update(cx, |app, cx| app.pump(cx)).is_err() {
                    break;
                }
            }
        });
        let mut app = Self::new_with(launch, crate::owner::current(), wake, cx);
        app._pump = Some(pump);
        app
    }

    /// [`Self::new`] with the owner and the loaders' wake given: tests
    /// give no owner (no server starts) and a wake of their own, and
    /// call [`Self::pump`] themselves (GPUI's test scheduler refuses
    /// wakes from another thread).
    pub fn new_with(
        launch: Launch,
        owner: Option<Arc<dyn crate::owner::Owner>>,
        wake: Wake,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut app = Self::bare(wake, cx);
        match launch {
            Launch::FirstRun => app.first_run = true,
            Launch::Start(start) => {
                let sources = start_sources(start);
                let ids: Vec<String> = sources
                    .iter()
                    .filter_map(|s| crate::owner::book_id_of_dir(&s.data_dir))
                    .collect();
                app.serving = Some(crate::serving::Serving::start(owner, ids));
                for s in sources {
                    app.open(s);
                }
            }
        }
        app
    }

    /// An app over books already loaded, one tab each (tests,
    /// screenshots): no loader, no server.
    pub fn with_books(books: Vec<Arc<Books>>, cx: &mut Context<Self>) -> Self {
        let mut app = Self::bare(Arc::new(|| {}), cx);
        app.tabs = books.into_iter().map(Tab::with_books).collect();
        app
    }

    fn bare(wake: Wake, cx: &mut Context<Self>) -> Self {
        WbApp {
            tabs: Vec::new(),
            active: 0,
            mode: Mode::Light,
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            wake,
            serving: None,
            first_run: false,
            _pump: None,
        }
    }

    /// Open a tab over `source` and bring it to the front.
    pub fn open(&mut self, source: Source) -> usize {
        self.tabs.push(Tab::open(source, self.wake.clone()));
        self.active = self.tabs.len() - 1;
        self.active
    }

    /// Close tab `i` (its loader lets go of the books).
    pub fn close(&mut self, i: usize, cx: &mut Context<Self>) {
        if i >= self.tabs.len() {
            return;
        }
        let tab = self.tabs.remove(i);
        if let (Some(s), Some(id)) = (
            &self.serving,
            crate::owner::book_id_of_dir(&tab.source.data_dir),
        ) {
            s.close(&id);
        }
        if self.active >= self.tabs.len() {
            self.active = self.tabs.len().saturating_sub(1);
        } else if i < self.active {
            self.active -= 1;
        }
        cx.notify();
    }

    /// Take every tab's loader updates (INVARIANT 1).
    pub fn pump(&mut self, cx: &mut Context<Self>) {
        let mut any = false;
        for t in &mut self.tabs {
            any |= t.pump();
        }
        if any {
            cx.notify();
        }
    }

    pub fn tabs(&self) -> &[Tab] {
        &self.tabs
    }

    pub fn active(&self) -> usize {
        self.active
    }

    pub fn activate(&mut self, i: usize, cx: &mut Context<Self>) {
        if i < self.tabs.len() {
            self.active = i;
            cx.notify();
        }
    }

    pub fn tab(&self) -> Option<&Tab> {
        self.tabs.get(self.active)
    }

    pub fn tab_mut(&mut self) -> Option<&mut Tab> {
        self.tabs.get_mut(self.active)
    }

    /// The front tab's route.
    pub fn route(&self) -> Option<&Route> {
        self.tab().map(|t| &t.nav.current)
    }

    /// Go to `r` in the front tab (pages call this from their links).
    pub fn go(&mut self, r: Route, cx: &mut Context<Self>) {
        if let Some(t) = self.tab_mut() {
            t.nav.go(r);
            self.scroll.set_offset(gpui::point(px(0.0), px(0.0)));
            cx.notify();
        }
    }

    pub fn back(&mut self, cx: &mut Context<Self>) {
        if let Some(t) = self.tab_mut()
            && t.nav.can_back()
        {
            t.nav.back();
            cx.notify();
        }
    }

    pub fn forward(&mut self, cx: &mut Context<Self>) {
        if let Some(t) = self.tab_mut()
            && t.nav.can_forward()
        {
            t.nav.forward();
            cx.notify();
        }
    }

    /// Reload the front tab's books (INVARIANT 4).
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let wake = self.wake.clone();
        if let Some(t) = self.tab_mut() {
            t.reload(wake);
            cx.notify();
        }
    }

    /// The handle the window's keys go to.
    pub fn focus_handle_ref(&self) -> &FocusHandle {
        &self.focus
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        self.mode = mode;
        cx.notify();
    }

    /// The window's title: the front company's, then the app's.
    pub fn window_title(&self) -> String {
        match self.tab() {
            Some(t) => format!("{} — Wanderbooks", t.title()),
            None => "Wanderbooks".into(),
        }
    }

    fn on_key(&mut self, ev: &KeyDownEvent, _w: &mut Window, cx: &mut Context<Self>) {
        let k = &ev.keystroke;
        let m = k.modifiers;
        match k.key.as_str() {
            "left" if m.alt => self.back(cx),
            "right" if m.alt => self.forward(cx),
            "[" if m.platform => self.back(cx),
            "]" if m.platform => self.forward(cx),
            "r" if m.control || m.platform => self.reload(cx),
            d if (m.control || m.platform) && d.len() == 1 => {
                if let Some(n) = d.chars().next().and_then(|c| c.to_digit(10))
                    && n >= 1
                {
                    self.activate(n as usize - 1, cx);
                }
            }
            _ => {}
        }
    }

    fn tab_bar(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("tab-bar")
            .debug_selector(|| "tab-bar".to_string())
            .role(Role::TabList)
            .aria_label("Open companies")
            .w_full()
            .h(px(36.0))
            .flex_shrink_0()
            .bg(p.sidebar)
            .border_b_1()
            .border_color(p.border)
            .px(px(8.0))
            .flex()
            .flex_row()
            .items_end()
            .gap(px(4.0))
            .overflow_x_scroll()
            .children(self.tabs.iter().enumerate().map(|(i, t)| {
                let on = i == self.active;
                let title: SharedString = t.title().into();
                let hover = p.hover;
                div()
                    .id(("tab", i))
                    .debug_selector(move || format!("tab-{i}"))
                    .role(Role::Tab)
                    .aria_label(title.clone())
                    .aria_selected(on)
                    .h(px(30.0))
                    .px(px(10.0))
                    .rounded_t(px(8.0))
                    .when(on, |d| {
                        d.bg(p.bg).border_1().border_b_0().border_color(p.border)
                    })
                    .when(!on, |d| d.hover(move |s| s.bg(hover)))
                    .cursor_pointer()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .on_click(cx.listener(move |this, _, _, cx| this.activate(i, cx)))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(if on {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if on { p.text } else { p.muted })
                            .whitespace_nowrap()
                            .child(title.clone()),
                    )
                    .child(kit::icon_button(
                        format!("tab-close-{i}"),
                        icon::X,
                        format!("Close {title}"),
                        true,
                        p,
                        cx.listener(move |this, _, _, cx| this.close(i, cx)),
                    ))
            }))
            .into_any_element()
    }

    fn sidebar(&self, p: &Palette, compact: bool, cx: &mut Context<Self>) -> AnyElement {
        let tab = self.tab();
        let current = tab.map(|t| t.nav.current.section());
        let attention = tab
            .and_then(|t| t.books.as_ref())
            .map_or(0, |b| b.attention.len());
        let name = tab.map(Tab::title).unwrap_or_default();
        let initial: String = name
            .chars()
            .next()
            .map(|c| c.to_uppercase().collect())
            .unwrap_or_default();
        let rows = Section::ALL.iter().map(|&s| {
            let on = Some(s) == current;
            let hover = p.hover;
            div()
                .id(SharedString::from(format!("nav-{}", section_key(s))))
                .debug_selector(move || format!("nav-{}", section_key(s)))
                .role(Role::Link)
                .aria_label(s.title())
                .aria_selected(on)
                .w_full()
                .h(px(34.0))
                .px(px(if compact { 0.0 } else { 10.0 }))
                .rounded(px(8.0))
                .when(on, |d| d.bg(p.surface).border_1().border_color(p.border))
                .when(!on, |d| d.hover(move |st| st.bg(hover)))
                .cursor_pointer()
                .flex()
                .flex_row()
                .items_center()
                .when(compact, |d| d.justify_center())
                .gap(px(10.0))
                .on_click(cx.listener(move |this, _, _, cx| this.go(s.home(), cx)))
                .child(kit::icon(
                    s.icon(),
                    16.0,
                    if on { p.accent } else { p.muted },
                ))
                .when(!compact, |d| {
                    d.child(
                        div()
                            .flex_1()
                            .text_size(px(13.5))
                            .font_weight(if on {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if on { p.text } else { p.muted })
                            .child(s.title()),
                    )
                    .when(s == Section::Overview && attention > 0, |d| {
                        d.child(kit::pill(attention.to_string(), p.warning, p.warning_soft))
                    })
                })
        });
        let mode = self.mode;
        let status = tab.map(|t| live_status(t, p));
        div()
            .id("sidebar")
            .debug_selector(|| "sidebar".to_string())
            .role(Role::Navigation)
            .aria_label("Sections")
            .w(px(if compact { RAIL_W } else { SIDEBAR_W }))
            .h_full()
            .flex_shrink_0()
            .bg(p.sidebar)
            .border_r_1()
            .border_color(p.border)
            .px(px(if compact { 8.0 } else { 12.0 }))
            .py(px(16.0))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .when(compact, |d| d.justify_center())
                    .gap(px(10.0))
                    .mb(px(12.0))
                    .child(
                        div()
                            .w(px(26.0))
                            .h(px(26.0))
                            .rounded(px(7.0))
                            .bg(p.accent)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(gpui::white())
                            .child(initial),
                    )
                    .when(!compact, |d| {
                        d.child(
                            div()
                                .id("company-name")
                                .role(Role::Heading)
                                .aria_level(1)
                                .aria_label(name.clone())
                                .flex_1()
                                .min_w(px(0.0))
                                .overflow_x_hidden()
                                .whitespace_nowrap()
                                .text_size(px(14.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.text)
                                .child(name.clone()),
                        )
                    }),
            )
            .child(
                div()
                    .id("sidebar-links")
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .children(rows),
            )
            .child(
                div()
                    .pt(px(8.0))
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        kit::button(
                            "theme-toggle",
                            if compact {
                                match mode {
                                    Mode::Light => "Light",
                                    Mode::Dark => "Dark",
                                }
                            } else {
                                mode.label()
                            },
                            Tone::Plain,
                            p,
                            cx.listener(move |this, _, _, cx| this.set_mode(mode.toggle(), cx)),
                        )
                        .aria_label(format!("Color scheme: {}. Switch.", mode.label())),
                    )
                    .when(!compact, |d| d.children(status)),
            )
            .into_any_element()
    }

    fn topbar(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let (can_back, can_fwd, crumb) = self.tab().map_or((false, false, String::new()), |t| {
            (
                t.nav.can_back(),
                t.nav.can_forward(),
                page::title(&t.nav.current, t.books.as_deref()),
            )
        });
        div()
            .id("top-bar")
            .debug_selector(|| "top-bar".to_string())
            .role(Role::Toolbar)
            .aria_label("Navigation")
            .w_full()
            .h(px(52.0))
            .flex_shrink_0()
            .px(px(16.0))
            .bg(p.bg)
            .border_b_1()
            .border_color(p.border)
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.0))
            .child(kit::icon_button(
                "nav-back",
                icon::ARROW_LEFT,
                "Back (Alt+Left)",
                can_back,
                p,
                cx.listener(|this, _, _, cx| this.back(cx)),
            ))
            .child(kit::icon_button(
                "nav-forward",
                icon::ARROW_RIGHT,
                "Forward (Alt+Right)",
                can_fwd,
                p,
                cx.listener(|this, _, _, cx| this.forward(cx)),
            ))
            .child(
                div()
                    .id("crumb")
                    .debug_selector(|| "crumb".to_string())
                    .ml(px(6.0))
                    .flex_1()
                    .min_w(px(0.0))
                    .overflow_x_hidden()
                    .whitespace_nowrap()
                    .text_size(px(13.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.text)
                    .child(crumb),
            )
            .child(kit::icon_button(
                "reload",
                icon::ARROW_CLOCKWISE,
                "Reload the books (Ctrl+R)",
                self.tab()
                    .is_some_and(|t| t.loader.is_some() || t.error.is_some()),
                p,
                cx.listener(|this, _, _, cx| this.reload(cx)),
            ))
            .into_any_element()
    }

    fn body(&self, p: &Palette, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let narrow = width < 560.0;
        if self.first_run {
            return kit::unported("First-run setup", p).into_any_element();
        }
        let Some(t) = self.tab() else {
            return kit::empty(icon::BUILDINGS, "No company open", "", p).into_any_element();
        };
        if let Some(b) = t.books.clone() {
            let route = t.nav.current.clone();
            let banner = t.error.clone().map(|e| error_card(&e, true, p, cx));
            let pc = PageCx {
                books: &b,
                p: *p,
                width,
                narrow,
                route: &route,
                state: &t.pages,
            };
            let pg = page::render(&pc, cx);
            return div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(16.0))
                .children(banner)
                .child(pg)
                .into_any_element();
        }
        if let Some(e) = t.error.clone() {
            return error_card(&e, false, p, cx).into_any_element();
        }
        kit::card(p)
            .id("loading")
            .debug_selector(|| "loading".to_string())
            .role(Role::Status)
            .aria_label("Loading the books")
            .child(div().text_size(px(13.5)).text_color(p.muted).child(format!(
                "Loading the books in {}…",
                t.source.data_dir.display()
            )))
            .into_any_element()
    }
}

/// The failed load, and Try again (INVARIANT 3, 4). `stale`: older books
/// are still shown under it.
fn error_card(e: &str, stale: bool, p: &Palette, cx: &mut Context<WbApp>) -> AnyElement {
    let n = p.negative;
    kit::card(p)
        .id("load-error")
        .debug_selector(|| "load-error".to_string())
        .role(Role::Alert)
        .aria_label(format!("The books could not be read: {e}"))
        .border_color(n)
        .child(
            div()
                .text_size(px(13.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(n)
                .child(if stale {
                    "The books could not be read again; this is how they were last read."
                } else {
                    "The books could not be read."
                }),
        )
        .child(
            div()
                .text_size(px(12.5))
                .text_color(p.muted)
                .child(e.to_string()),
        )
        .child(div().flex().child(kit::button(
            "load-retry",
            "Try again",
            Tone::Accent,
            p,
            cx.listener(|this, _, _, cx| this.reload(cx)),
        )))
        .into_any_element()
}

/// "Live", how many updates, as of when (the egui sidebar's footer).
fn live_status(t: &Tab, p: &Palette) -> impl IntoElement {
    let (dot, text) = match (&t.books, &t.error) {
        (_, Some(_)) => (p.negative, "Not reading".to_string()),
        (None, None) => (p.faint, "Loading…".to_string()),
        (Some(b), None) => (
            if t.loader.is_some() {
                p.positive
            } else {
                p.faint
            },
            format!(
                "{} · as of {}",
                if t.loader.is_some() {
                    "Live"
                } else {
                    "Not following"
                },
                crate::fmt::date_short(b.today)
            ),
        ),
    };
    div()
        .id("live-status")
        .debug_selector(|| "live-status".to_string())
        .role(Role::Status)
        .aria_label(text.clone())
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .child(div().w(px(7.0)).h(px(7.0)).rounded(px(99.0)).bg(dot))
        .child(div().text_size(px(11.5)).text_color(p.muted).child(text))
}

/// A section's stable name (selectors and keys).
pub fn section_key(s: Section) -> &'static str {
    match s {
        Section::Overview => "overview",
        Section::Cash => "cash",
        Section::Profit => "profit",
        Section::Transactions => "transactions",
        Section::Reports => "reports",
        Section::Accounts => "accounts",
        Section::Assets => "assets",
        Section::Parties => "parties",
        Section::Projects => "projects",
        Section::Invoices => "invoices",
        Section::Documents => "documents",
        Section::Company => "company",
        Section::Journal => "journal",
    }
}

/// The sources a start opens. Restore opens the root's first company: the
/// list kept from last time lives in eframe's storage, which the GPUI
/// viewer does not read yet.
fn start_sources(start: crate::app::Start) -> Vec<Source> {
    match start {
        crate::app::Start::Only(s) => vec![s],
        crate::app::Start::Restore { fallback, .. } => vec![fallback],
    }
}

impl Focusable for WbApp {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Drop for WbApp {
    fn drop(&mut self) {
        // Loaders first (they let go of the books), then the server.
        self.tabs.clear();
        if let Some(s) = &self.serving {
            s.close_host();
        }
    }
}

impl Render for WbApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.mode.palette();
        let vw = f32::from(window.viewport_size().width);
        let compact = vw < COMPACT_BELOW;
        let side = if compact { RAIL_W } else { SIDEBAR_W };
        let content = vw - side;
        let pad = if content < 560.0 { 16.0 } else { 32.0 };
        let width = (content - 2.0 * pad).max(200.0);
        let title = self.window_title();
        window.set_window_title(&title);
        let body = self.body(&p, width, cx);
        let tabs = if self.tabs.len() > 1 {
            Some(self.tab_bar(&p, cx))
        } else {
            None
        };
        div()
            .id("app-root")
            .debug_selector(|| "app-root".to_string())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| window.focus(&this.focus, cx)),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|this, _, _, cx| this.back(cx)),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Forward),
                cx.listener(|this, _, _, cx| this.forward(cx)),
            )
            .font(ui_font(FontWeight::NORMAL))
            .size_full()
            .bg(p.bg)
            .text_color(p.text)
            .flex()
            .flex_col()
            .overflow_hidden()
            .children(tabs)
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .flex()
                    .flex_row()
                    .child(self.sidebar(&p, compact, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .h_full()
                            .flex()
                            .flex_col()
                            .child(self.topbar(&p, cx))
                            .child(
                                div()
                                    .id("page-scroll")
                                    .role(Role::Main)
                                    .aria_label("Page")
                                    .track_scroll(&self.scroll)
                                    .flex_1()
                                    .min_h(px(0.0))
                                    .w_full()
                                    .overflow_y_scroll()
                                    .child(
                                        div()
                                            .w_full()
                                            .px(px(pad))
                                            .pt(px(20.0))
                                            .pb(px(32.0))
                                            .child(body),
                                    ),
                            ),
                    ),
            )
    }
}
