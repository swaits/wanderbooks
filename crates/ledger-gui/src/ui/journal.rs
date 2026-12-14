//! The Journal page, drawn natively: every event, newest first, as
//! recorded (the audit trail), searchable, with the entry-building steps
//! hidden on request, paged; an event opens beside the list (or in its
//! place, narrow) with its type, times, hashes, where it points, and its
//! payload. The sentences and filtering are pages/journal.rs's (`rows`,
//! `event_for`, `own_hash`, `route_name`).

use super::accounts::copy_chip;
use super::app::WbApp;
use super::kit::{self, Tone};
use super::page::PageCx;
use super::theme::mono_font;
use super::transactions::{Flash, Search, highlight, query, search_field};
use crate::fmt;
use crate::nav::Route;
use crate::pages::journal::{event_for, own_hash, route_name, rows};
use egui_phosphor::regular as icon;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement, Role,
    SharedString, StatefulInteractiveElement, Styled, div, px,
};

/// Events drawn at first, and added by each "Show more".
pub const PAGE: usize = 200;

/// Wider than this, an open event sits beside the list.
const SPLIT_MIN: f32 = 900.0;

/// The Journal page's state, per tab.
#[derive(Default)]
pub struct State {
    pub search: Option<Entity<super::input::TextField>>,
    /// Hide the entry-building steps (drafted, a line added).
    pub hide_steps: bool,
    /// Pages shown past the first.
    pub more: usize,
    /// The new-event highlight's timer.
    flash: Flash,
}

/// The Journal (`Route::Journal`), or an event beside it
/// (`Route::JournalEvent`).
pub fn render(pc: &PageCx<'_>, selected: Option<u64>, cx: &mut Context<WbApp>) -> AnyElement {
    let found = selected.and_then(|seq| pc.books.history.get(seq.checked_sub(1)? as usize));
    match (found, selected) {
        (Some(_), Some(seq)) if pc.width >= SPLIT_MIN => {
            let w = 480.0_f32.min(pc.width * 0.5);
            div()
                .id("journal-split")
                .debug_selector(|| "journal-split".to_string())
                .w_full()
                .flex()
                .flex_row()
                .items_start()
                .gap(px(16.0))
                .child(div().flex_1().min_w(px(0.0)).child(list(
                    pc,
                    selected,
                    pc.width - w - 16.0,
                    cx,
                )))
                .child(div().w(px(w)).flex_shrink_0().child(detail(pc, seq, cx)))
                .into_any_element()
        }
        (Some(_), Some(seq)) => detail(pc, seq, cx),
        (_, Some(seq)) => kit::card(&pc.p)
            .id("no-event")
            .debug_selector(|| "no-event".to_string())
            .child(kit::empty(
                icon::EMPTY,
                &format!("No journal line {seq}"),
                "It isn't in these books' journal.",
                &pc.p,
            ))
            .into_any_element(),
        _ => list(pc, None, pc.width, cx),
    }
}

fn list(pc: &PageCx<'_>, selected: Option<u64>, width: f32, cx: &mut Context<WbApp>) -> AnyElement {
    let b = pc.books;
    let p = pc.p;
    let st = &pc.state.journal;
    let q = query(st.search.as_ref(), cx);
    let rows = rows(b, &q, st.hide_steps);
    let hide = st.hide_steps;
    let search = search_field(
        st.search.as_ref(),
        Search {
            initial: |_| None,
            id: "journal-search",
            label: "Filter events",
            hint: "Filter events",
            slot: |s| &mut s.journal.search,
            typed: |s| s.journal.more = 0,
        },
        (width - 2.0).clamp(160.0, 320.0),
        &p,
        cx,
    );
    let toggle = div()
        .id("journal-hide-steps")
        .debug_selector(|| "journal-hide-steps".to_string())
        .role(Role::CheckBox)
        .aria_label("Hide entry-building steps")
        .aria_toggled(hide.into())
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .min_h(px(32.0))
        .cursor_pointer()
        .on_click(cx.listener(|this, _, _, cx| {
            if let Some(t) = this.tab_mut() {
                t.pages.journal.hide_steps = !t.pages.journal.hide_steps;
                t.pages.journal.more = 0;
            }
            cx.notify();
        }))
        .child(kit::icon(
            if hide {
                icon::CHECK_SQUARE
            } else {
                icon::SQUARE
            },
            16.0,
            if hide { p.accent } else { p.muted },
        ))
        .child(
            div()
                .text_size(px(13.0))
                .text_color(p.text)
                .child("Hide entry-building steps"),
        );
    let page = div()
        .id("journal")
        .debug_selector(|| "journal".to_string())
        .role(Role::Region)
        .aria_label("Journal")
        .w_full()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(kit::page_lead("Journal", pc.narrow, &p))
        .child(div().text_size(px(13.0)).text_color(p.muted).child(format!(
            "Every change to the books, in order: {} events, each hash-chained to the one before. Nothing is ever edited or deleted; corrections are new events.",
            b.history.len()
        )))
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(12.0))
                .child(search)
                .child(toggle),
        );
    if rows.is_empty() {
        return page
            .child(kit::card(&p).child(kit::empty(
                icon::MAGNIFYING_GLASS,
                "No matching events",
                "Try a different filter.",
                &p,
            )))
            .into_any_element();
    }
    let shown = (PAGE * (st.more + 1)).min(rows.len());
    let show_ts = width >= 560.0;
    let hover = p.hover;
    let mut list = div()
        .id("journal-rows")
        .debug_selector(|| "journal-rows".to_string())
        .role(Role::List)
        .aria_label(format!("{} shown of {}", shown, rows.len()))
        .flex()
        .flex_col();
    for (line, ev) in &rows[..shown] {
        let seq = line.seq;
        let on = selected == Some(seq);
        let fresh = !on && seq > b.fresh_from_seq && pc.state.journal.flash.on(b, cx);
        list = list.child(
            div()
                .id(("journal-row", seq as usize))
                .relative()
                .debug_selector(move || format!("journal-row-{seq}"))
                .role(Role::ListItem)
                .aria_label(format!("Event {seq}: {}", ev.text))
                .w_full()
                .min_h(px(34.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .px(px(8.0))
                .rounded(px(6.0))
                .when(on, |d| d.bg(p.selected))
                .when(!on, |d| d.hover(move |s| s.bg(hover)))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| this.go(Route::JournalEvent(seq), cx)))
                .children(fresh.then(|| highlight("journal", seq, p.new_highlight)))
                .child(
                    div()
                        .w(px(40.0))
                        .flex_shrink_0()
                        .text_size(px(12.0))
                        .text_color(p.faint)
                        .child(seq.to_string()),
                )
                .child(kit::icon(ev.icon, 15.0, p.muted).flex_shrink_0())
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .overflow_x_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(px(13.0))
                        .text_color(p.text)
                        .child(ev.text.clone()),
                )
                .when(show_ts, |d| {
                    d.child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(12.0))
                            .text_color(p.faint)
                            .child(fmt::timestamp(&line.ts)),
                    )
                }),
        );
    }
    let mut card = kit::card(&p).child(list);
    if shown < rows.len() {
        let left = rows.len() - shown;
        card = card.child(div().pt(px(8.0)).child(kit::button(
            "journal-more",
            format!("Show {} more of {left}", PAGE.min(left)),
            Tone::Plain,
            &p,
            cx.listener(|this, _, _, cx| {
                if let Some(t) = this.tab_mut() {
                    t.pages.journal.more += 1;
                }
                cx.notify();
            }),
        )));
    }
    page.child(card).into_any_element()
}

/// One event: what it says, its facts and hashes, where it points, and
/// its payload as recorded.
fn detail(pc: &PageCx<'_>, seq: u64, cx: &mut Context<WbApp>) -> AnyElement {
    let b = pc.books;
    let p = pc.p;
    let Some((line, standing)) = b.history.get(seq.saturating_sub(1) as usize) else {
        return div().into_any_element();
    };
    let ev = event_for(b, line, *standing);
    let fact = |k: &str, v: String| {
        div()
            .flex()
            .flex_row()
            .gap(px(12.0))
            .child(
                div()
                    .w(px(90.0))
                    .flex_shrink_0()
                    .text_size(px(12.5))
                    .text_color(p.muted)
                    .child(k.to_string()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .text_size(px(12.5))
                    .text_color(p.text)
                    .child(v),
            )
    };
    let own = own_hash(line);
    let mut d = kit::card(&p)
        .id("journal-event")
        .debug_selector(|| "journal-event".to_string())
        .role(Role::Region)
        .aria_label(format!("Event {seq}"))
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .child(
                    div()
                        .flex_1()
                        .text_size(px(12.5))
                        .text_color(p.muted)
                        .child(format!("Event {seq}")),
                )
                .child(kit::icon_button(
                    "journal-event-close",
                    icon::X,
                    "Close",
                    true,
                    &p,
                    cx.listener(|this, _, _, cx| this.go(Route::Journal, cx)),
                )),
        )
        .child(
            div()
                .id("journal-event-title")
                .role(Role::Heading)
                .aria_level(2)
                .text_size(px(17.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text)
                .child(ev.text.clone()),
        );
    if let Some(note) = standing.note() {
        d = d.child(fact("Counts", note.to_string()));
    }
    d = d
        .child(fact("Type", line.line_type.clone()))
        .child(fact("Recorded", fmt::timestamp(&line.ts)))
        .child(fact("Previous", line.prev.clone()))
        .child(fact("This hash", own.clone()))
        .child(copy_chip(
            &format!("event-{seq}-hash"),
            "Copy hash",
            own,
            &pc.state.accounts,
            &p,
            cx,
        ));
    for (i, r) in ev.route.iter().chain(&ev.also).enumerate() {
        let to = r.clone();
        d = d.child(kit::button(
            SharedString::from(format!("journal-open-{i}")),
            format!("Open {}", route_name(b, r)),
            Tone::Plain,
            &p,
            cx.listener(move |this, _, _, cx| this.go(to.clone(), cx)),
        ));
    }
    let json = serde_json::to_string_pretty(&line.payload).unwrap_or_default();
    d.child(
        div()
            .pt(px(8.0))
            .text_size(px(13.0))
            .font_weight(FontWeight::SEMIBOLD)
            .child("Payload"),
    )
    .child(
        div()
            .id("journal-payload")
            .debug_selector(|| "journal-payload".to_string())
            .role(Role::Group)
            .aria_label("Payload")
            .p(px(10.0))
            .rounded(px(8.0))
            .bg(p.hover)
            .font(mono_font())
            .text_size(px(12.0))
            .text_color(p.text)
            .child(json),
    )
    .into_any_element()
}
