//! The first run in the GPUI viewer (crate::welcome's page, drawn
//! natively): set up the private folder, the owner passphrase, the first
//! books, an assistant, then open them.
//!
//! ```text
//! GOAL: a person with no terminal has books, an assistant and the view of
//!       them, in minutes (plan P11b).
//! SOURCE: crate::welcome (P11a, P11b; D-19, D-27, D-29).
//! INVARIANTS: crate::welcome's: 1. only the Owner is asked; 2. the page
//!   opens at the first step missing (welcome::current_step); 3. the
//!   passphrase and the assistant may wait; 4. a passphrase typed is a
//!   masked field's, taken out only to be handed over, wiped when dropped;
//!   5. each step runs off the UI thread and says what came of it; 6. the
//!   books are opened only once they exist.
//! ```

use super::app::WbApp;
use super::input::TextField;
use super::kit::{self, Tone};
use super::owner_dialogs::field_colors;
use super::theme::Palette;
use crate::icons as icon;
use crate::jobs::Wake;
use crate::owner::{Agent, FirstRun, Owner};
use crate::welcome::{MIN_PASSPHRASE, connect_agent, current_step, make_books};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Role, StatefulInteractiveElement, Styled, div, px,
};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

type PracticeMark = (PathBuf, String);
type Done = (Result<Vec<String>, String>, FirstRun, Option<PracticeMark>);

/// The first-run page's state.
pub struct WelcomeUi {
    pub state: FirstRun,
    /// The data root named at the start (`--root`) and the day, for the
    /// books once opened.
    pub root: Option<PathBuf>,
    pub today: Option<chrono::NaiveDate>,
    pub id: Entity<TextField>,
    pub currency: Entity<TextField>,
    pub pass: Entity<TextField>,
    pub again: Entity<TextField>,
    pub pass_later: bool,
    pub agents: Vec<(Agent, Result<Vec<String>, String>)>,
    pub agent_later: bool,
    /// The company chosen in this setup. A refresh can include other
    /// companies created concurrently and must never change the target.
    target: Option<String>,
    practice: bool,
    pub(super) created_practice: Option<PracticeMark>,
    job: Option<(String, Option<Agent>, Receiver<Done>)>,
    pub said: Option<Result<Vec<String>, String>>,
}

/// A step's button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    SetUp,
    SetPassphrase,
    PassphraseLater,
    MakeBooks,
    /// Make a clearly marked, separate practice company.
    MakePractice,
    Connect(Agent),
    OwnAssistant,
    Open,
}

struct CallWake(Wake);

impl Drop for CallWake {
    fn drop(&mut self) {
        (self.0)();
    }
}

impl WelcomeUi {
    pub fn new(
        state: FirstRun,
        root: Option<PathBuf>,
        today: Option<chrono::NaiveDate>,
        p: &Palette,
        cx: &mut Context<WbApp>,
    ) -> Self {
        let c = field_colors(p);
        let id = cx.new(|cx| {
            TextField::new("A short name for the books", c, cx).placeholder("my-company")
        });
        let currency = cx.new(|cx| TextField::new("Their base currency", c, cx).placeholder("USD"));
        currency.update(cx, |f, cx| f.set_text("USD", cx));
        let pass = cx.new(|cx| {
            TextField::new("Owner passphrase", c, cx)
                .masked()
                .placeholder("passphrase")
        });
        let again = cx.new(|cx| {
            TextField::new("The same passphrase again", c, cx)
                .masked()
                .placeholder("the same again")
        });
        WelcomeUi {
            target: state
                .books
                .first()
                .filter(|_| state.books.len() == 1)
                .cloned(),
            state,
            root,
            today,
            id,
            currency,
            pass,
            again,
            pass_later: false,
            agents: Vec::new(),
            agent_later: false,
            practice: false,
            created_practice: None,
            job: None,
            said: None,
        }
    }

    /// The step asked for now.
    pub fn now(&self) -> usize {
        let step = current_step(
            &self.state,
            self.pass_later,
            self.agents.iter().any(|(_, r)| r.is_ok()),
            self.agent_later,
        );
        if step > 3 && self.selected().is_none() {
            3
        } else {
            step
        }
    }

    fn selected(&self) -> Option<&String> {
        self.target
            .as_ref()
            .filter(|id| self.state.books.contains(id))
    }

    /// Whether a step is under way.
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    fn run(
        &mut self,
        what: &str,
        agent: Option<Agent>,
        owner: &Arc<dyn Owner>,
        wake: Wake,
        work: impl FnOnce(&dyn Owner) -> Result<Vec<String>, String> + Send + 'static,
    ) {
        let (tx, rx) = channel();
        let o = owner.clone();
        let creating = self
            .target
            .clone()
            .filter(|_| self.practice && self.selected().is_none());
        let root = self.root.clone();
        std::thread::spawn(move || {
            let _wake = CallWake(wake);
            let tx = tx;
            let done = work(o.as_ref());
            // Read the identity once on the setup thread, only after our
            // own successful creation. A failed race must never mark the
            // company that happened to win the name.
            let mark = creating.and_then(|id| {
                done.as_ref().ok()?;
                let dir = crate::book_in_root(root.as_deref(), Some(&id)).ok()?;
                let uid = ledger_store::Snapshot::load(&dir).ok()?.books_id()?;
                Some((dir, uid))
            });
            let _ = tx.send((done, o.first_run(), mark));
        });
        self.job = Some((what.to_string(), agent, rx));
        self.said = None;
    }

    /// Take a step's answer. Whether one came.
    pub fn poll(&mut self, owner: Option<&Arc<dyn Owner>>) -> bool {
        let Some((_, agent, rx)) = &self.job else {
            return false;
        };
        let agent = *agent;
        match rx.try_recv() {
            Ok((done, state, mark)) => {
                if self.selected().is_none() && (done.is_err() || self.practice && mark.is_none()) {
                    self.target = None;
                    self.practice = false;
                }
                self.created_practice = mark;
                self.job = None;
                self.state = state;
                if let Some(agent) = agent {
                    self.agents.retain(|(a, _)| *a != agent);
                    self.agents.push((agent, done.clone()));
                }
                self.said = Some(done);
                true
            }
            Err(TryRecvError::Disconnected) => {
                if self.selected().is_none() {
                    self.target = None;
                    self.practice = false;
                }
                self.job = None;
                self.said = Some(Err(
                    "it ended without an answer: look again at what exists, and try again".into(),
                ));
                if let Some(o) = owner {
                    self.state = o.first_run();
                }
                true
            }
            Err(TryRecvError::Empty) => false,
        }
    }
}

/// Do the step `step` of the first run.
pub fn act(app: &mut WbApp, step: Step, cx: &mut Context<WbApp>) {
    let (Some(owner), wake) = (app.owner(), app.waker()) else {
        return;
    };
    let mut open = None;
    {
        let Some(w) = app.welcome_mut() else { return };
        if w.busy() {
            return;
        }
        match step {
            Step::SetUp if !w.state.root => w.run("Setting up", None, &owner, wake, |o| o.set_up()),
            Step::SetPassphrase => {
                let (pass, again) = (w.pass.read(cx), w.again.read(cx));
                if pass.char_count() >= MIN_PASSPHRASE && pass.same_text(again) {
                    // Handed over, and gone from the page (INVARIANT 4).
                    let typed = w.pass.update(cx, |f, cx| f.take_secret(cx));
                    drop(w.again.update(cx, |f, cx| f.take_secret(cx)));
                    w.run("Setting the passphrase", None, &owner, wake, move |o| {
                        o.set_passphrase(&typed.0)
                            .map(|()| vec!["The owner passphrase is set.".to_string()])
                    });
                }
            }
            Step::PassphraseLater => w.pass_later = true,
            Step::MakeBooks if w.state.root && w.selected().is_none() => {
                let id = w.id.read(cx).text().trim().to_string();
                let cur = w.currency.read(cx).text().trim().to_string();
                if !id.is_empty() && !cur.is_empty() {
                    w.target = Some(id.clone());
                    w.practice = false;
                    w.run("Making the books", None, &owner, wake, move |o| {
                        make_books(o, &id, &cur)
                    });
                }
            }
            Step::MakePractice if w.state.root && w.selected().is_none() => {
                // Its id is made here, never typed or matched by name, and
                // is never one that exists (crate::practice INVARIANT 2).
                let today = w.today.unwrap_or_else(|| chrono::Local::now().date_naive());
                let id = crate::practice::fresh_id(&w.state.books, today);
                w.target = Some(id.clone());
                w.practice = true;
                w.run(
                    "Making the practice company",
                    None,
                    &owner,
                    wake,
                    move |o| make_books(o, &id, crate::practice::CURRENCY),
                );
            }
            Step::Connect(agent) => {
                if let Some(b) = w.selected().cloned() {
                    w.run("Connecting", Some(agent), &owner, wake, move |o| {
                        connect_agent(o, agent, &b)
                    });
                }
            }
            Step::OwnAssistant => w.agent_later = true,
            Step::Open => open = w.selected().cloned(),
            _ => {}
        }
    }
    if let Some(id) = open {
        app.open_first_books(&id, cx);
    }
    cx.notify();
}

fn card(
    n: usize,
    title: &'static str,
    done: bool,
    active: bool,
    p: &Palette,
    body: Vec<AnyElement>,
) -> AnyElement {
    let (mark, color) = if done {
        (icon::CHECK_CIRCLE.to_string(), p.positive)
    } else {
        (format!("{n}."), if active { p.accent } else { p.faint })
    };
    kit::card(p)
        .id(("welcome-step", n))
        .debug_selector(move || format!("welcome-step-{n}"))
        .role(Role::Group)
        .aria_label(format!(
            "Step {n}: {title}{}",
            if done { " (done)" } else { "" }
        ))
        .when(active, |d| d.border_color(p.accent))
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color)
                        .when(done, |d| d.font(super::theme::icon_font()))
                        .child(mark),
                )
                .child(
                    div()
                        .text_size(px(16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                ),
        )
        .when(active || done, |d| d.children(body))
        .into_any_element()
}

fn text(t: impl Into<gpui::SharedString>, p: &Palette) -> AnyElement {
    div()
        .text_size(px(13.5))
        .text_color(p.muted)
        .child(t.into())
        .into_any_element()
}

fn go(
    id: &'static str,
    label: String,
    enabled: bool,
    tone: Tone,
    p: &Palette,
    cx: &mut Context<WbApp>,
    step: Step,
) -> AnyElement {
    if enabled {
        kit::button(
            id,
            label,
            tone,
            p,
            cx.listener(move |this, _, _, cx| act(this, step, cx)),
        )
        .into_any_element()
    } else {
        div()
            .id(id)
            .debug_selector(move || id.to_string())
            .role(Role::Button)
            .aria_label(format!("{label} (not available)"))
            .px(px(10.0))
            .py(px(5.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(p.border)
            .text_size(px(12.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(p.faint)
            .child(label)
            .into_any_element()
    }
}

fn row(children: Vec<AnyElement>) -> AnyElement {
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(8.0))
        .children(children)
        .into_any_element()
}

/// The page.
pub fn page(w: &WelcomeUi, p: &Palette, cx: &mut Context<WbApp>) -> AnyElement {
    let st = &w.state;
    let busy = w.busy();
    let now = w.now();
    let have_books = w.selected().is_some();

    let step1 = card(
        1,
        "A private place for your books",
        st.root,
        now == 1,
        p,
        if st.root {
            vec![text("Made. Only your account can open it.", p)]
        } else {
            vec![
                text(
                    "Wanderbooks keeps your books in a folder that only your account can open. Your assistant reaches them through the app, never by looking in the folder.",
                    p,
                ),
                row(vec![go(
                    "welcome-set-up",
                    "Set it up".into(),
                    !busy,
                    Tone::Accent,
                    p,
                    cx,
                    Step::SetUp,
                )]),
            ]
        },
    );

    let step2 = card(
        2,
        "Your owner passphrase",
        st.passphrase_set,
        now == 2,
        p,
        if st.passphrase_set {
            vec![text("Set.", p)]
        } else {
            let (pass, again) = (w.pass.read(cx), w.again.read(cx));
            let long = pass.char_count() >= MIN_PASSPHRASE;
            let same = pass.same_text(again);
            let mut b = vec![
                text(
                    format!(
                        "The books ask for it before anything only you may do, like moving them to a newer format. Pick one you will remember: {MIN_PASSPHRASE} characters or more. It is not kept anywhere you can read."
                    ),
                    p,
                ),
                div().w_full().child(w.pass.clone()).into_any_element(),
                div().w_full().child(w.again.clone()).into_any_element(),
            ];
            if !pass.is_empty() && !long {
                b.push(
                    div()
                        .id("welcome-pass-short")
                        .debug_selector(|| "welcome-pass-short".into())
                        .role(Role::Alert)
                        .text_size(px(13.0))
                        .text_color(p.warning)
                        .child(format!("{MIN_PASSPHRASE} characters or more, please."))
                        .into_any_element(),
                );
            } else if !again.is_empty() && !same {
                b.push(
                    div()
                        .id("welcome-pass-differ")
                        .debug_selector(|| "welcome-pass-differ".into())
                        .role(Role::Alert)
                        .text_size(px(13.0))
                        .text_color(p.warning)
                        .child("The two don't match.")
                        .into_any_element(),
                );
            }
            b.push(row(vec![
                go(
                    "welcome-set-passphrase",
                    "Set passphrase".into(),
                    !busy && long && same,
                    Tone::Accent,
                    p,
                    cx,
                    Step::SetPassphrase,
                ),
                go(
                    "welcome-passphrase-later",
                    "Not now".into(),
                    !busy,
                    Tone::Plain,
                    p,
                    cx,
                    Step::PassphraseLater,
                ),
            ]));
            b
        },
    );

    let step3 = card(
        3,
        "Your first books",
        have_books,
        st.root && now == 3,
        p,
        if let Some(selected) = w.selected() {
            vec![text(format!("Set up and connect to {selected}."), p)]
        } else {
            let ok = !w.id.read(cx).text().trim().is_empty()
                && !w.currency.read(cx).text().trim().is_empty();
            vec![
                text(
                    "A short name for the books: lowercase letters, digits and hyphens (your company's name, say). You can name the company itself afterwards, with your assistant.",
                    p,
                ),
                div().w_full().child(w.id.clone()).into_any_element(),
                text("Their base currency (fixed for good):", p),
                div()
                    .w(px(160.0))
                    .child(w.currency.clone())
                    .into_any_element(),
                row(vec![go(
                    "welcome-make-books",
                    "Make the books".into(),
                    !busy && ok,
                    Tone::Accent,
                    p,
                    cx,
                    Step::MakeBooks,
                )]),
                text(
                    "New here? Try it first in a practice company: separate, made-up, and clearly marked. Your assistant sets it up, records an example expense and a sample receipt, and nothing posts until you say so.",
                    p,
                ),
                row(vec![go(
                    "welcome-make-practice",
                    "Start with a practice company".into(),
                    !busy,
                    Tone::Plain,
                    p,
                    cx,
                    Step::MakePractice,
                )]),
            ]
        },
    );

    let mut b4 = vec![text(
        "Connect Claude Code or Codex to this company. You can use the panel at the bottom of the window, or connect another compatible assistant yourself. Check the company before sending a request.",
        p,
    )];
    for (agent, result) in &w.agents {
        b4.push(match result {
            Ok(lines) => div()
                .text_size(px(13.5))
                .text_color(p.positive)
                .child(lines.join(" "))
                .into_any_element(),
            Err(why) => div()
                .text_size(px(13.5))
                .text_color(p.warning)
                .child(format!("{}: {why}", agent.label()))
                .into_any_element(),
        });
    }
    if have_books {
        b4.push(row(vec![
            go(
                "welcome-connect-claude",
                format!("Connect {}", Agent::Claude.label()),
                !busy,
                Tone::Plain,
                p,
                cx,
                Step::Connect(Agent::Claude),
            ),
            go(
                "welcome-connect-codex",
                format!("Connect {}", Agent::Codex.label()),
                !busy,
                Tone::Plain,
                p,
                cx,
                Step::Connect(Agent::Codex),
            ),
            go(
                "welcome-own-assistant",
                "I'll use my own assistant".into(),
                !busy,
                Tone::Plain,
                p,
                cx,
                Step::OwnAssistant,
            ),
        ]));
    }
    let step4 = card(
        4,
        "An assistant to keep them",
        w.agents.iter().any(|(_, r)| r.is_ok()),
        have_books && now == 4,
        p,
        b4,
    );

    let open = have_books.then(|| {
        row(vec![go(
            "welcome-open",
            if w.practice {
                format!("{} Open the practice company", icon::BOOK_OPEN)
            } else {
                format!("{} Open the books", icon::BOOK_OPEN)
            },
            !busy,
            Tone::Accent,
            p,
            cx,
            Step::Open,
        )])
    });
    let said = if let Some((what, _, _)) = &w.job {
        Some(text(format!("{what}…"), p))
    } else {
        w.said.as_ref().map(|s| match s {
            Ok(lines) => text(lines.join(" "), p),
            Err(why) => div()
                .text_size(px(13.5))
                .text_color(p.warning)
                .child(format!("{} {why}", icon::WARNING))
                .into_any_element(),
        })
    };
    let said = said.map(|s| {
        div()
            .id("welcome-said")
            .debug_selector(|| "welcome-said".into())
            .role(Role::Status)
            .child(s)
            .into_any_element()
    });

    div()
        .id("welcome")
        .debug_selector(|| "welcome".to_string())
        .role(Role::Main)
        .aria_label("Welcome to Wanderbooks")
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .child(
            div()
                .w_full()
                .max_w(px(640.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .pt(px(16.0))
                .child(div().text_size(px(28.0)).font_weight(FontWeight::BOLD).child("Welcome to Wanderbooks"))
                .child(text("Your company's books, kept by an assistant and checked by you. A few short steps; nothing here needs a terminal.", p))
                .child(div().h(px(8.0)))
                .child(step1)
                .child(step2)
                .child(step3)
                .child(step4)
                .children(open)
                .children(said),
        )
        .into_any_element()
}
