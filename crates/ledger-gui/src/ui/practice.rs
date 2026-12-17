//! The practice guide: a card on the Overview of a practice company (the
//! practice mark, crate::practice INVARIANT 1) that walks a first-time
//! person through the loop. It writes nothing: each button prepares a
//! request for the company's assistant (the dock when one runs, else the
//! clipboard), for the person to read and send.
//!
//! ```text
//! GOAL: a first-time person sees what to do next, and which company
//!       to use for the exercise.
//! SOURCE: crate::practice (INVARIANTS 1, 3, 4, 5).
//! INVARIANTS:
//!   1. Drawn only for a company the practice mark names.
//!   2. The marks are derived from the books ([`practice::next`]).
//!   3. A row's height does not depend on its mark or button label: the
//!      row wraps, it never clips.
//! ```

use super::app::WbApp;
use super::kit;
use super::page::PageCx;
use crate::icons as icon;
use crate::practice::{self, Step};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, Role,
    StatefulInteractiveElement, Styled, div, px,
};

/// The guide card.
pub fn card(pc: &PageCx<'_>, cx: &mut Context<WbApp>) -> AnyElement {
    let p = pc.p;
    let b = pc.books;
    let next = practice::next(b);
    let copied = pc.state.overview.practice_copied;
    let rows = Step::ALL.into_iter().enumerate().map(|(i, s)| {
        let done = next.is_none_or(|step| s < step);
        let current = next == Some(s);
        let (mark, color) = if done {
            (icon::CHECK_CIRCLE.to_string(), p.positive)
        } else {
            (
                format!("{}.", i + 1),
                if current { p.accent } else { p.faint },
            )
        };
        let button = kit::prompt_button(
            s.id(),
            s.action(),
            s.title(),
            s.prompt(),
            pc,
            copied == Some(s),
            move |this| {
                if let Some(t) = this.tab_mut() {
                    t.pages.overview.practice_copied = Some(s);
                }
            },
            cx,
        );
        div()
            .id(("practice-step", i))
            .debug_selector(move || format!("practice-step-{i}"))
            .role(Role::Group)
            .aria_label(format!(
                "Step {}: {}{}",
                i + 1,
                s.title(),
                if done { " (done)" } else { "" }
            ))
            .w_full()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .w(px(24.0))
                    .text_size(px(14.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color)
                    .when(done, |d| d.font(super::theme::icon_font()))
                    .child(mark),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(180.0))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child(s.title()),
                    )
                    .child(div().text_size(px(12.5)).text_color(p.muted).child(s.why())),
            )
            .child(button)
    });
    kit::card(&p)
        .id("practice-guide")
        .debug_selector(|| "practice-guide".to_string())
        .role(Role::Region)
        .aria_label("Practice company guide")
        .border_color(p.accent)
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(kit::pill("PRACTICE", p.accent, p.accent_soft))
                .child(kit::heading("Practice company", 2, &p)),
        )
        .child({
            let scope = practice::scope_line(&pc.book_label());
            let how = if pc.dock_active {
                "Review each request in the assistant panel, then send it."
            } else {
                "Copy each request and paste it into the assistant connected to this book."
            };
            let scope = format!("{scope} {how}");
            div()
                .id("practice-scope")
                .debug_selector(|| "practice-scope".to_string())
                .role(Role::Status)
                .aria_label(scope.clone())
                .text_size(px(13.5))
                .text_color(p.muted)
                .child(scope)
        })
        .children(rows)
        .into_any_element()
}
