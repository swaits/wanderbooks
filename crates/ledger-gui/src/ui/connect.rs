//! Assistants in the GPUI viewer: who is connected to each company (asked
//! of the server off the UI thread), the state in the top bar and on each
//! tab, the close warnings, the Connect page, and a web assistant's request
//! to connect, asked over any page. The egui viewer's connect.rs, drawn
//! natively; its words, its rules.
//!
//! ```text
//! GOAL: a person sees, for each company, whether an assistant is connected
//!       and what it did, connects one, ends one's access, and answers a
//!       web assistant that asks to connect; and the window never waits on
//!       the books server to say so.
//! SOURCE: WB-assist-1, WB-assist-3, WB-assist-4, WB-assist-6; crate
//!         connect.rs INVARIANTS 1-7 and connections.rs INVARIANTS 1-5
//!         (the same rules, the egui viewer's).
//! INVARIANTS:
//!   1. Who is connected comes only from the server's answer
//!      (crate::connections): asked at most every POLL on a thread of its
//!      own, by a timer on every path, and asked again at once after a
//!      job that changes who may connect; an answer wakes the window.
//!   2. Nothing approves, revokes or connects but a button the person
//!      pressed: each is a job (held, the window waits for it) that calls
//!      the owner; Revoke and "Get a new address" ask twice.
//!   3. A web assistant's request is shown only over its own company's
//!      tab, the newest MOST_CARDS of them; posting is off unless ticked.
//!   4. No token's text is shown, kept or written: the server sends none;
//!      what an assistant says of itself is shown in quotes, never trusted.
//!   5. Closing a tab or the window warns of the assistants connected, by
//!      the server's answer within WARN_AGE, only while it is up.
//!   6. "Ask your assistant" is offered when this window runs a server.
//!      Insert once into the same company’s ready assistant for review.
//!      Otherwise copy, with a popover until ASKED_FOR or the next click.
//!   7. The Connect page opens by itself once per installation, only when
//!      the server has answered that no assistant was ever connected.
//!   8. What the server work says is shown until dismissed, with "Close
//!      it" while a host holds the books and "Try again" while down.
//! ```

use super::app::WbApp;
use super::kit::{self, Tone};
use super::page::PageCx;
use super::theme::Palette;
use crate::connect::{CHATGPT_NOTE, MOST_CARDS, OTHER_NOTE, Progress, claude_steps, web_progress};
use crate::connections::{Connection, Link, Status, describe, program_name};
use crate::icons as icon;
use crate::jobs::{Hold, Spawner, Wake};
use crate::nav::Route;
use crate::owner::{Agent, Owner, WebConnect, WebRequest, WebStep};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, ClipboardItem, Context, Div, Focusable, FontWeight, Hsla, InteractiveElement,
    IntoElement, ParentElement, Role, SharedString, StatefulInteractiveElement, Styled, anchored,
    deferred, div, px,
};
use std::collections::BTreeSet;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How old an answer may be and still be warned of before a close
/// (crate::app's WARN_AGE: a server slow for a moment does not make an
/// assistant that was connected seem gone).
pub const WARN_AGE: Duration = Duration::from_secs(60);

/// How long the popover after "Ask your assistant" stays.
const ASKED_FOR: Duration = Duration::from_secs(8);

type Outcome = Result<String, String>;
type Work = Box<dyn FnOnce() -> Outcome + Send>;
/// A job asked for: (what, what holds the window, the work).
type Want = (String, String, Work);

/// The window's memory of the server's answers (INVARIANT 1).
#[derive(Default)]
pub struct Assist {
    pub connections: crate::connections::Connections,
    /// "Now", fixed in tests and screenshots.
    pub fixed_now: Option<chrono::DateTime<chrono::Utc>>,
    /// The last answer drawn, to notify only on a change.
    seen: Option<crate::owner::Roster>,
    /// What the server work has said and nobody dismissed (INVARIANT 8).
    notices: Vec<String>,
    /// Starting, down, a host holding the books: to redraw on a change.
    server: (bool, bool, bool),
    /// "Ask your assistant" was just clicked: on which page, the sentence
    /// copied, and which click (INVARIANT 6).
    asked: Option<(Route, String, u64)>,
    clicks: u64,
    pub(super) _poll: Option<gpui::Task<()>>,
}

/// A tab's Connect page memory: the command line (found once), the job
/// under way and its answer, a revoke asked once.
#[derive(Default)]
pub struct State {
    commands: Option<(String, Result<String, String>)>,
    job: Option<(String, Receiver<Outcome>)>,
    done: Option<(String, Outcome)>,
    confirm: Option<String>,
    refresh: bool,
    post_asked: BTreeSet<String>,
    new_address_asked: bool,
    /// Which text was copied last (its selector), to say "Copied".
    copied: Option<String>,
    /// The "do it yourself" lines opened.
    by_hand: BTreeSet<&'static str>,
    extension_folder: Arc<Mutex<Option<String>>>,
}

impl State {
    /// What the last job said, `(what, result)` (tests).
    pub fn said(&self) -> Option<&(String, Outcome)> {
        self.done.as_ref()
    }

    /// Whether a job of this page is running.
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    /// The key whose Revoke was asked once (tests).
    pub fn confirm(&self) -> Option<&str> {
        self.confirm.as_deref()
    }

    /// Take a finished job's answer: whether one came. A job that changes
    /// who may connect asks for the roster again (INVARIANT 1).
    pub fn collect(&mut self) -> bool {
        let Some((what, rx)) = &self.job else {
            return false;
        };
        let Ok(result) = rx.try_recv() else {
            return false;
        };
        if [
            "Revoke",
            "Allow",
            "Don't allow",
            "Posting",
            "Connect",
            "Make the key",
        ]
        .iter()
        .any(|w| what.starts_with(w))
        {
            self.refresh = true;
        }
        self.done = Some((what.clone(), result));
        self.job = None;
        true
    }

    /// Whether the roster is to be asked again now (taken once).
    pub fn take_refresh(&mut self) -> bool {
        std::mem::take(&mut self.refresh)
    }

    fn start(&mut self, jobs: &Spawner, wake: Wake, (what, keep, work): Want) {
        let (tx, rx) = channel();
        let started = jobs.spawn(
            &what,
            Hold::Keep(format!("{keep}: wait for it to finish")),
            move |_| {
                let _ = tx.send(work());
                wake();
            },
        );
        if started {
            self.job = Some((what, rx));
            self.done = None;
        } else {
            self.done = Some((what, Err("the system gave no thread for it".into())));
        }
    }
}

// ---- the app's side --------------------------------------------------------

impl WbApp {
    /// "Now", for "10 seconds ago".
    pub fn now(&self) -> chrono::DateTime<chrono::Utc> {
        self.assist.fixed_now.unwrap_or_else(chrono::Utc::now)
    }

    /// Fix "now" (tests and screenshots).
    pub fn set_now(&mut self, now: chrono::DateTime<chrono::Utc>) {
        self.assist.fixed_now = Some(now);
    }

    /// Who is connected, as the window asks the server (tests).
    pub fn connections(&self) -> &crate::connections::Connections {
        &self.assist.connections
    }

    /// What is known of tab `i`'s assistants, believing an answer no older
    /// than `age`.
    pub fn status_within(&self, i: usize, age: Duration) -> Status {
        let Some(t) = self.tabs.get(i) else {
            return Status::off("");
        };
        self.assist.connections.status_within(
            age,
            self.serving.is_on(),
            self.serving.is_down() || self.serving.has_exited(),
            crate::owner::book_id_of_dir(&t.source.data_dir).as_deref(),
            &t.title(),
            self.now(),
        )
    }

    /// What is known of tab `i`'s assistants (WB-assist-1).
    pub fn status_of(&self, i: usize) -> Status {
        self.status_within(i, crate::connections::STALE)
    }

    /// Who is connected to tab `i`, in words, for a close warning; none
    /// when no one is, or the server is not up (INVARIANT 5).
    pub fn assistant_word(&self, i: usize) -> Option<String> {
        if !self.serving.is_up() {
            return None;
        }
        let s = self.status_within(i, WARN_AGE);
        matches!(s.link, Link::Connected | Link::Working).then(|| s.word())
    }

    /// Ask the server who is connected if it is time (`force`: now), and
    /// redraw: how long until the next look (INVARIANT 1).
    pub fn drive_connections(&mut self, force: bool, cx: &mut Context<Self>) -> Duration {
        let mut refresh = force;
        for t in &mut self.tabs {
            refresh |= t.pages.connect.take_refresh();
        }
        if refresh {
            self.assist.connections.forget();
        }
        cx.notify();
        self.collect_notices();
        self.first_connect(cx);
        if !self.serving.is_up() {
            return crate::connections::POLL;
        }
        match self.serving.owner() {
            Some(owner) => self
                .assist
                .connections
                .poll(&owner, refresh, self.wake.clone()),
            None => crate::connections::POLL,
        }
    }

    /// The timer that asks the server on every path (INVARIANT 1): the
    /// live window and tests alike. Only a window that runs a server.
    pub(super) fn start_polling(&mut self, cx: &mut Context<Self>) {
        if !self.serving.is_on() {
            return;
        }
        let timer = cx.background_executor().clone();
        self.assist._poll = Some(cx.spawn(async move |this, cx| {
            loop {
                let Ok(next) = this.update(cx, |app, cx| app.drive_connections(false, cx)) else {
                    break;
                };
                // Look again sooner while the server is still starting.
                timer.timer(next.min(Duration::from_millis(500))).await;
            }
        }));
    }

    /// After a wake: a new answer, or a page's job done (pump).
    pub(super) fn pump_assist(&mut self) -> bool {
        let mut any = false;
        for t in &mut self.tabs {
            any |= t.pages.connect.collect();
        }
        any |= self.collect_notices();
        let now = self.assist.connections.roster();
        if now != self.assist.seen {
            self.assist.seen = now;
            any = true;
        }
        any
    }

    /// Take what the server work has said (INVARIANT 8): whether what the
    /// notices show has changed.
    fn collect_notices(&mut self) -> bool {
        let new = self.serving.take_notices();
        let down = self.serving.is_down();
        let server = (self.serving.is_starting(), down, self.serving.host_blocks());
        let changed = !new.is_empty() || server != self.assist.server;
        self.assist.server = server;
        self.assist.notices.extend(new);
        // A refusal by a host is over once the start is on its way again:
        // its words go, dismissed or not.
        if !down {
            self.assist
                .notices
                .retain(|n| n != crate::serving::HOST_HOLDS);
        }
        changed
    }

    /// What the server work has said that has not been dismissed (tests).
    pub fn server_notices(&self) -> &[String] {
        &self.assist.notices
    }

    /// The server work of the window (tests).
    pub fn serving(&self) -> &crate::serving::Serving {
        &self.serving
    }

    /// The notices from the server work, under the tab bar until dismissed
    /// (INVARIANT 8): the egui viewer's words and buttons.
    pub(super) fn server_notice_bar(
        &self,
        p: &Palette,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let starting = self.serving.is_starting();
        let down = self.serving.is_down();
        let host = self.serving.host_blocks();
        let notices = &self.assist.notices;
        if notices.is_empty() && !starting && !down {
            return None;
        }
        let line = |words: String| {
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(
                    text(words.clone(), 12.5, p.text)
                        .max_w_full()
                        .min_w(px(0.0)),
                )
        };
        let retry = |p: &Palette, cx: &mut Context<Self>, id: String| {
            kit::button(
                id,
                "Try again",
                Tone::Accent,
                p,
                cx.listener(|this, _, _, cx| {
                    this.serving.retry();
                    this.collect_notices();
                    cx.notify();
                }),
            )
        };
        let mut bar = div()
            .id("server-notices")
            .debug_selector(|| "server-notices".to_string())
            .role(Role::Alert)
            .aria_label("Books server")
            .w_full()
            .flex_shrink_0()
            .max_h(px((height * 0.45).max(120.0)))
            .overflow_y_scroll()
            .bg(p.warning_soft)
            .px(px(12.0))
            .py(px(6.0))
            .flex()
            .flex_col()
            .gap(px(6.0));
        if starting {
            let words = "Starting the books server for your assistants: another program may still be finishing with the books.";
            bar = bar.child(
                line(words.to_string())
                    .id("server-starting")
                    .debug_selector(|| "server-starting".to_string())
                    .role(Role::Status)
                    .aria_label(words),
            );
        }
        for (i, words) in notices.iter().enumerate() {
            let mut row = line(words.clone())
                .id(("server-notice", i))
                .debug_selector(move || format!("server-notice-{i}"))
                .role(Role::Status)
                .aria_label(SharedString::from(words.clone()));
            if host {
                row = row.child(kit::button(
                    format!("server-close-host-{i}"),
                    "Close it",
                    Tone::Accent,
                    p,
                    cx.listener(|this, _, _, cx| {
                        this.serving.close_host();
                        this.collect_notices();
                        cx.notify();
                    }),
                ));
            }
            if down {
                row = row.child(retry(p, cx, format!("server-retry-{i}")));
            }
            row = row.child(kit::button(
                format!("server-dismiss-{i}"),
                "Dismiss",
                Tone::Plain,
                p,
                cx.listener(move |this, _, _, cx| {
                    if i < this.assist.notices.len() {
                        this.assist.notices.remove(i);
                    }
                    cx.notify();
                }),
            ));
            bar = bar.child(row);
        }
        if down && notices.is_empty() {
            bar = bar.child(div().flex().child(retry(p, cx, "server-retry".into())));
        }
        Some(bar.into_any_element())
    }

    /// Recheck the tab and the terminal at click time. A mouse release can
    /// still belong to the last drawn frame after a keyboard tab switch.
    pub(super) fn prompt_action(
        pc: &super::page::PageCx<'_>,
        text: String,
        copied: impl Fn(&mut Self, &str, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> kit::OnClick {
        let origin = pc.books.clone();
        let book = pc.book.map(str::to_owned);
        let active = pc.dock_active;
        Box::new(
            cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                let Some(tab) = this.tab() else { return };
                if tab.source.data_dir != origin.data_dir {
                    return;
                }
                // The second mouse-down moved focus back to the button.
                // Restore it without inserting a second copy.
                if event.click_count() > 1 {
                    if active
                        && let Some(dock) = &tab.dock
                        && dock.read(cx).is_open()
                    {
                        window.focus(&dock.read(cx).focus_handle(cx), cx);
                    }
                    return;
                }
                if active
                    && let Some(dock) = &tab.dock
                    && dock.update(cx, |d, cx| {
                        d.paste_prompt(book.as_deref(), &text, window, cx)
                    })
                {
                    this.assist.asked = None;
                } else {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                    copied(this, &text, cx);
                }
                cx.notify();
            }),
        )
    }

    /// Offer help on pages where a person might look for an edit button.
    pub(super) fn ask_header(
        &self,
        pc: &super::page::PageCx<'_>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (route, p, s) = (pc.route, &pc.p, pc.status);
        let what = ask_what(route)?;
        if !s.serves {
            return None;
        }
        let active = pc.dock_active;
        let said = crate::connect::sentence(&s.company, what);
        let popover = (!active)
            .then(|| {
                self.assist
                    .asked
                    .as_ref()
                    .filter(|(r, copied, _)| r == route && *copied == said)
                    .map(|(_, copied, _)| asked_popover(copied, s.link, p, cx))
            })
            .flatten();
        let here = route.clone();
        let (label, aria, desc) = if active {
            (
                format!("{}  Ask assistant", icon::CHAT_CENTERED_TEXT),
                "Ask assistant",
                "Puts a prompt into the assistant input for you to review or edit before sending",
            )
        } else {
            (
                format!("{}  Ask your assistant", icon::CHAT_CENTERED_TEXT),
                "Ask your assistant",
                "Copies a sentence to paste into your assistant: this window only reads the books",
            )
        };
        let button = kit::button(
            "ask-assistant",
            label,
            Tone::Accent,
            p,
            Self::prompt_action(
                pc,
                said,
                move |this, text, cx| {
                    this.show_copied(here.clone(), text.to_owned(), cx);
                },
                cx,
            ),
        )
        .aria_label(aria)
        .aria_description(desc);
        Some(
            div()
                .w_full()
                .flex()
                .flex_col()
                .items_end()
                .child(button)
                // Zero height under the button: the page does not move.
                .child(div().h(px(0.0)).relative().children(popover))
                .into_any_element(),
        )
    }

    fn show_copied(&mut self, route: Route, sentence: String, cx: &mut Context<Self>) {
        self.assist.clicks += 1;
        let click = self.assist.clicks;
        self.assist.asked = Some((route, sentence, click));
        let timer = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            timer.timer(ASKED_FOR).await;
            let _ = this.update(cx, |this, cx| {
                if this.assist.asked.as_ref().is_some_and(|a| a.2 == click) {
                    this.assist.asked = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// The front company's state in the top bar: its shape and words; a
    /// click opens the Connect page. Nothing in a window with no server.
    pub(super) fn assistant_chip(
        &self,
        p: &Palette,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let wide = width >= 760.;
        let s = self.status_of(self.active);
        if !s.serves {
            return None;
        }
        let known = s.link != Link::Unknown;
        let hover = p.hover;
        let tip = if known {
            format!("{}\nClick to connect or manage", s.hover())
        } else if s.down {
            "Assistants can't connect now: see the notice at the top of the window".into()
        } else {
            "Asking the books server who is connected".to_string()
        };
        let detail = s.detail();
        let word_color = if !known && s.down { p.warning } else { p.text };
        Some(
            div()
                .id("assistant-chip")
                .debug_selector(|| "assistant-chip".to_string())
                .role(Role::Button)
                .aria_label(SharedString::from(s.word()))
                .aria_description(SharedString::from(tip))
                .flex_shrink_0()
                .max_w(px(if wide { 272.0 } else { 196.0 }))
                .h(px(32.0))
                .px(px(6.0))
                .rounded(px(8.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .cursor_pointer()
                .hover(move |st| st.bg(hover))
                .on_click(cx.listener(|this, _, _, cx| this.go(crate::nav::Route::Connect, cx)))
                .child(mark(s.link, 18.0, p))
                .when(width >= 560., |el| {
                    el.child(
                        div()
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .whitespace_nowrap()
                                    .overflow_x_hidden()
                                    .text_size(px(if known { 13.0 } else { 12.5 }))
                                    .font_weight(if known {
                                        FontWeight::SEMIBOLD
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(word_color)
                                    .child(if known {
                                        s.word()
                                    } else {
                                        format!("{}…", s.word())
                                    }),
                            )
                            .when(wide && known && !detail.is_empty(), |d| {
                                d.child(
                                    div()
                                        .whitespace_nowrap()
                                        .overflow_x_hidden()
                                        .text_size(px(11.5))
                                        .text_color(if s.link == Link::None {
                                            p.accent
                                        } else {
                                            p.muted
                                        })
                                        .child(detail),
                                )
                            }),
                    )
                })
                .into_any_element(),
        )
    }

    /// The mark of tab `i`'s state, for its tab (None: nothing known).
    pub(super) fn tab_mark(&self, i: usize, p: &Palette) -> Option<AnyElement> {
        let s = self.status_of(i);
        (s.serves && s.link != Link::Unknown).then(|| {
            div()
                .id(("tab-mark", i))
                .debug_selector(move || format!("tab-mark-{i}"))
                .role(Role::Image)
                .aria_label(SharedString::from(s.hover()))
                .tooltip(super::navigation::text_tooltip(s.hover(), *p))
                .child(mark(s.link, 14.0, p))
                .into_any_element()
        })
    }

    /// A web assistant asking to connect to the front company, over any
    /// page but Connect (which has the same cards): INVARIANT 3.
    pub(super) fn web_prompt(&self, p: &Palette, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = self.tab()?;
        if t.nav.current == crate::nav::Route::Connect {
            return None;
        }
        let s = self.status_of(self.active);
        if s.web_pending.is_empty() {
            return None;
        }
        let st = &t.pages.connect;
        let can = self.owner.is_some() && !st.busy();
        let (shown, more) = newest_waiting(&s.web_pending);
        Some(
            div()
                .id("web-prompt-scrim")
                .debug_selector(|| "web-prompt-scrim".to_string())
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .bg(gpui::black().opacity(0.35))
                .flex()
                .items_center()
                .justify_center()
                .p(px(16.0))
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    kit::card(p)
                        .id("web-prompt")
                        .debug_selector(|| "web-prompt".to_string())
                        .role(Role::AlertDialog)
                        .aria_label("An assistant wants to connect")
                        .max_w(px(520.0))
                        .max_h_full()
                        .overflow_y_scroll()
                        .gap(px(8.0))
                        .child(
                            text("An assistant wants to connect", 16.0, p.text)
                                .font_weight(FontWeight::SEMIBOLD),
                        )
                        .children(
                            shown
                                .into_iter()
                                .map(|r| pending_card(r, &s, st, can, p, cx)),
                        )
                        .children(more_waiting(more, p)),
                )
                .into_any_element(),
        )
    }

    /// Start a job of the front tab's Connect page (INVARIANT 2).
    fn connect_job(&mut self, want: Want, cx: &mut Context<Self>) {
        let wake = self.wake.clone();
        if let Some(t) = self.tab_mut() {
            let jobs = t.jobs().spawner();
            t.pages.connect.start(&jobs, wake, want);
        }
        cx.notify();
    }

    fn connect_state(&mut self) -> Option<&mut State> {
        self.tab_mut().map(|t| &mut t.pages.connect)
    }
}

/// What "Ask your assistant" asks for on `route` (the egui viewer's page
/// headers); none on a page that has no such button.
fn ask_what(route: &Route) -> Option<&'static str> {
    Some(match route {
        Route::Accounts => "add an account to the chart",
        Route::Company => "change a company setting",
        Route::Assets => "add a fixed asset",
        Route::Receivables => "create a new invoice",
        Route::Payables => "enter a new bill",
        Route::Projects => "add a project",
        Route::Transactions | Route::Entry(_) => "record a new transaction",
        Route::Parties => "add a customer or vendor",
        Route::Documents | Route::Document(_) => "attach a receipt or document",
        _ => return None,
    })
}

/// What was copied, and with no assistant connected where to connect one.
fn asked_popover(said: &str, link: Link, p: &Palette, cx: &mut Context<WbApp>) -> AnyElement {
    let words = format!("Copied: \u{201c}{said}\u{201d} Paste it into your assistant.");
    let card = kit::card(p)
        .id("asked")
        .debug_selector(|| "asked".to_string())
        .role(Role::Status)
        .aria_label(SharedString::from(words.clone()))
        .w(px(280.0))
        .gap(px(4.0))
        .p(px(12.0))
        .on_mouse_down_out(cx.listener(|this, _, _, cx| {
            this.assist.asked = None;
            cx.notify();
        }))
        // It covers the window's own handler of the mouse's Back.
        .on_mouse_down(
            gpui::MouseButton::Navigate(gpui::NavigationDirection::Back),
            cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.assist.asked = None;
                this.back(cx);
            }),
        )
        .child(text(words, 13.0, p.muted))
        .when(link == Link::None, |d| {
            d.child(text("No assistant is connected yet.", 13.0, p.warning))
                .child(div().flex().child(kit::link(
                    "asked-connect",
                    "Connect an assistant",
                    p,
                    cx.listener(|this, _, _, cx| {
                        this.assist.asked = None;
                        this.go(Route::Connect, cx);
                    }),
                )))
        });
    deferred(
        anchored()
            .snap_to_window_with_margin(px(8.0))
            .child(card.occlude()),
    )
    .into_any_element()
}

// ---- the page --------------------------------------------------------------

/// The tools with a button of their own (crate::connect's TOOLS).
const TOOLS: [(&str, Agent, &str); 2] = [
    ("Claude Code", Agent::Claude, "claude mcp add --scope user"),
    ("Codex", Agent::Codex, "codex mcp add"),
];

/// The Connect page (Route::Connect).
pub fn render(pc: &PageCx<'_>, cx: &mut Context<WbApp>) -> AnyElement {
    let p = &pc.p;
    let s = pc.status;
    let Some(book) = pc.book else {
        return kit::empty(icon::PLUGS, "No company here to connect", "", p).into_any_element();
    };
    let st = &pc.state.connect;
    let owner = pc.owner;
    let busy = st.busy();
    let commands = match &st.commands {
        Some((b, c)) if b == book => Some(c.clone()),
        _ => None,
    };
    let mut page = div()
        .id("connect")
        .debug_selector(|| "connect".to_string())
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(kit::heading("Assistants", 1, p))
        .child(kit::page_lead(
            format!(
                "You can read all of {}'s books in this window. To add or change anything, you ask an assistant (an AI program such as Claude Code or Codex) and this window shows what it did.",
                s.company
            ),
            pc.narrow,
            p,
        ))
        .child(section("On this computer", p))
        .child(text(
            "Pick the assistant you use. It gets a key to these books, kept on this computer.",
            13.5,
            p.muted,
        ));
    for (name, agent, add) in TOOLS {
        page = page.child(tool_row(
            name, agent, add, s, book, owner, &commands, busy, st, p, cx,
        ));
    }
    page = page
        .child(desktop_row(s, book, owner, busy, st, p, cx))
        .child(another_row(s, book, owner, &commands, busy, st, p, cx));
    if busy {
        page = page.child(
            div()
                .id("connect-working")
                .debug_selector(|| "connect-working".to_string())
                .role(Role::Status)
                .aria_label("Working…")
                .child(text("Working…", 13.0, p.muted)),
        );
    } else if let Some((what, result)) = &st.done {
        let (line, color) = match result {
            Ok(said) => (format!("{what}: {said}"), p.muted),
            Err(why) => (format!("{what}: {why}"), p.warning),
        };
        page = page.child(
            div()
                .id("connect-said")
                .debug_selector(|| "connect-said".to_string())
                .role(Role::Status)
                .aria_label(SharedString::from(line.clone()))
                .child(text(line, 13.0, color)),
        );
    }
    page = page.children(web_section(s, book, owner, st, p, cx));
    page = page.child(connections(s, book, owner, st, p, cx));
    page.into_any_element()
}

/// Find the command line once per company (called before drawing, where
/// the tab's state may change).
pub fn prepare(app: &mut WbApp) {
    let owner = app.owner.clone();
    let Some(t) = app.tab_mut() else { return };
    if t.nav.current != crate::nav::Route::Connect {
        return;
    }
    let Some(book) = crate::owner::book_id_of_dir(&t.source.data_dir) else {
        return;
    };
    let st = &mut t.pages.connect;
    if st.commands.as_ref().is_none_or(|(b, _)| *b != book) {
        let found = match &owner {
            Some(o) => o.command_line(&["mcp", "--book", &book]),
            None => Err("this window has no books server to connect to".to_string()),
        };
        st.commands = Some((book, found));
    }
}

#[allow(clippy::too_many_arguments)]
fn tool_row(
    name: &'static str,
    agent: Agent,
    add: &'static str,
    s: &Status,
    book: &str,
    owner: Option<&Arc<dyn Owner>>,
    commands: &Option<Result<String, String>>,
    busy: bool,
    st: &State,
    p: &Palette,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let key = if agent == Agent::Claude {
        "claude"
    } else {
        "codex"
    };
    let connected = s.assistants.iter().any(|a| program_name(a) == name);
    let head = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(8.0))
        .child(text(name, 14.5, p.text).font_weight(FontWeight::SEMIBOLD))
        .when(connected, |d| {
            d.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(4.0))
                    .child(kit::icon(icon::PLUGS_CONNECTED, 13.0, p.positive))
                    .child(text("connected now", 12.5, p.positive)),
            )
        })
        .child(div().flex_1())
        .when_some(owner.cloned(), |d, o| {
            let b = book.to_string();
            let keep = match agent {
                Agent::Claude => "Connecting Claude Code to these books",
                Agent::Codex => "Connecting Codex to these books",
            };
            d.child(job_button(
                format!("connect-{key}"),
                format!("Connect {name}"),
                busy,
                p,
                cx,
                move || {
                    let (o, b) = (o.clone(), b.clone());
                    (
                        format!("Connect {name}"),
                        keep.to_string(),
                        Box::new(move || o.connect(agent, &b).map(|l| l.join(" "))) as Work,
                    )
                },
            ))
        });
    let mut row = row_card(format!("tool-{key}"), p).child(head);
    match commands {
        Some(Ok(bridge)) => {
            let open = st.by_hand.contains(key);
            let mcp_name = format!("wanderbooks-{book}");
            let line = format!("{add} {mcp_name} -- {bridge}");
            row = row.child(
                kit::button(
                    format!("by-hand-{key}"),
                    format!(
                        "{} Or do it yourself, in a terminal",
                        if open { "▼" } else { "→" }
                    ),
                    Tone::Bare,
                    p,
                    cx.listener(move |this, _, _, cx| {
                        if let Some(st) = this.connect_state()
                            && !st.by_hand.remove(key)
                        {
                            st.by_hand.insert(key);
                        }
                        cx.notify();
                    }),
                )
                .aria_expanded(open),
            );
            if open {
                row = row
                    .child(text("Run this once:", 12.5, p.muted))
                    .child(command_box(format!("cmd-{key}"), line, st, p, cx))
                    .child(text(
                        format!("Then restart {name}. It reaches the books as “{mcp_name}”."),
                        12.5,
                        p.muted,
                    ));
            }
        }
        Some(Err(why)) => {
            row = row.child(text(
                format!("The command could not be worked out: {why}"),
                12.5,
                p.warning,
            ))
        }
        None => {}
    }
    row.into_any_element()
}

fn desktop_row(
    s: &Status,
    book: &str,
    owner: Option<&Arc<dyn Owner>>,
    busy: bool,
    st: &State,
    p: &Palette,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let made = st
        .extension_folder
        .lock()
        .map(|f| f.clone())
        .unwrap_or_default();
    let folder = st.extension_folder.clone();
    let (b, company) = (book.to_string(), s.company.clone());
    row_card("tool-desktop", p)
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(text("Claude desktop app", 14.5, p.text).font_weight(FontWeight::SEMIBOLD))
                .child(div().flex_1())
                .when_some(owner.cloned(), |d, o| {
                    d.child(job_button(
                        "make-extension",
                        "Make the Claude extension",
                        busy,
                        p,
                        cx,
                        move || {
                            let (o, b, company, folder) =
                                (o.clone(), b.clone(), company.clone(), folder.clone());
                            (
                                "Claude desktop extension".to_string(),
                                "Making the Claude desktop extension".to_string(),
                                Box::new(move || {
                                    o.claude_desktop_extension(&b, &company).map(|made| {
                                        if let Ok(mut f) = folder.lock() {
                                            *f = Some(made.folder.clone());
                                        }
                                        format!(
                                            "made {}. Next: open the Claude desktop app, go to Settings, then Extensions, then Advanced settings, choose Install Extension, and pick that file (or just open the file). Keep Wanderbooks open while you use Claude.",
                                            made.file
                                        )
                                    })
                                }) as Work,
                            )
                        },
                    ))
                }),
        )
        .child(text(
            "Adds these books to the Claude app on this computer with one file, so you type nothing.",
            13.0,
            p.muted,
        ))
        .when_some(made, |d, folder| {
            d.child(kit::button(
                "show-extension",
                format!("{} Show the file", icon::FOLDER_OPEN),
                Tone::Plain,
                p,
                move |_, _, _| crate::export::open(std::path::Path::new(&folder)),
            ))
        })
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn another_row(
    s: &Status,
    book: &str,
    owner: Option<&Arc<dyn Owner>>,
    commands: &Option<Result<String, String>>,
    busy: bool,
    st: &State,
    p: &Palette,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let name = format!("wanderbooks-{book}");
    let b = book.to_string();
    row_card("tool-another", p)
        .child(text("Another assistant", 14.5, p.text).font_weight(FontWeight::SEMIBOLD))
        .child(text(
            format!("Any assistant that can run a local tool (a program it runs on this computer) works. Add one named “{name}”, with this command:"),
            13.0,
            p.text,
        ))
        .map(|d| match commands {
            Some(Ok(bridge)) => d.child(command_box("cmd-another", bridge.clone(), st, p, cx)),
            Some(Err(why)) => d.child(text(
                format!("The command could not be worked out: {why}"),
                12.5,
                p.warning,
            )),
            None => d,
        })
        .child(text(format!("It reads {}'s key, made once:", s.company), 13.0, p.muted))
        .when_some(owner.cloned(), |d, o| {
            d.child(div().flex().child(job_button("make-key", "Make the key", busy, p, cx, move || {
                let (o, b) = (o.clone(), b.clone());
                (
                    "Make the key".to_string(),
                    "Making the key".to_string(),
                    Box::new(move || {
                        o.make_key(&b).map(|made| {
                            if made {
                                "made, and kept on this computer. It can read the books, draft entries and post them; it cannot see the access record.".to_string()
                            } else {
                                "it was already made.".to_string()
                            }
                        })
                    }) as Work,
                )
            })))
        })
        .child(text(
            "Then restart it. We haven't tested Gemini CLI, Grok Build, Muse Code or Cursor yet.",
            12.5,
            p.muted,
        ))
        .into_any_element()
}

/// A command line, selectable as text, with Copy.
fn command_box(
    id: impl Into<SharedString>,
    line: String,
    st: &State,
    p: &Palette,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let id: SharedString = id.into();
    let copied = st.copied.as_deref() == Some(id.as_ref());
    let key = id.to_string();
    let copy = line.clone();
    div()
        .w_full()
        .rounded(px(6.0))
        .bg(p.bg)
        .border_1()
        .border_color(p.border)
        .px(px(10.0))
        .py(px(8.0))
        .flex()
        .flex_row()
        .items_start()
        .gap(px(8.0))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .font_family("monospace")
                .text_size(px(12.0))
                .text_color(p.text)
                .child(line),
        )
        .child(
            kit::button(
                format!("{id}-copy"),
                if copied {
                    "Copied ✓".to_string()
                } else {
                    format!("{} Copy", icon::COPY)
                },
                if copied { Tone::Done } else { Tone::Plain },
                p,
                cx.listener(move |this, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                    if let Some(st) = this.connect_state() {
                        st.copied = Some(key.clone());
                    }
                    cx.notify();
                }),
            )
            .aria_label("Copy the command"),
        )
        .into_any_element()
}

/// "Who can reach these books": every key, who is on it, Revoke (asked
/// twice: INVARIANT 2).
fn connections(
    s: &Status,
    book: &str,
    owner: Option<&Arc<dyn Owner>>,
    st: &State,
    p: &Palette,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let rows = s.connections();
    let mut out = div()
        .id("connections")
        .debug_selector(|| "connections".to_string())
        .role(Role::List)
        .aria_label("Who can reach these books")
        .mt(px(16.0))
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(section("Who can reach these books", p));
    if rows.is_empty() {
        return out
            .child(text(
                if s.link == Link::Unknown {
                    "Checking…"
                } else {
                    "No assistant has a key to these books yet. Connect one above."
                },
                13.5,
                p.muted,
            ))
            .into_any_element();
    }
    for (i, row) in rows.iter().enumerate() {
        out = out.child(connection_row(i, row, s, book, owner, st, p, cx));
    }
    out.into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn connection_row(
    i: usize,
    row: &Connection<'_>,
    s: &Status,
    book: &str,
    owner: Option<&Arc<dyn Owner>>,
    st: &State,
    p: &Palette,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let link = if row.sessions.is_empty() {
        Link::None
    } else if row.sessions.iter().any(|a| a.running > 0) {
        Link::Working
    } else {
        Link::Connected
    };
    let state = match link {
        Link::Working => "Working now",
        Link::Connected => "Connected",
        _ => "Not connected",
    };
    let asked = row
        .token
        .is_some_and(|t| st.confirm.as_deref() == Some(t.id.as_str()));
    let busy = st.busy();
    let mut buttons = div().flex().flex_row().flex_wrap().gap(px(6.0));
    if let (Some(t), Some(o)) = (row.token, owner) {
        let id = t.id.clone();
        if asked {
            let (o, b, name, tid) = (o.clone(), book.to_string(), t.name.clone(), t.id.clone());
            buttons = buttons
                .child(job_button(
                    format!("revoke-yes-{i}"),
                    "Yes, revoke",
                    busy,
                    p,
                    cx,
                    move || {
                        let (o, b, name, tid) = (o.clone(), b.clone(), name.clone(), tid.clone());
                        (
                            format!("Revoke {name}"),
                            "Ending an assistant's access".to_string(),
                            Box::new(move || o.serve_revoke(&b, &name, &tid)) as Work,
                        )
                    },
                ))
                .child(kit::button(
                    format!("revoke-keep-{i}"),
                    "Keep it",
                    Tone::Plain,
                    p,
                    cx.listener(|this, _, _, cx| {
                        if let Some(st) = this.connect_state() {
                            st.confirm = None;
                        }
                        cx.notify();
                    }),
                ));
        } else if !busy {
            buttons = buttons.child(
                kit::button(
                    format!("revoke-{i}"),
                    "Revoke",
                    Tone::Plain,
                    p,
                    cx.listener(move |this, _, _, cx| {
                        if let Some(st) = this.connect_state() {
                            st.confirm = Some(id.clone());
                        }
                        cx.notify();
                    }),
                )
                .aria_description("Ends this key: the assistant using it is cut off and cannot reach these books again"),
            );
        }
    }
    row_card(format!("connection-{i}"), p)
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(10.0))
                .child(mark(link, 18.0, p))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(160.0))
                        .flex()
                        .flex_col()
                        .child(text(format!("Key “{}”", row.name), 13.5, p.text).font_weight(FontWeight::SEMIBOLD))
                        .child(text(format!("{state}. {}", row.may()), 12.5, p.muted)),
                )
                .child(buttons),
        )
        .when(asked, |d| {
            d.child(text(
                format!(
                    "Revoke the key “{}”? Anything using it is cut off now; {}'s books are not changed.",
                    row.name, s.company
                ),
                12.5,
                p.warning,
            ))
        })
        .children(row.sessions.iter().map(|a| text(describe(a, s.now), 12.5, p.text)))
        .into_any_element()
}

/// "On the web": the switch and its steps, the waiting requests, the
/// approvals (crate::connect INVARIANT 7).
fn web_section(
    s: &Status,
    book: &str,
    owner: Option<&Arc<dyn Owner>>,
    st: &State,
    p: &Palette,
    cx: &mut Context<WbApp>,
) -> Option<AnyElement> {
    let web = owner.and_then(|o| o.web_state(book));
    if web.is_none() && s.web_pending.is_empty() && s.web_approvals.is_empty() {
        return None;
    }
    let can = owner.is_some() && !st.busy();
    let mut out = div()
        .id("web")
        .debug_selector(|| "web".to_string())
        .mt(px(16.0))
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(section("On the web", p));
    if let Some(web) = &web {
        out = out.child(web_switch(s, book, web, owner, st, can, p, cx));
    }
    if !(s.web_pending.is_empty() && s.web_approvals.is_empty()) {
        out = out.child(section("Assistants on the web", p));
    }
    let (shown, more) = newest_waiting(&s.web_pending);
    out = out
        .children(
            shown
                .into_iter()
                .map(|r| pending_card(r, s, st, can, p, cx)),
        )
        .children(more_waiting(more, p));
    for (i, a) in s.web_approvals.iter().enumerate() {
        let (label, to) = if a.may_post {
            ("Stop letting it post", false)
        } else {
            ("Let it post entries", true)
        };
        let (who, id) = (a.label.clone(), a.id.clone());
        out = out.child(
            row_card(format!("approval-{i}"), p)
                .child(text(a.label.clone(), 13.5, p.text).font_weight(FontWeight::SEMIBOLD))
                .child(text(
                    if a.may_post {
                        "Can read, draft and post entries."
                    } else {
                        "Can read and draft entries. It can't post them."
                    },
                    12.5,
                    p.muted,
                ))
                .when_some(owner.cloned().filter(|_| !st.busy()), |d, o| {
                    d.child(div().flex().child(job_button(
                        format!("approval-post-{i}"),
                        label,
                        false,
                        p,
                        cx,
                        move || {
                            let (o, id) = (o.clone(), id.clone());
                            (
                                format!("Posting for {who}"),
                                "Changing what an assistant may do".to_string(),
                                Box::new(move || o.web_set_post(&id, to)) as Work,
                            )
                        },
                    )))
                }),
        );
    }
    Some(out.into_any_element())
}

#[allow(clippy::too_many_arguments)]
fn web_switch(
    s: &Status,
    book: &str,
    web: &WebConnect,
    owner: Option<&Arc<dyn Owner>>,
    st: &State,
    can: bool,
    p: &Palette,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let on = web.on;
    let b = book.to_string();
    let o = owner.cloned();
    let (fill, knob) = (if on { p.accent } else { p.border }, p.surface);
    let mut out = div().flex().flex_col().gap(px(6.0)).child(
        div()
            .id("web-switch")
            .debug_selector(|| "web-switch".to_string())
            .role(Role::Switch)
            .aria_label("Allow web assistants")
            .aria_toggled(if on {
                gpui::Toggled::True
            } else {
                gpui::Toggled::False
            })
            .flex()
            .flex_row()
            .items_center()
            .gap(px(10.0))
            .when(can, |d| d.cursor_pointer())
            .on_click(cx.listener(move |this, _, _, cx| {
                let Some(o) = o.clone().filter(|_| can) else {
                    return;
                };
                let b = b.clone();
                if let Some(st) = this.connect_state() {
                    st.new_address_asked = false;
                }
                let want: Want = if on {
                    (
                        "Turning web assistants off".into(),
                        "Turning web assistants off".into(),
                        Box::new(move || o.web_turn_off(&b)),
                    )
                } else {
                    (
                        "Turning web assistants on".into(),
                        "Turning web assistants on".into(),
                        Box::new(move || o.web_turn_on(&b)),
                    )
                };
                this.connect_job(want, cx);
            }))
            .child(
                div()
                    .w(px(40.0))
                    .h(px(22.0))
                    .rounded(px(11.0))
                    .bg(fill)
                    .opacity(if can { 1.0 } else { 0.5 })
                    .flex()
                    .items_center()
                    .when(on, |d| d.justify_end())
                    .px(px(3.0))
                    .child(div().w(px(16.0)).h(px(16.0)).rounded(px(8.0)).bg(knob)),
            )
            .child(text("Allow web assistants", 14.0, p.text).font_weight(FontWeight::SEMIBOLD)),
    );
    out = out.child(text(
        format!(
            "Claude and ChatGPT on the web can only reach {} if you give them an address on the internet. Turn this on to get one. The relay that carries the connection can't read it. The assistant's maker (for example Anthropic or OpenAI) sees what you let that assistant read. An assistant on the web still has to be allowed here, by you, each time it connects.",
            s.company
        ),
        13.0,
        p.muted,
    ));
    if !on {
        return out
            .child(text(
                if web.kept {
                    "Off. Nothing on this computer can be reached from the internet. Turning it on again gives the same address as before."
                } else {
                    "Off. Nothing on this computer can be reached from the internet."
                },
                13.0,
                p.muted,
            ))
            .into_any_element();
    }
    if web.step == WebStep::Connected && web.problem.is_none() {
        out = out.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .w(px(10.0))
                        .h(px(10.0))
                        .rounded(px(5.0))
                        .bg(p.positive),
                )
                .child(text("Connected", 13.5, p.text)),
        );
    } else {
        for (n, (words, progress)) in web_progress(web.step).into_iter().enumerate() {
            let (glyph, color, words) = match progress {
                Progress::Done => (icon::CHECK_CIRCLE, p.accent, words.to_string()),
                Progress::Now if web.problem.is_some() => {
                    (icon::WARNING, p.warning, words.to_string())
                }
                Progress::Now => (icon::CIRCLE_NOTCH, p.accent, format!("{words}\u{2026}")),
                Progress::Waiting => (icon::CIRCLE, p.muted, words.to_string()),
            };
            let step = format!("web-step-{n}");
            out = out.child(
                div()
                    .debug_selector(move || step.clone())
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(kit::icon(glyph, 14.0, color))
                    .child(text(
                        words,
                        13.5,
                        if progress == Progress::Waiting {
                            p.muted
                        } else {
                            p.text
                        },
                    )),
            );
        }
    }
    if let Some(problem) = &web.problem {
        out = out.child(
            text(problem.clone(), 13.0, p.warning).debug_selector(|| "web-problem".to_string()),
        );
        if !web.needs_person {
            out = out.child(
                text(
                    "Your assistants on this computer, and this window, are not affected.",
                    12.5,
                    p.muted,
                )
                .debug_selector(|| "web-unaffected".to_string()),
            );
        }
    }
    if let Some(connector) = web
        .connector
        .clone()
        .filter(|_| web.step == WebStep::Connected || web.problem.is_some())
    {
        let copied = st.copied.as_deref() == Some("web-address");
        let copy = connector.clone();
        out = out
            .child(text("The address to give an assistant", 13.5, p.text).font_weight(FontWeight::SEMIBOLD))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .id("web-address")
                            .debug_selector(|| "web-address".to_string())
                            .rounded(px(6.0))
                            .bg(p.surface)
                            .border_1()
                            .border_color(p.border)
                            .px(px(8.0))
                            .py(px(5.0))
                            .font_family("monospace")
                            .text_size(px(12.5))
                            .child(connector),
                    )
                    .child(
                        kit::button(
                            "web-address-copy",
                            if copied { "Copied ✓".to_string() } else { format!("{}  Copy", icon::COPY) },
                            if copied { Tone::Done } else { Tone::Plain },
                            p,
                            cx.listener(move |this, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                                if let Some(st) = this.connect_state() {
                                    st.copied = Some("web-address".into());
                                }
                                cx.notify();
                            }),
                        )
                        .aria_label("Copy the address"),
                    ),
            )
            .child(text(
                "Keep this address to yourself: anyone who has it can ask to connect (you would still be asked first).",
                12.5,
                p.muted,
            ))
            .child(text("Claude on the web", 13.5, p.text).font_weight(FontWeight::SEMIBOLD))
            .children(
                claude_steps()
                    .iter()
                    .enumerate()
                    .map(|(i, step)| text(format!("{}. {step}", i + 1), 13.0, p.text)),
            )
            .child(text("ChatGPT", 13.5, p.text).font_weight(FontWeight::SEMIBOLD))
            .child(text(CHATGPT_NOTE, 13.0, p.muted))
            .child(text("Another assistant", 13.5, p.text).font_weight(FontWeight::SEMIBOLD))
            .child(text(OTHER_NOTE, 13.0, p.muted));
    }
    if st.new_address_asked {
        let (o, b) = (owner.cloned(), book.to_string());
        out = out
            .child(text(
                "The old address stops working at once. Every assistant connected through it has to be connected again with the new one.",
                13.0,
                p.warning,
            ))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(8.0))
                    .when_some(o.filter(|_| can), |d, o| {
                        d.child(job_button("new-address-yes", "Get a new address", false, p, cx, move || {
                            let (o, b) = (o.clone(), b.clone());
                            (
                                "Getting a new address".to_string(),
                                "Getting a new address".to_string(),
                                Box::new(move || o.web_new_address(&b)) as Work,
                            )
                        }))
                    })
                    .child(kit::button(
                        "new-address-keep",
                        "Keep the old one",
                        Tone::Plain,
                        p,
                        cx.listener(|this, _, _, cx| {
                            if let Some(st) = this.connect_state() {
                                st.new_address_asked = false;
                            }
                            cx.notify();
                        }),
                    )),
            );
    } else if can {
        out = out.child(div().flex().child(kit::button(
            "new-address",
            "Get a new address\u{2026}",
            Tone::Plain,
            p,
            cx.listener(|this, _, _, cx| {
                if let Some(st) = this.connect_state() {
                    st.new_address_asked = true;
                }
                cx.notify();
            }),
        )));
    }
    out.into_any_element()
}

/// One web assistant asking to connect: who, from where, its code, what
/// it will be able to do, and Allow and Don't allow (INVARIANT 3).
fn pending_card(
    r: &WebRequest,
    s: &Status,
    st: &State,
    can: bool,
    p: &Palette,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let id = r.id.clone();
    let post = st.post_asked.contains(&r.id);
    let host = r.redirect_host.clone();
    let sel = |what: &str| format!("web-{what}-{}", r.id);
    let tick_id = r.id.clone();
    let answer = |approve: bool| {
        let (id, host) = (id.clone(), host.clone());
        cx.listener(move |this: &mut WbApp, _, _, cx| {
            let Some(o) = this.owner.clone() else { return };
            let post = approve
                && this
                    .connect_state()
                    .is_some_and(|st| st.post_asked.contains(&id));
            if this.connect_state().is_some_and(|st| st.busy()) {
                return;
            }
            if let Some(st) = this.connect_state() {
                st.post_asked.remove(&id);
            }
            let what = if approve {
                format!("Allow the assistant sent back to {host}")
            } else {
                format!("Don't allow the assistant sent back to {host}")
            };
            let id = id.clone();
            this.connect_job(
                (
                    what,
                    "Answering an assistant".to_string(),
                    Box::new(move || o.web_decide(&id, approve, post)),
                ),
                cx,
            );
        })
    };
    let allow = answer(true);
    let deny = answer(false);
    let tick_label = if r.wants_post {
        "Also let it post entries (it asked to)"
    } else {
        "Also let it post entries"
    };
    div()
        .id(SharedString::from(sel("card")))
        .debug_selector({
            let s = sel("card");
            move || s.clone()
        })
        .role(Role::Group)
        .aria_label(SharedString::from(format!("Code {}", r.code)))
        .w_full()
        .rounded(px(8.0))
        .bg(p.surface)
        .border_2()
        .border_color(p.accent)
        .px(px(14.0))
        .py(px(12.0))
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            text(
                format!(
                    "An assistant that will be sent back to {} wants to connect to {}. Allow?",
                    r.redirect_host, s.company
                ),
                15.0,
                p.text,
            )
            .font_weight(FontWeight::SEMIBOLD),
        )
        .when(!r.client_name.is_empty(), |d| {
            d.child(text(
                format!(
                    "It calls itself \u{201c}{}\u{201d}. That is only its own word for itself.",
                    r.client_name
                ),
                13.0,
                p.muted,
            ))
        })
        .child(text(format!("Code {}", r.code), 22.0, p.text).font_weight(FontWeight::SEMIBOLD))
        .child(text(
            "Allow only if the page in your browser shows this same code. If it shows another code, or you didn't just ask an assistant to connect, choose Don't allow.",
            13.0,
            p.muted,
        ))
        .when(!r.known_host, |d| {
            d.child(text(
                "Wanderbooks doesn't know this address. Don't allow it unless you just set this assistant up yourself.",
                13.0,
                p.warning,
            ))
        })
        .child(text(
            format!(
                "After you answer, it is sent back to {}. The request came from the internet address {}.",
                r.redirect_host, r.from
            ),
            12.5,
            p.muted,
        ))
        .child(text(
            "If you allow it, it can read these books and draft entries. It can't post entries unless you tick the box below.",
            12.5,
            p.muted,
        ))
        .child(
            div()
                .id(SharedString::from(sel("post")))
                .debug_selector({
                    let s = sel("post");
                    move || s.clone()
                })
                .role(Role::CheckBox)
                .aria_label(tick_label)
                .aria_toggled(if post {
                    gpui::Toggled::True
                } else {
                    gpui::Toggled::False
                })
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(st) = this.connect_state()
                        && !st.post_asked.remove(&tick_id)
                    {
                        st.post_asked.insert(tick_id.clone());
                    }
                    cx.notify();
                }))
                .child(kit::icon(
                    if post { icon::CHECK_SQUARE } else { icon::SQUARE },
                    16.0,
                    if post { p.accent } else { p.muted },
                ))
                .child(text(tick_label, 13.0, p.text)),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .when(can, |d| {
                    d.child(kit::button(sel("allow"), "Allow", Tone::Accent, p, allow))
                        .child(kit::button(sel("deny"), "Don't allow", Tone::Plain, p, deny))
                })
                .child(text(
                    format!("Waiting {} more minute(s)", r.expires_in_secs.div_ceil(60)),
                    12.0,
                    p.muted,
                )),
        )
        .into_any_element()
}

// ---- pieces ----------------------------------------------------------------

/// The shape of a state: plugs apart, plugs together, a turning arc
/// (crate::connect INVARIANT 2: never colour alone).
fn mark(link: Link, size: f32, p: &Palette) -> AnyElement {
    use gpui::{Animation, AnimationExt, PathBuilder, canvas, point};

    if let Some(glyph) = link.glyph() {
        let color = if link == Link::Connected {
            p.positive
        } else {
            p.faint
        };
        return kit::icon(glyph, size, color)
            .flex_shrink_0()
            .into_any_element();
    }
    if link == Link::Unknown {
        return div().w(px(size)).into_any_element();
    }
    let color = p.accent;
    div()
        .size(px(size))
        .flex_shrink_0()
        .debug_selector(|| "working-arc".into())
        .with_animation(
            "working",
            Animation::new(Duration::from_secs(1)).repeat_synced(),
            move |el, phase| {
                el.child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, (), window, _| {
                            let center = bounds.center();
                            let radius = px(size * 0.4);
                            let (sin, cos) = (phase * std::f32::consts::TAU).sin_cos();
                            let mut arc = PathBuilder::stroke(px(1.8));
                            arc.move_to(point(center.x + radius * cos, center.y + radius * sin));
                            arc.arc_to(
                                point(radius, radius),
                                px(0.),
                                true,
                                true,
                                point(center.x + radius * sin, center.y - radius * cos),
                            );
                            if let Ok(path) = arc.build() {
                                window.paint_path(path, color);
                            }
                        },
                    )
                    .size_full(),
                )
            },
        )
        .into_any_element()
}

/// A button that starts a job when the page is not busy.
fn job_button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    busy: bool,
    p: &Palette,
    cx: &mut Context<WbApp>,
    make: impl Fn() -> Want + 'static,
) -> AnyElement {
    let label: SharedString = label.into();
    kit::button(
        id,
        label.clone(),
        if busy { Tone::Plain } else { Tone::Accent },
        p,
        cx.listener(move |this, _, _, cx| {
            if busy || this.connect_state().is_none_or(|st| st.busy()) {
                return;
            }
            this.connect_job(make(), cx);
        }),
    )
    .when(busy, |d| {
        d.opacity(0.5).aria_label(format!("{label} (busy)"))
    })
    .into_any_element()
}

fn row_card(id: impl Into<SharedString>, p: &Palette) -> gpui::Stateful<Div> {
    let id: SharedString = id.into();
    let s = id.to_string();
    div()
        .id(id)
        .debug_selector(move || s.clone())
        .w_full()
        .rounded(px(8.0))
        .bg(p.surface)
        .border_1()
        .border_color(p.border)
        .px(px(12.0))
        .py(px(10.0))
        .flex()
        .flex_col()
        .gap(px(4.0))
}

fn section(title: &str, p: &Palette) -> impl IntoElement {
    kit::heading(title.to_string(), 2, p).mt(px(8.0))
}

fn text(t: impl Into<SharedString>, size: f32, color: Hsla) -> Div {
    div().text_size(px(size)).text_color(color).child(t.into())
}

fn more_waiting(more: usize, p: &Palette) -> Option<Div> {
    (more > 0).then(|| {
        text(
            format!(
                "{more} more {} waiting. Answer these first; the next ones then show.",
                if more == 1 { "is" } else { "are" }
            ),
            12.5,
            p.muted,
        )
    })
}

/// The newest requests (most time left), at most MOST_CARDS, and how many
/// more wait (crate::connect's rule).
fn newest_waiting(all: &[WebRequest]) -> (Vec<&WebRequest>, usize) {
    let mut sorted: Vec<&WebRequest> = all.iter().collect();
    sorted.sort_by_key(|r| std::cmp::Reverse(r.expires_in_secs));
    let more = sorted.len().saturating_sub(MOST_CARDS);
    sorted.truncate(MOST_CARDS);
    (sorted, more)
}
