//! A member's capital account statement, drawn natively, for the party
//! page: the partner capital statement (opening, contributions of cash
//! and property, share of net income, distributions, closing), their
//! share, and their part of what the company owes the members jointly.
//! Every number is [`CapitalStatement`]'s; the net change is
//! pages/capital.rs's `net_change`. The party page calls [`card`].

use super::app::WbApp;
use super::kit;
use super::theme::Palette;
use crate::books::{Books, CapitalStatement};
use crate::fmt;
use crate::nav::Route;
use crate::pages::accounts::RegisterRange;
use crate::pages::capital::{income_not_closed, kind_label, net_change, percent};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, Context, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement, Role,
    SharedString, StatefulInteractiveElement, Styled, div, px,
};
use ledger_core::money::neg;

/// The amount columns' width.
const COL: f32 = 120.0;

/// The capital card's state, per tab.
#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct State {
    /// The list of capital entries is open.
    pub entries_open: bool,
}

/// One statement row: an indented label, an amount column and a total
/// column (exact figures, right-aligned); `strong` for balances.
fn line(
    label: String,
    indent: f32,
    amount: Option<String>,
    total: Option<String>,
    strong: bool,
    p: &Palette,
) -> impl IntoElement {
    let weight = if strong {
        FontWeight::SEMIBOLD
    } else {
        FontWeight::NORMAL
    };
    let cell = |t: Option<String>| {
        div()
            .w(px(COL))
            .flex_shrink_0()
            .text_right()
            .whitespace_nowrap()
            .font_weight(weight)
            .child(t.unwrap_or_default())
    };
    let aria: SharedString = [Some(label.clone()), amount.clone(), total.clone()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(", ")
        .into();
    div()
        .id(SharedString::from(format!("capital-line-{label}")))
        .role(Role::Row)
        .aria_label(aria)
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .text_size(px(13.5))
        .text_color(p.text)
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .pl(px(indent))
                .font_weight(weight)
                .child(label),
        )
        .child(cell(amount))
        .child(cell(total))
}

/// A short rule over the amount (or total) column; `double` under a total.
fn underline(total_col: bool, double: bool, color: Hsla) -> impl IntoElement {
    let bar = || div().w(px(COL - 30.0)).h(px(1.0)).bg(color);
    div()
        .w_full()
        .flex()
        .flex_row()
        .justify_end()
        .when(!total_col, |d| d.pr(px(COL + 8.0)))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(bar())
                .when(double, |d| d.child(bar())),
        )
}

fn small(text: impl Into<SharedString>, color: Hsla) -> impl IntoElement {
    div()
        .text_size(px(12.0))
        .text_color(color)
        .child(text.into())
}

/// The member's capital account card. Its account link opens the
/// capital account's register on its default dates; each capital entry
/// opens that entry.
pub fn card(
    b: &Books,
    st: &CapitalStatement,
    name: &str,
    state: &State,
    p: &Palette,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let capital = st.capital;
    let open = kit::link(
        "capital-account-link",
        b.account_name(st.capital),
        p,
        cx.listener(move |this, _, _, cx| {
            if let Some(t) = this.tab_mut() {
                t.pages.account_range = RegisterRange::Default;
            }
            this.go(Route::Account(capital), cx);
        }),
    )
    .aria_description("Open the capital account's register");
    let amt = |d| Some(fmt::accounting(d));
    let head = div()
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(2.0))
        .child(
            div()
                .text_size(px(15.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text)
                .child(name.to_string()),
        )
        .child(small(
            format!(
                "Statement of partner's capital · {} – {}",
                fmt::date(st.span.0),
                fmt::date(st.span.1)
            ),
            p.muted,
        ))
        .children(st.files_jointly_with.as_ref().map(|j| {
            small(
                format!("Files a joint return with {j}: a K-1 each, both on one Form 1040"),
                p.muted,
            )
        }));
    let mut body = div()
        .id("capital-statement")
        .debug_selector(|| "capital-statement".to_string())
        .role(Role::Table)
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(head)
        .child(line(
            format!("Capital, {}", fmt::date(st.span.0)),
            0.0,
            None,
            Some(format!("${}", fmt::accounting(st.opening))),
            true,
            p,
        ))
        .child(small("Add", p.muted))
        .child(line(
            "Contributions of cash".into(),
            16.0,
            amt(st.contributions_cash),
            None,
            false,
            p,
        ))
        .child(line(
            "Contributions of property (at fair market value)".into(),
            16.0,
            amt(st.contributions_property),
            None,
            false,
            p,
        ))
        .child(line(
            format!("Share of net income ({})", percent(st.share)),
            16.0,
            amt(st.income_share),
            None,
            false,
            p,
        ))
        .child(small("Less", p.muted))
        .child(line(
            "Distributions".into(),
            16.0,
            Some(fmt::accounting(neg(st.distributions_taken))),
            None,
            false,
            p,
        ))
        .when(!st.other.is_zero(), |d| {
            d.child(line(
                "Other changes".into(),
                16.0,
                amt(st.other),
                None,
                false,
                p,
            ))
        })
        .child(underline(false, false, p.text))
        .child(line(
            "Net change in capital".into(),
            0.0,
            None,
            Some(fmt::accounting(net_change(st))),
            false,
            p,
        ))
        .child(underline(true, false, p.text))
        .child(line(
            format!("Capital, {}", fmt::date(st.span.1)),
            0.0,
            None,
            Some(format!("${}", fmt::accounting(st.closing))),
            true,
            p,
        ))
        .child(underline(true, true, p.text))
        .when(income_not_closed(st), |d| {
            d.child(small(
                "No period closed in this span: the share of net income is earned but not yet closed into the capital account.",
                p.faint,
            ))
        })
        .child(kit::rule(p))
        .child(line(
            "Share of profit, loss, and capital".into(),
            0.0,
            None,
            Some(percent(st.share)),
            false,
            p,
        ))
        .child(line(
            format!(
                "Owed to them on Due to Shareholders ({} of {})",
                percent(st.share),
                fmt::dollars(st.due_to_members)
            ),
            0.0,
            None,
            Some(fmt::dollars(st.owed_to_member)),
            false,
            p,
        ));
    if !st.lines.is_empty() {
        let label = format!(
            "{} in this span",
            fmt::count(st.lines.len(), "capital entry", "capital entries")
        );
        let opened = state.entries_open;
        body = body.child(
            kit::button(
                "capital-entries-toggle",
                format!("{} {label}", if opened { "▼" } else { "→" }),
                kit::Tone::Bare,
                p,
                cx.listener(|this, _, _, cx| {
                    if let Some(t) = this.tab_mut() {
                        t.pages.capital.entries_open = !t.pages.capital.entries_open;
                    }
                    cx.notify();
                }),
            )
            .aria_expanded(opened),
        );
        if opened {
            for (i, l) in st.lines.iter().enumerate() {
                let entry = l.entry;
                body = body.child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .child(small(fmt::date(l.date), p.muted))
                        .child(kit::link(
                            SharedString::from(format!("capital-entry-{i}")),
                            format!("#{} {}", l.entry, l.description),
                            p,
                            cx.listener(move |this, _, _, cx| this.go(Route::Entry(entry), cx)),
                        ))
                        .child(small(kind_label(l.kind), p.faint))
                        .child(div().flex_1())
                        .child(
                            div()
                                .w(px(COL))
                                .text_right()
                                .text_size(px(13.0))
                                .text_color(p.text)
                                .child(fmt::accounting(l.amount)),
                        ),
                );
            }
        }
    }
    kit::titled_card(
        "capital-card",
        p,
        "Capital account",
        Some(open.into_any_element()),
        body,
    )
    .into_any_element()
}
