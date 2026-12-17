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
//!   3. Loading and a failed load are each said
//!      as such, never drawn as an empty page that looks finished.
//!   4. Reload drops the tab's loader (letting go of the books) and starts
//!      a new one over the same Source.
//!   5. Each tab has its own agent dock (ui/dock.rs) over the tab's jobs,
//!      when the viewer has an owner and the dock is offered; its height
//!      is the app's, one for every tab. A dock opened later starts closed
//!      (opening a company starts no agent nobody asked for); the dock
//!      kept open is the front tab's at the next start.
//!   6. Closing a tab or the window follows ui/lifecycle.rs: a job that
//!      changes the books holds it, an assistant connected warns first,
//!      the server is closed and its report shown before the window goes.
//!      A closed tab's jobs are stopped and, at the window's end, waited
//!      for (bounded: the agent's grace and a little more), so no agent
//!      outlives the window.
//!   7. A plain start opens the companies kept open last time, in order,
//!      the same one in front; a start naming a company never writes that
//!      list (crate::app INVARIANT 3). Every key the GPUI viewer does not
//!      own is written back as read (lifecycle INVARIANT 1).
//!   8. `books.show` offers a destination in its own tab. Only the
//!      person's View click navigates, using crate::show and recording
//!      history. An invalid target changes nothing. Who is connected,
//!      the Connect page and a web assistant's request come only from
//!      the server's answer in ui/connect.rs (the close warnings of 6 too).
//!   9. What is kept is the egui viewer's (ui/preferences.rs), written
//!      every 30 seconds, when a tab or the window closes, and when the
//!      program quits; after the window's tabs are gone, never again.
//! ```

use super::dock::{AgentDock, DockColors, DockEvent};
use super::kit::{self, Tone};
use super::lifecycle::{self, Dialog, Kept, TabClose, WindowClose};
use super::page::{self, PageCx, PageState};
use super::preferences::{self, Company};
use super::theme::{COMPACT_BELOW, Mode, Palette, RAIL_W, SIDEBAR_W, ui_font};
use crate::books::Books;
use crate::data::{Loader, Source, Update};
use crate::icons as icon;
use crate::jobs::{Jobs, Wake, Watch};
use crate::nav::{Nav, Route, Section};
use crate::owner::{Agent, Owner};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, AppContext, Context, Entity, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, NavigationDirection, ParentElement,
    Render, Role, ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Subscription,
    Window, WindowBounds, div, point, px, size,
};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

/// A dialog's buttons: (selector, words, whether it closes).
type Buttons = Vec<(&'static str, &'static str, bool)>;

/// The kept key of the dock's height (one for every tab).
pub const DOCK_HEIGHT_KEY: &str = "dock_height";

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
    scroll: ScrollHandle,
    /// Updates taken from the loader, for "Live · N updates".
    pub updates: usize,
    /// Its agent dock, when the viewer offers one (INVARIANT 5).
    pub dock: Option<Entity<AgentDock>>,
    _dock_events: Option<Subscription>,
    /// Its Books menu's dialog, job and outcome (ui/owner_dialogs.rs).
    pub owner: super::owner_dialogs::OwnerUi,
    /// What is kept of its company (ui/preferences.rs).
    pub company: Company,
    /// One suggestion per company. Never saved in preferences or history.
    pub(super) suggestion: Option<ledger_store::ops::ViewerTarget>,
    /// Reloading the same books must not revive a handled suggestion.
    last_show: Option<u64>,
}

impl Tab {
    /// A tab over `source`, its loader started and waking with `wake`.
    pub fn open(source: Source, wake: Wake) -> Tab {
        let jobs = Jobs::new();
        let pages = PageState::default();
        // Thumbnails are kept in the user's cache; tests keep none.
        let thumbs = if cfg!(test) {
            None
        } else {
            crate::receipts::thumb_dir()
        };
        pages
            .receipts
            .attach(jobs.spawner(), Some(wake.clone()), thumbs);
        let loader = Some(Loader::spawn_in(source.clone(), wake, &jobs.spawner()));
        Tab {
            source,
            loader,
            jobs,
            books: None,
            error: None,
            nav: Nav::new(Route::Overview),
            pages,
            scroll: ScrollHandle::new(),
            updates: 0,
            dock: None,
            _dock_events: None,
            owner: Default::default(),
            company: Company::default(),
            suggestion: None,
            last_show: None,
        }
    }

    /// A tab over books already loaded, with no loader (tests,
    /// screenshots).
    pub fn with_books(books: Arc<Books>) -> Tab {
        let jobs = Jobs::new();
        let pages = PageState::default();
        pages.receipts.attach(jobs.spawner(), None, None);
        Tab {
            company: Company::of_books(&books),
            source: Source {
                data_dir: books.data_dir.clone(),
                today: Some(books.today),
            },
            loader: None,
            jobs,
            books: Some(books),
            error: None,
            nav: Nav::new(Route::Overview),
            pages,
            scroll: ScrollHandle::new(),
            updates: 0,
            dock: None,
            _dock_events: None,
            owner: Default::default(),
            suggestion: None,
            last_show: None,
        }
    }

    /// Take what the loader has sent (INVARIANT 1). Whether anything came.
    /// An agent's `books.show` is offered, never done: books refresh in
    /// place, and only View (crate::show's resolver) goes where it asked.
    pub fn pump(&mut self) -> bool {
        let updates = self.loader.as_ref().map(Loader::poll).unwrap_or_default();
        let any = !updates.is_empty();
        for u in updates {
            match u {
                Update::Books(b) => {
                    if self.company.loaded(&b, &mut self.nav, &mut self.pages) {
                        self.suggestion = None;
                        self.last_show = None;
                        self.scroll.set_offset(gpui::point(px(0.), px(0.)));
                    }
                    self.books = Some(b);
                    self.error = None;
                    self.updates += 1;
                    self.pages.receipts.refresh();
                }
                Update::Error(e) => self.error = Some(e),
                Update::Show(cmd) => {
                    if self.last_show != Some(cmd.seq) {
                        self.last_show = Some(cmd.seq);
                        self.offer(cmd.target);
                    }
                }
            }
        }
        any | self.pages.receipts.pump() | self.owner.poll()
    }

    fn can_reload(&self) -> bool {
        self.loader.is_some() || self.error.is_some()
    }

    /// Ignore invalid requests without displacing a valid suggestion.
    pub(super) fn offer(&mut self, target: ledger_store::ops::ViewerTarget) {
        if let Some(b) = self.books.as_deref()
            && crate::show::resolve(b, target.clone()).is_some()
        {
            self.suggestion = Some(target);
        }
    }

    /// The View button's destination, with its current title after a refresh.
    pub fn offered_view(&self) -> Option<String> {
        let b = self.books.as_deref()?;
        let shown = crate::show::resolve(b, self.suggestion.clone()?)?;
        Some(page::title(&shown.route, Some(b)))
    }

    /// Apply the complete resolved target only after all its fields validate.
    pub fn show(&mut self, target: ledger_store::ops::ViewerTarget) {
        let Some(b) = self.books.clone() else { return };
        let Some(s) = crate::show::resolve(&b, target) else {
            return;
        };
        if let Some(range) = s.account_range {
            self.pages.account_range = range;
        }
        if let Some((columns, compare, range)) = s.report {
            self.pages.reports.columns = columns;
            self.pages.reports.compare = compare;
            self.pages.reports.custom = None;
            self.pages.reports.open = None;
            self.pages.report_range = range;
        }
        if let Some(query) = s.search {
            self.pages.accounts.find_account = None;
            self.pages.transactions = super::transactions::State {
                initial_query: Some(query),
                ..Default::default()
            };
        }
        self.go(s.route);
    }

    fn go(&mut self, route: Route) {
        self.nav.go_from(route, self.scroll.offset().y.into());
        self.scroll.set_offset(gpui::point(px(0.), px(0.)));
    }

    /// Start over: a new loader over the same books (INVARIANT 4).
    pub fn reload(&mut self, wake: Wake) {
        self.loader = None;
        self.pages.receipts.reset();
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

    /// The company name as last known until the books load, else its folder's.
    pub fn company_name(&self) -> String {
        if let Some(b) = &self.books {
            return b.company_name().to_string();
        }
        if let Some(name) = self.company.name() {
            return name.to_string();
        }
        let dir = &self.source.data_dir;
        let company = if self.company.in_root {
            dir.as_path()
        } else {
            dir.parent().unwrap_or(dir)
        };
        company
            .file_name()
            .or_else(|| dir.file_name())
            .map_or_else(|| "Books".into(), |n| n.to_string_lossy().into_owned())
    }

    fn short_name(&self) -> Option<&str> {
        if !self.company.in_root {
            return None;
        }
        self.source.data_dir.file_name()?.to_str()
    }

    /// The complete tab label, also used in the window title and close dialogs.
    pub fn title(&self) -> String {
        crate::company::book_label(&self.company_name(), self.short_name())
    }

    /// Whether it follows its books live (it has a loader).
    pub fn following(&self) -> bool {
        self.loader.is_some()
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
    /// No books yet: the first-run page (ui/welcome.rs), standing at
    /// `state`; `root` (`--root`) and `today` are for the books it opens.
    FirstRun {
        root: Option<PathBuf>,
        today: Option<chrono::NaiveDate>,
        state: crate::owner::FirstRun,
    },
}

/// The window's root view.
pub struct WbApp {
    pub(super) tabs: Vec<Tab>,
    pub(super) active: usize,
    mode: Mode,
    focus: FocusHandle,
    pub(super) wake: Wake,
    /// The books server the window runs, if it runs one (serving.rs).
    pub(super) serving: crate::serving::Serving,
    /// The navigation's own state (ui/navigation.rs).
    navui: super::navigation::NavUi,
    _pump: Option<gpui::Task<()>>,
    /// Who starts agents (the docks); none in tests that give none.
    pub(super) owner: Option<Arc<dyn Owner>>,
    /// The preferences, as read and as they will be written (INVARIANT 7).
    kept: Kept,
    /// The data root the open list is kept for, and whether it is written.
    root: Option<PathBuf>,
    writes_open_list: bool,
    /// The docks' height and the agent a new dock takes (INVARIANT 5).
    dock_height: f32,
    dock_agent: Agent,
    /// The dialog up (lifecycle.rs), and whether the person confirmed a
    /// window close the assistants were warned of.
    dialog: Dialog,
    assistants_ok: bool,
    /// Who is connected to each company, as the server said
    /// (ui/connect.rs): the close warnings read it.
    pub(super) assist: super::connect::Assist,
    /// The jobs of tabs closed, waited for at the window's end.
    closed_jobs: Vec<Watch>,
    _dialog_watch: Option<gpui::Task<()>>,
    /// The Books, Export or "+" popover open (ui/menu.rs).
    menu: super::menu::Open,
    /// The first-run page, while there are no books (ui/welcome.rs).
    welcome: Option<super::welcome::WelcomeUi>,
    _update_look: Option<gpui::Task<()>>,
    /// The window has let its tabs go: nothing more is kept (INVARIANT 9).
    shut: bool,
    _autosave: Option<gpui::Task<()>>,
    /// Remembered company names by book id (for "+" and loading tabs).
    names: BTreeMap<String, String>,
    /// Last known windowed size, only populated for real windows.
    window_size: Option<(f32, f32)>,
    _window_sub: Option<Subscription>,
    /// Tab bar scroll handle and last (active, count) revealed.
    tab_scroll: ScrollHandle,
    tab_revealed: Cell<(usize, usize)>,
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
        let kept = Kept::load(crate::prefs::prepare());
        let mut app = Self::new_kept(launch, crate::owner::current(), wake, kept, cx);
        app._pump = Some(pump);
        // The update waiting and a newer version are looked at again now
        // and then (owner_dialogs::UPDATE_LOOK), as the egui menu did.
        if app.owner.is_some() {
            let timer = cx.background_executor().clone();
            app._update_look = Some(cx.spawn(async move |this, cx| {
                loop {
                    timer.timer(super::owner_dialogs::UPDATE_LOOK).await;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        break;
                    }
                }
            }));
        }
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
        Self::new_kept(launch, owner, wake, Kept::default(), cx)
    }

    /// [`Self::new_with`] over the preferences `kept` (INVARIANT 7).
    pub fn new_kept(
        launch: Launch,
        owner: Option<Arc<dyn Owner>>,
        wake: Wake,
        kept: Kept,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut app = Self::bare(wake, cx);
        app.owner = owner.clone();
        app.dock_height = kept
            .get(DOCK_HEIGHT_KEY)
            .and_then(|h| h.parse::<f32>().ok())
            .filter(|h| h.is_finite())
            .unwrap_or(super::dock::DEFAULT_HEIGHT)
            .clamp(120.0, 2000.0);
        app.dock_agent = kept
            .get("dock_agent")
            .and_then(|k| Agent::from_key(&k))
            .unwrap_or(Agent::Claude);
        let dock_open = kept.get("dock_open").is_some_and(|v| v == "true");
        app.kept = kept;
        // Before anything is drawn or a dock made: the scheme and its mode.
        let dark = matches!(
            cx.window_appearance(),
            gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
        );
        app.mode = app.navui.schemes.restore(|k| app.kept.get(k), dark);
        app._autosave = Some(preferences::autosave(cx));
        cx.on_app_quit(|app, cx| {
            app.save(cx);
            async {}
        })
        .detach();
        match launch {
            Launch::FirstRun { root, today, state } => {
                let p = app.palette();
                app.welcome = Some(super::welcome::WelcomeUi::new(state, root, today, &p, cx));
            }
            Launch::Start(start) => {
                let plan = start_plan(start, &app.kept);
                app.root = plan.root;
                app.writes_open_list = plan.writes;
                app.remember_names_from_kept();
                let ids: Vec<String> = plan
                    .sources
                    .iter()
                    .filter_map(|s| crate::owner::book_id_of_dir(&s.data_dir))
                    .collect();
                app.serving = crate::serving::Serving::start(owner, ids);
                for s in plan.sources {
                    app.open(s, cx);
                }
                app.active = plan.front.min(app.tabs.len().saturating_sub(1));
                app.start_polling(cx);
                // The dock left open was the front tab's.
                if dock_open && let Some(d) = app.tab().and_then(|t| t.dock.clone()) {
                    d.update(cx, |d, cx| d.set_open(true, cx));
                }
            }
        }
        app
    }

    /// Observe a real window's bounds so non-maximized, non-fullscreen
    /// window sizes are persisted on save without disturbing tiling WMs.
    pub fn track_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let record = |this: &mut Self, window: &Window| {
            if !window.is_fullscreen()
                && !window.is_maximized()
                && matches!(window.window_bounds(), WindowBounds::Windowed(_))
            {
                let vp = window.viewport_size();
                let (w, h) = (f32::from(vp.width), f32::from(vp.height));
                if w >= 360.0 && h >= 400.0 {
                    this.window_size = Some((w, h));
                }
            }
        };
        record(self, window);
        self._window_sub = Some(cx.observe_window_bounds(window, move |this, window, _| {
            record(this, window);
        }));
    }

    fn remember_names_from_kept(&mut self) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let Ok(r) = ledger_store::root::Root::find(Some(&root)) else {
            return;
        };
        for id in super::menu::list_books(&root) {
            if let Ok(book) = ledger_store::root::BookId::parse(&id)
                && let Some(name) = self
                    .kept
                    .get(&crate::app::company_key(&r.book_dir(&book), "name"))
            {
                self.names.insert(id, name);
            }
        }
    }

    /// Remembered company name for `id` (from kept preferences or loaded tabs).
    pub fn remembered_name(&self, id: &str) -> Option<&str> {
        self.names.get(id).map(String::as_str)
    }

    /// Whether the tab bar is currently displayed.
    pub fn has_tab_bar(&self) -> bool {
        self.tabs.len() > 1 || (self.root.is_some() && self.welcome.is_none())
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
            wake,
            serving: crate::serving::Serving::off(),
            navui: super::navigation::NavUi::default(),
            _pump: None,
            owner: None,
            kept: Kept::default(),
            root: None,
            writes_open_list: false,
            dock_height: super::dock::DEFAULT_HEIGHT,
            dock_agent: Agent::Claude,
            dialog: Dialog::Off,
            assistants_ok: false,
            assist: super::connect::Assist::default(),
            closed_jobs: Vec::new(),
            _dialog_watch: None,
            menu: super::menu::Open::None,
            welcome: None,
            _update_look: None,
            shut: false,
            _autosave: None,
            names: BTreeMap::new(),
            window_size: None,
            _window_sub: None,
            tab_scroll: ScrollHandle::new(),
            tab_revealed: Cell::new((0, 0)),
        }
    }

    /// Open a tab over `source` and bring it to the front; a company open
    /// already only comes to the front. Its dock starts closed, with the
    /// front tab's agent (INVARIANT 5).
    pub fn open(&mut self, source: Source, cx: &mut Context<Self>) -> usize {
        if let Some(i) = self
            .tabs
            .iter()
            .position(|t| t.source.data_dir == source.data_dir)
        {
            self.activate(i, cx);
            return i;
        }
        let mut tab = Tab::open(source, self.wake.clone());
        tab.company = Company::restore(
            &tab.source.data_dir,
            &self.kept,
            &mut tab.nav,
            &mut tab.pages,
        );
        if let Some(id) = crate::owner::book_id_of_dir(&tab.source.data_dir)
            && let Some(name) = self.names.get(&id)
        {
            tab.company.set_fallback_name(name.clone());
        }
        if let Some(owner) = self.owner.clone() {
            let agent = self
                .tab()
                .and_then(|t| t.dock.as_ref())
                .map_or(self.dock_agent, |d| d.read(cx).agent());
            let (colors, height) = (dock_colors(self.mode), self.dock_height);
            let (jobs, book) = (
                tab.jobs.spawner(),
                crate::owner::book_id_of_dir(&tab.source.data_dir),
            );
            let dock = cx.new(|cx| {
                let mut d = AgentDock::new(owner, jobs, colors, cx);
                d.set_book(book, cx);
                d.set_agent(agent, cx);
                d.set_height(height, cx);
                d
            });
            tab._dock_events =
                Some(cx.subscribe(&dock, |this, _, e: &DockEvent, cx| this.dock_event(*e, cx)));
            tab.dock = Some(dock);
        }
        if let Some(id) = crate::owner::book_id_of_dir(&tab.source.data_dir) {
            self.serving.open(&id);
        }
        self.tabs.push(tab);
        self.active = self.tabs.len() - 1;
        cx.notify();
        self.active
    }

    /// What a dock said: its height is every dock's; the rest is read
    /// from the front dock when kept.
    fn dock_event(&mut self, e: DockEvent, cx: &mut Context<Self>) {
        match e {
            DockEvent::Resized(h) => {
                self.dock_height = h;
                for d in self.tabs.iter().filter_map(|t| t.dock.clone()) {
                    d.update(cx, |d, cx| {
                        if d.height() != h {
                            d.set_height(h, cx);
                        }
                    });
                }
            }
            DockEvent::AgentChosen(a) => self.dock_agent = a,
            DockEvent::Opened(_) | DockEvent::PromptAvailabilityChanged => {}
        }
        cx.notify();
    }

    /// Closing tab `i` was asked (its close control): held → nothing, an
    /// assistant connected → the warning, else closed (INVARIANT 6).
    pub fn ask_close(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(t) = self.tabs.get(i) else { return };
        let held = t.jobs.holding();
        let key = t.source.data_dir.display().to_string();
        let word = self.assistant_word(i);
        match lifecycle::tab_close(held.as_deref(), &key, &t.title(), word.as_deref()) {
            TabClose::Held => {}
            TabClose::Warn(d) => {
                self.dialog = d;
                cx.notify();
            }
            TabClose::Go => self.close(i, cx),
        }
    }

    /// Close tab `i`: its loader lets go of the books, its jobs (its
    /// dock's agent among them) are told to stop, and the company is
    /// closed in the server. A tab whose jobs change the books is not
    /// closed.
    pub fn close(&mut self, i: usize, cx: &mut Context<Self>) {
        if i >= self.tabs.len() || self.tabs[i].jobs.holding().is_some() {
            return;
        }
        let tab = self.tabs.remove(i);
        // As it was left, for when it is opened again.
        tab.company.keep(&tab.nav, &tab.pages, &mut self.kept);
        if let Some(id) = crate::owner::book_id_of_dir(&tab.source.data_dir) {
            self.serving.close(&id);
        }
        tab.jobs.stop();
        self.closed_jobs.push(tab.jobs.watch());
        drop(tab);
        if self.active >= self.tabs.len() {
            self.active = self.tabs.len().saturating_sub(1);
        } else if i < self.active {
            self.active -= 1;
        }
        self.save(cx);
        cx.notify();
    }

    /// The dialog up (tests).
    pub fn dialog(&self) -> &Dialog {
        &self.dialog
    }

    /// The jobs that hold the window: (company, what).
    pub fn holding(&self) -> Vec<(String, String)> {
        self.tabs
            .iter()
            .filter_map(|t| Some((t.title(), t.jobs.holding()?)))
            .collect()
    }

    /// The window was asked to close (INVARIANT 6): whether it may go now.
    /// Otherwise a dialog is up, watched until it can go.
    pub fn request_window_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let held = self.holding();
        let assistants: Vec<(String, String)> = (0..self.tabs.len())
            .filter_map(|i| Some((self.tabs[i].title(), self.assistant_word(i)?)))
            .collect();
        let server = lifecycle::Server {
            on: self.serving.is_on(),
            closed: self.serving.is_closed(),
            closing: self.serving.is_closing(),
        };
        let report = self.serving.close_report();
        let decided =
            lifecycle::window_close(&held, &assistants, self.assistants_ok, server, &report);
        cx.notify();
        match decided {
            WindowClose::Go => {
                self.dialog = Dialog::Off;
                self.shut_down(cx);
                true
            }
            WindowClose::Hold(d) => {
                self.dialog = d;
                self.watch_dialog(window, cx);
                false
            }
            WindowClose::StopServer => {
                self.save(cx);
                self.serving.begin_stop();
                self.dialog = Dialog::Closing;
                self.watch_dialog(window, cx);
                false
            }
        }
    }

    /// The window is going: what is kept is written, and every tab's
    /// jobs are told to stop; their docks go with the tabs.
    fn shut_down(&mut self, cx: &gpui::App) {
        self.save(cx);
        self.shut = true;
        for t in self.tabs.drain(..) {
            t.jobs.stop();
            self.closed_jobs.push(t.jobs.watch());
        }
    }

    /// While a dialog that ends by itself is up (a held job, the server's
    /// close), look again now and then.
    fn watch_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self._dialog_watch.is_some() {
            return;
        }
        let timer = cx.background_executor().clone();
        self._dialog_watch = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                timer.timer(std::time::Duration::from_millis(100)).await;
                let go_on = this.update_in(cx, |app, window, cx| app.look_again(window, cx));
                if !matches!(go_on, Ok(true)) {
                    break;
                }
            }
        }));
    }

    /// One look at a dialog that ends by itself: whether to look again.
    fn look_again(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let keep = match &self.dialog {
            // The job ended: the dialog goes, the window stays.
            Dialog::Held(_) if self.holding().is_empty() => {
                self.dialog = Dialog::Off;
                false
            }
            Dialog::Held(_) => true,
            Dialog::Closing if self.serving.is_closed() => {
                let report = self.serving.close_report();
                if report.is_empty() {
                    self.dialog = Dialog::Off;
                    self.shut_down(cx);
                    window.remove_window();
                } else {
                    self.dialog = Dialog::Report(report);
                }
                false
            }
            Dialog::Closing => true,
            _ => false,
        };
        if !keep {
            self._dialog_watch = None;
        }
        cx.notify();
        keep
    }

    /// A dialog's button.
    pub fn answer(&mut self, close: bool, window: &mut Window, cx: &mut Context<Self>) {
        match std::mem::replace(&mut self.dialog, Dialog::Off) {
            Dialog::WarnTab(key, ..) if close => {
                if let Some(i) = self
                    .tabs
                    .iter()
                    .position(|t| t.source.data_dir.display().to_string() == key)
                {
                    self.close(i, cx);
                }
            }
            Dialog::WarnWindow(_) if close => {
                self.assistants_ok = true;
                if self.request_window_close(window, cx) {
                    window.remove_window();
                }
            }
            Dialog::Report(_) => {
                self.serving.acknowledge_close();
                self.shut_down(cx);
                window.remove_window();
            }
            d @ Dialog::Closing => self.dialog = d,
            _ => {}
        }
        cx.notify();
    }

    /// Write what is kept (INVARIANT 7, 9): the scheme and its filter,
    /// each open company's page and report, the dock as the front tab has
    /// it, the docks' height, and, after a plain start, the open companies
    /// and the one in front.
    pub fn save(&mut self, cx: &gpui::App) {
        if self.shut {
            return;
        }
        let kept = &mut self.kept;
        self.navui.schemes.keep(&mut |k, v| kept.set(k, v));
        for t in &self.tabs {
            t.company.keep(&t.nav, &t.pages, kept);
        }
        if let Some(d) = self.tab().and_then(|t| t.dock.as_ref()) {
            let open = d.read(cx).is_open();
            self.kept.set("dock_open", open.to_string());
        }
        self.kept
            .set(DOCK_HEIGHT_KEY, format!("{}", self.dock_height));
        self.kept
            .set("dock_agent", self.dock_agent.key().to_string());
        if let Some((w, h)) = self.window_size {
            preferences::keep_window_size(size(px(w), px(h)), &mut self.kept);
        }
        if let Some(root) = self.root.clone()
            && let Ok(r) = ledger_store::root::Root::find(Some(&root))
        {
            for (id, name) in &self.names {
                if let Ok(book) = ledger_store::root::BookId::parse(id) {
                    self.kept.set(
                        &crate::app::company_key(&r.book_dir(&book), "name"),
                        name.clone(),
                    );
                }
            }
        }
        if self.writes_open_list
            && let Some(root) = self.root.clone()
        {
            let ids: Vec<String> = self
                .tabs
                .iter()
                .filter_map(|t| crate::owner::book_id_of_dir(&t.source.data_dir))
                .collect();
            self.kept.set(&crate::app::open_key(&root), ids.join(","));
            if let Some(id) = self
                .tab()
                .and_then(|t| crate::owner::book_id_of_dir(&t.source.data_dir))
            {
                self.kept.set(&crate::app::active_key(&root), id);
            }
        }
        if let Err(e) = self.kept.save() {
            eprintln!("wanderbooks: the preferences could not be written: {e}");
        }
    }

    /// The preferences as they stand (tests).
    pub fn kept(&self) -> &Kept {
        &self.kept
    }

    /// The docks' height (tests).
    pub fn dock_height(&self) -> f32 {
        self.dock_height
    }

    /// Whether the company in `data_dir` is a practice company: this app
    /// made it as one and recorded that (crate::practice INVARIANT 1).
    pub fn is_practice(&self, data_dir: &std::path::Path) -> bool {
        self.kept
            .get(&crate::practice::mark_key(data_dir))
            .as_deref()
            == Some(crate::practice::MARK)
    }

    /// Record the practice company the first-run page made, the moment it
    /// exists, so that a close before it is opened loses nothing.
    fn mark_practice_made(&mut self) {
        let Some(w) = self.welcome.as_ref() else {
            return;
        };
        let Some(id) = w.practice.clone().filter(|id| w.state.books.contains(id)) else {
            return;
        };
        let Ok(dir) = crate::book_in_root(w.root.as_deref(), Some(&id)) else {
            return;
        };
        self.mark_practice(&dir);
    }

    /// Record that the company in `data_dir` is a practice company: only
    /// for one this app made as one (crate::practice INVARIANT 1).
    pub fn mark_practice(&mut self, data_dir: &std::path::Path) {
        self.kept.set(
            &crate::practice::mark_key(data_dir),
            crate::practice::MARK.into(),
        );
        if let Err(e) = self.kept.save() {
            eprintln!("wanderbooks: the preferences could not be written: {e}");
        }
    }

    /// Take every tab's loader updates (INVARIANT 1), the Books menu's
    /// jobs' answers and the first run's.
    pub fn pump(&mut self, cx: &mut Context<Self>) {
        let mut any = false;
        let owner = self.owner.clone();
        if let Some(w) = self.welcome.as_mut() {
            any |= w.poll(owner.as_ref());
        }
        self.mark_practice_made();
        for t in &mut self.tabs {
            any |= t.pump();
            if let Some(b) = &t.books
                && let Some(id) = crate::owner::book_id_of_dir(&t.source.data_dir)
            {
                let name = b.company_name().to_string();
                if self.names.get(&id) != Some(&name) {
                    self.names.insert(id, name);
                }
            }
        }
        any |= self.pump_assist();
        if matches!(self.dialog, Dialog::Held(_)) && self.holding().is_empty() {
            self.dialog = Dialog::Off;
            self._dialog_watch = None;
            any = true;
        }
        self.first_connect(cx);
        if any {
            cx.notify();
        }
    }

    /// The first time a company is open and no assistant has ever been
    /// connected, the Connect page opens by itself, once (WB-app-6).
    pub(super) fn first_connect(&mut self, cx: &mut Context<Self>) {
        if self.first_connect_done() || self.shut {
            return;
        }
        let front = self.tab().map(|_| self.status_of(self.active));
        let roster = self.assist.connections.roster();
        if let Some(open) = crate::app::first_connect_due(roster.as_ref(), front.as_ref()) {
            self.kept.set(crate::app::FIRST_CONNECT_KEY, "1".into());
            if let Err(e) = self.kept.save() {
                eprintln!("wanderbooks: the preferences could not be written: {e}");
            }
            if open {
                self.go(Route::Connect, cx);
            }
        }
    }

    /// A first connection was offered or an existing assistant was found.
    pub fn first_connect_done(&self) -> bool {
        self.kept.get(crate::app::FIRST_CONNECT_KEY).is_some()
    }

    /// The owner the viewer was given, if any.
    pub fn owner(&self) -> Option<Arc<dyn Owner>> {
        self.owner.clone()
    }

    /// The wake the window's jobs end with.
    pub fn waker(&self) -> Wake {
        self.wake.clone()
    }

    /// The palette in force.
    pub fn palette(&self) -> Palette {
        self.navui.palette(self.mode)
    }

    /// The first-run page's state, while it is up.
    pub fn welcome(&self) -> Option<&super::welcome::WelcomeUi> {
        self.welcome.as_ref()
    }

    pub fn welcome_mut(&mut self) -> Option<&mut super::welcome::WelcomeUi> {
        self.welcome.as_mut()
    }

    /// The popover open (ui/menu.rs).
    pub fn menu_open(&self) -> &super::menu::Open {
        &self.menu
    }

    /// Open `which`, or close it when it is the one open.
    pub fn toggle_menu(&mut self, which: super::menu::Open, cx: &mut Context<Self>) {
        let same = std::mem::discriminant(&self.menu) == std::mem::discriminant(&which);
        self.navui.schemes.close();
        self.navui.status_menu = false;
        self.menu = if same { super::menu::Open::None } else { which };
        cx.notify();
    }

    pub fn close_menus(&mut self) {
        self.menu = super::menu::Open::None;
        self.navui.status_menu = false;
    }

    pub fn close_menus_notify(&mut self, cx: &mut Context<Self>) {
        self.close_menus();
        cx.notify();
    }

    /// Make the export `job` of the front tab's books (crate::menu), as
    /// one of its jobs.
    pub fn export(&mut self, job: crate::menu::Job, cx: &mut Context<Self>) {
        self.close_menus();
        let wake = self.wake.clone();
        let Some(t) = self.tab_mut() else { return };
        let Some(books) = t.books.clone() else { return };
        if t.owner.exporting() {
            return;
        }
        let jobs = t.jobs.spawner();
        t.owner.start_export(
            &jobs,
            wake,
            job.label(),
            Box::new(move |stop| job.run_until(&books, stop)),
        );
        cx.notify();
    }

    /// The data root's companies not open (the "+" list).
    pub fn companies_not_open(&self) -> Vec<String> {
        let open: Vec<String> = self
            .tabs
            .iter()
            .filter_map(|t| crate::owner::book_id_of_dir(&t.source.data_dir))
            .collect();
        self.root
            .as_deref()
            .map(super::menu::list_books)
            .unwrap_or_default()
            .into_iter()
            .filter(|id| !open.contains(id))
            .collect()
    }

    /// Open the data root's company `id` in a tab (the "+").
    pub fn open_company(&mut self, id: &str, cx: &mut Context<Self>) {
        self.close_menus();
        let Some(root) = self.root.clone() else {
            return;
        };
        let (Ok(book), Ok(r)) = (
            ledger_store::root::BookId::parse(id),
            ledger_store::root::Root::find(Some(&root)),
        ) else {
            return;
        };
        let today = self.tab().and_then(|t| t.source.today);
        self.open(
            Source {
                data_dir: r.book_dir(&book),
                today,
            },
            cx,
        );
        self.save(cx);
    }

    /// Open the books `id` the first run made (crate::app open_first_books):
    /// the server starts with them, if the program runs one.
    pub fn open_first_books(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(w) = self.welcome.as_ref() else {
            return;
        };
        let (root, today) = (w.root.clone(), w.today);
        match crate::book_in_root(root.as_deref(), Some(id)) {
            Ok(data_dir) => {
                if !self.serving.is_on() {
                    self.serving =
                        crate::serving::Serving::start(self.owner.clone(), vec![id.to_string()]);
                    self.start_polling(cx);
                }
                if let Ok(r) = ledger_store::root::Root::find(root.as_deref()) {
                    self.root = Some(r.path().to_path_buf());
                    self.writes_open_list = true;
                    self.remember_names_from_kept();
                }
                self.open(Source { data_dir, today }, cx);
                self.welcome = None;
                self.save(cx);
            }
            Err(why) => {
                if let Some(w) = self.welcome.as_mut() {
                    w.said = Some(Err(why));
                }
            }
        }
        cx.notify();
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
            self.navui.status_menu = false;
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
            t.go(r);
            cx.notify();
        }
    }

    /// Whether any modal or overlay is up over the active view.
    pub fn has_modal(&self) -> bool {
        !matches!(self.dialog, Dialog::Off)
            || self
                .tab()
                .is_some_and(|t| !matches!(t.owner.dialog, super::owner_dialogs::OwnerDialog::None))
            || self.web_prompt_visible()
            || self.navui.status_menu
            || !matches!(self.menu, super::menu::Open::None)
            || self.navui.palette.is_some()
            || self.navui.schemes.is_open()
    }

    /// Whether the web-assistant prompt modal is currently shown over the page.
    pub(super) fn web_prompt_visible(&self) -> bool {
        self.tab().is_some_and(|t| {
            t.nav.current != Route::Connect && !self.status_of(self.active).web_pending.is_empty()
        })
    }

    /// Handle the mouse's Back button: dismiss or block the topmost
    /// modal/overlay before ever navigating the tab behind it.
    fn mouse_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.dialog {
            Dialog::Off => {}
            Dialog::WarnTab(..) | Dialog::WarnWindow(_) | Dialog::Held(_) => {
                self.answer(false, window, cx);
                return;
            }
            Dialog::Closing | Dialog::Report(_) => return,
        }
        if self
            .tab()
            .is_some_and(|t| !matches!(t.owner.dialog, super::owner_dialogs::OwnerDialog::None))
        {
            super::owner_dialogs::press(self, super::owner_dialogs::Press::Cancel, cx);
            return;
        }
        if self.web_prompt_visible() {
            return;
        }
        if self.navui.status_menu || !matches!(self.menu, super::menu::Open::None) {
            self.close_menus_notify(cx);
            return;
        }
        if self.navui.palette.is_some() {
            super::palette::close(self, window, cx);
            return;
        }
        if self.navui.schemes.is_open() {
            self.navui.schemes.close();
            cx.notify();
            return;
        }
        self.back(cx);
    }

    pub fn back(&mut self, cx: &mut Context<Self>) {
        if self.has_modal() {
            return;
        }
        if let Some(t) = self.tab_mut()
            && t.nav.can_back()
        {
            let y = t.nav.back_from(t.scroll.offset().y.into());
            t.scroll.set_offset(gpui::point(px(0.), px(y)));
            cx.notify();
        }
    }

    pub fn forward(&mut self, cx: &mut Context<Self>) {
        if self.has_modal() {
            return;
        }
        if let Some(t) = self.tab_mut()
            && t.nav.can_forward()
        {
            let y = t.nav.forward_from(t.scroll.offset().y.into());
            t.scroll.set_offset(gpui::point(px(0.), px(y)));
            cx.notify();
        }
    }

    /// Reload the front tab's books (INVARIANT 4).
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let wake = self.wake.clone();
        if let Some(t) = self.tab_mut()
            && t.can_reload()
        {
            t.reload(wake);
            cx.notify();
        }
    }

    /// The navigation's state (ui/navigation.rs).
    pub fn nav_ui(&self) -> &super::navigation::NavUi {
        &self.navui
    }

    pub fn nav_ui_mut(&mut self) -> &mut super::navigation::NavUi {
        &mut self.navui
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
        let colors = dock_colors(mode);
        for d in self.tabs.iter().filter_map(|t| t.dock.clone()) {
            d.update(cx, |d, cx| d.set_colors(colors, cx));
        }
        cx.notify();
    }

    /// The window's title: the front company's, then the app's.
    pub fn window_title(&self) -> String {
        match self.tab() {
            Some(t) => format!("{} — Wanderbooks", t.title()),
            None => "Wanderbooks".into(),
        }
    }

    fn on_key(&mut self, ev: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        // The agent's keys are the agent's (dock INVARIANT 3).
        if self
            .tab()
            .and_then(|t| t.dock.as_ref())
            .is_some_and(|d| d.read(cx).has_keyboard(w))
        {
            return;
        }
        let k = &ev.keystroke;
        let m = k.modifiers;
        match k.key.as_str() {
            "escape" => {
                if self.navui.schemes.is_open() {
                    self.navui.schemes.close();
                    cx.notify();
                } else if self.navui.status_menu || !matches!(self.menu, super::menu::Open::None) {
                    self.close_menus_notify(cx);
                }
            }
            "left" if m.alt => self.back(cx),
            "right" if m.alt => self.forward(cx),
            "[" if m.platform => self.back(cx),
            "]" if m.platform => self.forward(cx),
            "r" if m.control || m.platform => self.reload(cx),
            "k" if m.control || m.platform => super::palette::open(self, w, cx),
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

    fn tab_bar(&self, p: &Palette, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let reveal_key = (self.active, self.tabs.len());
        if self.tab_revealed.get() != reveal_key {
            self.tab_revealed.set(reveal_key);
            if !self.tabs.is_empty() {
                self.tab_scroll.scroll_to_item(self.active);
            }
        }
        let vw = f32::from(window.viewport_size().width);
        let avail_w = vw - 16.0 - if self.root.is_some() { 32.0 } else { 0.0 };
        let total_tabs_w: f32 = self
            .tabs
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let title = t.title();
                let run = gpui::TextRun {
                    len: title.len(),
                    font: ui_font(FontWeight::SEMIBOLD),
                    color: p.text,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let tw = f32::from(
                    window
                        .text_system()
                        .layout_line(title, px(12.5), &[run], None)
                        .width,
                )
                .ceil();
                let s = self.status_of(i);
                let mark_w = if s.serves && s.link != crate::connections::Link::Unknown {
                    20.0
                } else {
                    0.0
                };
                (20.0 + mark_w + tw + 6.0 + 28.0 + 4.0).clamp(110.0, 240.0)
            })
            .fold(0.0_f32, |acc, w| acc + w)
            + self.tabs.len().saturating_sub(1) as f32 * 4.0;
        let max_x = self.tab_scroll.max_offset().x;
        let off_x = self.tab_scroll.offset().x;
        let overflows = total_tabs_w > avail_w + 0.5 || max_x > px(0.5);
        let can_prev = overflows && off_x < px(-0.5);
        let can_next = overflows && (max_x <= px(0.5) || off_x > -max_x + px(0.5));
        let step_btn =
            |id: &'static str, glyph: &'static str, label: &'static str, dir: f32, on: bool| {
                let hover = p.hover;
                div()
                    .id(id)
                    .debug_selector(move || id.to_string())
                    .role(Role::Button)
                    .aria_label(label)
                    .w(px(22.0))
                    .h(px(26.0))
                    .mb(px(2.0))
                    .flex_shrink_0()
                    .rounded(px(6.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(on, |d| {
                        d.cursor_pointer()
                            .hover(move |s| s.bg(hover))
                            .tooltip(super::navigation::text_tooltip(label, *p))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                let w = f32::from(this.tab_scroll.bounds().size.width) * 0.6;
                                let step = w.max(120.0);
                                let max = this.tab_scroll.max_offset().x;
                                let x = (this.tab_scroll.offset().x + px(dir * step))
                                    .max(-max)
                                    .min(px(0.0));
                                this.tab_scroll.set_offset(point(x, px(0.0)));
                                cx.notify();
                            }))
                    })
                    .child(kit::icon(glyph, 13.0, if on { p.muted } else { p.faint }))
            };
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
            .when(overflows, |d| {
                d.child(step_btn(
                    "tab-prev",
                    icon::CARET_LEFT,
                    "Earlier tabs",
                    1.0,
                    can_prev,
                ))
            })
            .child(
                div()
                    .id("tab-strip")
                    .track_scroll(&self.tab_scroll)
                    .flex_shrink(1.0)
                    .min_w(px(0.0))
                    .overflow_x_scroll()
                    .flex()
                    .flex_row()
                    .items_end()
                    .gap(px(4.0))
                    .children(self.tabs.iter().enumerate().map(|(i, t)| {
                        let on = i == self.active;
                        let title: SharedString = t.title().into();
                        let held = t.jobs.holding();
                        let hover = p.hover;
                        let company = t.company_name();
                        let (name, short) = crate::company::book_names(&company, t.short_name());
                        let mut detail = title.to_string();
                        let status = self.status_of(i);
                        if status.serves && status.link != crate::connections::Link::Unknown {
                            detail.push('\n');
                            detail.push_str(&status.hover());
                        }
                        let close_tip = held.clone().unwrap_or_else(|| format!("Close {title}"));
                        let close_btn = match held {
                            None => kit::icon_button(
                                format!("tab-close-{i}"),
                                icon::X,
                                format!("Close {title}"),
                                true,
                                p,
                                cx.listener(move |this, _, _, cx| {
                                    // The tab under it must not take the click.
                                    cx.stop_propagation();
                                    this.ask_close(i, cx)
                                }),
                            )
                            .tooltip(super::navigation::text_tooltip(close_tip, *p)),
                            Some(why) => div()
                                .id(SharedString::from(format!("tab-close-{i}")))
                                .debug_selector(move || format!("tab-close-{i}"))
                                .role(Role::Button)
                                .aria_label(format!("Close {title}: {why}"))
                                .aria_description(why.clone())
                                .on_click(|_, _, cx| cx.stop_propagation())
                                .w(px(28.0))
                                .h(px(28.0))
                                .flex_shrink_0()
                                .rounded(px(6.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(kit::icon(icon::X, 16.0, p.faint))
                                .tooltip(super::navigation::text_tooltip(why, *p)),
                        };
                        div()
                            .id(("tab", i))
                            .debug_selector(move || format!("tab-{i}"))
                            .role(Role::Tab)
                            .aria_label(title.clone())
                            .aria_selected(on)
                            .relative()
                            .h(px(30.0))
                            .min_w(px(110.0))
                            .max_w(px(240.0))
                            .flex_shrink_0()
                            .px(px(10.0))
                            .rounded_t(px(8.0))
                            .overflow_hidden()
                            .when(on, |d| {
                                d.bg(p.bg).border_1().border_b_0().border_color(p.border)
                            })
                            .when(!on, |d| d.hover(move |s| s.bg(hover)))
                            .cursor_pointer()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .tooltip(super::navigation::text_tooltip(detail, *p))
                            .on_click(cx.listener(move |this, _, _, cx| this.activate(i, cx)))
                            .on_aux_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.ask_close(i, cx);
                            }))
                            .when(on, |d| {
                                d.child(
                                    div()
                                        .absolute()
                                        .top_0()
                                        .left_0()
                                        .right_0()
                                        .h(px(2.5))
                                        .bg(p.accent),
                                )
                            })
                            .children(self.tab_mark(i, p))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .flex()
                                    .items_center()
                                    .text_size(px(12.5))
                                    .font_weight(if on {
                                        FontWeight::SEMIBOLD
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(if on { p.text } else { p.muted })
                                    .whitespace_nowrap()
                                    .child(
                                        div()
                                            .min_w(px(0.0))
                                            .truncate()
                                            .when(short.is_none(), |d| d.text_ellipsis_middle())
                                            .child(name.to_owned()),
                                    )
                                    .when_some(short, |row, id| {
                                        row.child(
                                            div()
                                                .flex_shrink_0()
                                                .max_w(px(124.0))
                                                .overflow_hidden()
                                                .text_ellipsis_middle()
                                                .child(format!(" · {id}")),
                                        )
                                    }),
                            )
                            .child(close_btn)
                    })),
            )
            .when(overflows, |d| {
                d.child(step_btn(
                    "tab-next",
                    icon::CARET_RIGHT,
                    "Later tabs",
                    -1.0,
                    can_next,
                ))
            })
            .when(self.root.is_some(), |d| {
                d.child(super::menu::plus(self, p, cx))
            })
            .into_any_element()
    }

    fn body(&mut self, p: &Palette, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let notices = if self.welcome.is_some() {
            Vec::new()
        } else {
            super::owner_dialogs::notices(self, p, cx)
        };
        let page = self.page(p, width, cx);
        if notices.is_empty() {
            return page;
        }
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .children(notices)
            .child(page)
            .into_any_element()
    }

    fn page(&self, p: &Palette, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let narrow = width < 560.0;
        if let Some(welcome) = &self.welcome {
            return super::welcome::page(welcome, p, cx);
        }
        let Some(t) = self.tab() else {
            let sub = if self.root.is_some() {
                "Open a company with the + at the top of the window."
            } else {
                ""
            };
            return kit::empty(icon::BUILDINGS, "No company is open", sub, p).into_any_element();
        };
        if let Some(b) = t.books.clone() {
            let route = t.nav.current.clone();
            let status = self.status_of(self.active);
            let book = crate::owner::book_id_of_dir(&t.source.data_dir);
            let banner = t.error.clone().map(|e| error_card(&e, true, p, cx));
            let pc = PageCx {
                books: &b,
                p: *p,
                width,
                narrow,
                route: &route,
                state: &t.pages,
                status: &status,
                owner: self.owner.as_ref(),
                book: book.as_deref(),
                dock_active: t
                    .dock
                    .as_ref()
                    .is_some_and(|d| d.read(cx).accepts_prompts_for(book.as_deref())),
                practice: self.is_practice(&t.source.data_dir),
            };
            let pg = page::render(&pc, cx);
            let ask = self.ask_header(&pc, cx);
            return div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(16.0))
                .children(banner)
                .children(ask)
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

impl WbApp {
    /// The dialog up, over the window (lifecycle.rs): its words are the
    /// egui viewer's.
    fn dialog_view(&self, p: &Palette, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (heading, lines, buttons): (String, Vec<String>, Buttons) =
            match &self.dialog {
                Dialog::Off => return None,
                Dialog::Held(held) => (
                    "The books are being changed".into(),
                    std::iter::once(
                        "The window stays open until this is done, so that nothing is cut off half way:"
                            .to_string(),
                    )
                    .chain(held.iter().map(|(c, w)| format!("{c}: {w}")))
                    .collect(),
                    vec![("dialog-wait", "Wait for it to finish", false)],
                ),
                Dialog::WarnTab(_, company, word) => (
                    format!("Close {company}?"),
                    vec![
                        format!("{word}."),
                        "Closing the company ends the connection: the assistant can no longer reach these books until you open the company again. What it is in the middle of finishes first.".into(),
                    ],
                    vec![
                        ("dialog-close", "Close the company", true),
                        ("dialog-keep", "Keep it open", false),
                    ],
                ),
                Dialog::WarnWindow(who) => (
                    "Assistants are connected".into(),
                    who.iter()
                        .map(|(c, w)| format!("{c}: {w}"))
                        .chain(std::iter::once(
                            "Closing Wanderbooks ends their connection. What an assistant is in the middle of finishes first, and nothing is cut off half way. They can carry on once Wanderbooks is open again.".to_string(),
                        ))
                        .collect(),
                    vec![
                        ("dialog-close", "Close Wanderbooks", true),
                        ("dialog-keep", "Keep it open", false),
                    ],
                ),
                Dialog::Closing => (
                    "Closing your books".into(),
                    vec!["Finishing what is running and making each company's last backup. This can take a minute; the window closes by itself.".into()],
                    vec![],
                ),
                Dialog::Report(report) => (
                    "Your books did not close cleanly".into(),
                    report.clone(),
                    vec![("dialog-close", "Close anyway", true)],
                ),
            };
        let row =
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(px(8.0))
                .children(buttons.into_iter().map(|(id, label, close)| {
                    kit::button(
                        id,
                        label,
                        if close { Tone::Accent } else { Tone::Plain },
                        p,
                        cx.listener(move |this, _, window, cx| this.answer(close, window, cx)),
                    )
                }));
        Some(
            div()
                .id("dialog-scrim")
                .debug_selector(|| "dialog-scrim".to_string())
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .bg(gpui::black().opacity(0.35))
                .flex()
                .items_center()
                .justify_center()
                .p(px(16.0))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    kit::card(p)
                        .id("dialog")
                        .debug_selector(|| "dialog".to_string())
                        .role(Role::AlertDialog)
                        .aria_label(heading.clone())
                        .max_w(px(480.0))
                        .max_h_full()
                        .overflow_y_scroll()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(heading),
                        )
                        .children(
                            lines
                                .into_iter()
                                .map(|l| div().text_size(px(13.5)).text_color(p.muted).child(l)),
                        )
                        .child(row),
                )
                .into_any_element(),
        )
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

/// What a start opens (INVARIANT 7).
struct StartPlan {
    sources: Vec<Source>,
    front: usize,
    root: Option<PathBuf>,
    writes: bool,
}

/// A start named a company: it alone, and the open list is not written.
/// Else the companies kept open for the root, in order, skipping one gone
/// or listed twice, the one in front as kept; none left: the fallback.
fn start_plan(start: crate::app::Start, kept: &Kept) -> StartPlan {
    match start {
        crate::app::Start::Only(s) => StartPlan {
            root: ledger_store::root::root_of_book_dir(&s.data_dir).map(PathBuf::from),
            sources: vec![s],
            front: 0,
            writes: false,
        },
        crate::app::Start::Restore { root, fallback } => {
            let r = ledger_store::root::Root::find(Some(&root)).ok();
            let there: Vec<String> = r
                .as_ref()
                .and_then(|r| r.list_books().ok())
                .map(|ids| ids.iter().map(|i| i.as_str().to_string()).collect())
                .unwrap_or_default();
            let mut ids: Vec<String> = Vec::new();
            let mut sources = Vec::new();
            for id in kept
                .get(&crate::app::open_key(&root))
                .unwrap_or_default()
                .split(',')
            {
                if !there.iter().any(|t| t == id) || ids.iter().any(|o| o == id) {
                    continue;
                }
                let (Some(r), Ok(book)) = (&r, ledger_store::root::BookId::parse(id)) else {
                    continue;
                };
                sources.push(Source {
                    data_dir: r.book_dir(&book),
                    today: fallback.today,
                });
                ids.push(id.to_string());
            }
            let front = kept
                .get(&crate::app::active_key(&root))
                .and_then(|f| ids.iter().position(|id| *id == f))
                .unwrap_or(0);
            if sources.is_empty() {
                sources.push(fallback);
            }
            StartPlan {
                sources,
                front,
                root: Some(root),
                writes: true,
            }
        }
    }
}

/// The dock's colors in `mode` (the egui dock's palette names).
pub fn dock_colors(mode: Mode) -> DockColors {
    let p = mode.palette();
    DockColors {
        surface: p.surface,
        border: p.border,
        text: p.text,
        muted: p.muted,
        faint: p.faint,
        accent: p.accent,
        warning: p.warning,
        selected: p.selected,
        dark: mode == Mode::Dark,
    }
}

/// Ask `view` before its window closes (INVARIANT 6): the live window and
/// tests register it the same way.
pub fn guard_close(view: &Entity<WbApp>, window: &mut Window, cx: &mut gpui::App) {
    let view = view.downgrade();
    window.on_window_should_close(cx, move |window, cx| {
        view.update(cx, |app, cx| app.request_window_close(window, cx))
            .unwrap_or(true)
    });
}

impl Focusable for WbApp {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Drop for WbApp {
    /// Loaders and docks first (they let go of the books and hang up on
    /// their agents), then every tab's threads are waited for, bounded by
    /// the agent's grace and a little more, so no agent outlives the
    /// window; the server closes with `serving` (serving.rs Drop).
    fn drop(&mut self) {
        for t in self.tabs.drain(..) {
            t.jobs.stop();
            self.closed_jobs.push(t.jobs.watch());
        }
        let limit = crate::dock::AGENT_GRACE + std::time::Duration::from_secs(3);
        for w in &self.closed_jobs {
            w.wait_ended(limit);
        }
    }
}

impl Render for WbApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.navui.palette(self.mode);
        let vw = f32::from(window.viewport_size().width);
        let compact = vw < COMPACT_BELOW;
        let side = if compact { RAIL_W } else { SIDEBAR_W };
        let content = vw - side;
        let pad = if content < 560.0 { 16.0 } else { 32.0 };
        let width = (content - 2.0 * pad).max(200.0);
        let title = self.window_title();
        window.set_window_title(&title);
        super::connect::prepare(self);
        let prompt = self.web_prompt(&p, cx);
        super::owner_dialogs::tick(self, cx);
        super::owner_dialogs::settle_backups(self, cx);
        let body = self.body(&p, width, cx);
        let dialog = self.dialog_view(&p, cx);
        let owner_dialog = super::owner_dialogs::dialog(self, &p, cx);
        let mut overlays = super::navigation::overlays(self, &p, window, cx);
        overlays.extend(super::menu::overlay(self, &p, window, cx));
        let height = f32::from(window.viewport_size().height);
        let server = self.server_notice_bar(&p, height, cx);
        let tabs = if self.has_tab_bar() {
            Some(self.tab_bar(&p, window, cx))
        } else {
            None
        };
        div()
            .id("app-root")
            .debug_selector(|| "app-root".to_string())
            .role(Role::Application)
            .aria_label("Wanderbooks")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| window.focus(&this.focus, cx)),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|this, _, window, cx| this.mouse_back(window, cx)),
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
            .relative()
            .children(tabs)
            .children(server)
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .flex()
                    .flex_row()
                    .child(super::navigation::sidebar(self, &p, compact, window, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .h_full()
                            .flex()
                            .flex_col()
                            .child(super::navigation::topbar(self, &p, content, cx))
                            .child(
                                div()
                                    .id("page-scroll")
                                    .debug_selector(|| "page-scroll".to_string())
                                    .role(Role::Main)
                                    .aria_label("Page")
                                    .when_some(self.tab(), |el, tab| el.track_scroll(&tab.scroll))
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
                            )
                            .children(self.tab().and_then(|t| t.dock.clone())),
                    ),
            )
            .children(overlays)
            .children(prompt)
            .children(owner_dialog)
            .children(dialog)
    }
}
