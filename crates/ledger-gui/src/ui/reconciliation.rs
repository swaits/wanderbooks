//! A reconciliation, drawn natively: the account and date it reconciled
//! through, where it stands (current, superseded, voided), the statement
//! it agreed with, the lines it cleared, the lines outstanding then, its
//! documents and its history. Every number comes from pages/
//! reconciliation.rs's model (`lines`, `cleared_total`, `standing`,
//! `history`) and `Books`; this module lays it out.

use super::accounts::{cells_row, copy_chip, go_pick};
use super::app::WbApp;
use super::documents;
use super::kit;
use super::page::PageCx;
use super::theme::Palette;
use crate::fmt;
use crate::nav::Route;
use crate::pages::accounts::RegisterRange;
use crate::pages::reconciliation::{Line, Standing, cleared_total, history, lines, standing};
use egui_phosphor::regular as icon;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, Role,
    SharedString, StatefulInteractiveElement, Styled, div, px,
};
use ledger_store::Subject;
use rust_decimal::Decimal;

/// A fact: a label at the left, its value beside it.
fn fact(label: &'static str, value: AnyElement, p: &Palette) -> impl IntoElement {
    div()
        .w_full()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap(px(12.0))
        .items_center()
        .child(
            div()
                .w(px(150.0))
                .flex_shrink_0()
                .text_size(px(12.5))
                .text_color(p.muted)
                .child(label),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .text_size(px(13.5))
                .text_color(p.text)
                .child(value),
        )
}

fn text(t: impl Into<SharedString>) -> AnyElement {
    div().child(t.into()).into_any_element()
}

/// Open the reconciled account's register on its default dates.
fn open_account(this: &mut WbApp, id: u64, cx: &mut Context<WbApp>) {
    if let Some(t) = this.tab_mut() {
        t.pages.account_range = RegisterRange::Default;
    }
    this.go(Route::Account(id), cx);
}

/// The reconciliation page.
pub fn render(pc: &PageCx<'_>, id: u64, cx: &mut Context<WbApp>) -> AnyElement {
    let b = pc.books;
    let p = pc.p;
    let page = div()
        .id("reconciliation")
        .debug_selector(|| "reconciliation".to_string())
        .role(Role::Region)
        .w_full()
        .flex()
        .flex_col()
        .gap(px(14.0));
    let Some(r) = b.reconciliation(id) else {
        return page
            .child(
                kit::card(&p)
                    .id("reconciliation-missing")
                    .debug_selector(|| "reconciliation-missing".to_string())
                    .role(Role::Status)
                    .child(kit::empty(
                        icon::CHECK_SQUARE,
                        "No such reconciliation",
                        "It isn't in these books.",
                        &p,
                    )),
            )
            .into_any_element();
    };
    let account = r.account_id;
    let st_state = &pc.state.accounts;
    let title = format!(
        "{} reconciled through {}",
        b.account_name(account),
        fmt::date(r.statement_date)
    );
    let back = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(8.0))
        .child(kit::link(
            "reconciliation-account",
            format!("← {}", b.account_label(account)),
            &p,
            cx.listener(move |this, _, _, cx| open_account(this, account, cx)),
        ))
        .child(
            div()
                .text_size(px(12.5))
                .text_color(p.muted)
                .child(format!("· Reconciliation {id}")),
        )
        .child(copy_chip(
            "reconciliation-id",
            "Copy number",
            id.to_string(),
            st_state,
            &p,
            cx,
        ));
    let pill = match standing(b, r) {
        Standing::Current => kit::pill("✓ Current", p.positive, p.positive_soft),
        Standing::Superseded => kit::pill("Superseded by a later reconciliation", p.muted, p.hover),
        Standing::Voided(why) => kit::pill(format!("Voided: {why}"), p.warning, p.warning_soft),
    };
    let all = lines(b, r);
    let cleared: Vec<&Line> = all.iter().filter(|l| l.5).collect();
    let outstanding: Vec<&Line> = all.iter().filter(|l| !l.5).collect();
    let total = cleared_total(&cleared);
    let left = kit::titled_card(
        "reconciliation-facts",
        &p,
        "Reconciliation",
        None,
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(fact(
                "Account",
                kit::link(
                    "facts-account",
                    b.account_label(account),
                    &p,
                    cx.listener(move |this, _, _, cx| open_account(this, account, cx)),
                )
                .into_any_element(),
                &p,
            ))
            .child(fact("Through", text(fmt::date(r.statement_date)), &p))
            .child(fact(
                "Statement balance",
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .id("statement-balance")
                            .debug_selector(|| "statement-balance".to_string())
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(fmt::dollars(r.statement_balance)),
                    )
                    .child(copy_chip(
                        "statement-balance",
                        "Copy",
                        r.statement_balance.to_string(),
                        st_state,
                        &p,
                        cx,
                    ))
                    .into_any_element(),
                &p,
            ))
            .child(fact(
                "Cleared lines",
                div()
                    .id("cleared-summary")
                    .debug_selector(|| "cleared-summary".to_string())
                    .child(format!(
                        "{} totaling {}",
                        fmt::count(r.cleared.len(), "line", "lines"),
                        fmt::dollars(total)
                    ))
                    .into_any_element(),
                &p,
            ))
            .child(fact(
                "Books' balance then",
                text(fmt::dollars(b.balance_on(account, r.statement_date))),
                &p,
            ))
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(p.faint)
                    .child("Recorded only when the cleared lines agree with the statement to the cent. A reconciliation is never edited: a mistake is voided and redone."),
            ),
    )
    .into_any_element();
    let st = b.statement(r.attachment_id);
    let file = b.attachment(r.attachment_id).map_or_else(
        || format!("attachment {}", r.attachment_id),
        |a| a.file_name.clone(),
    );
    let doc = r.attachment_id;
    let mut right = div().flex().flex_col().gap(px(6.0));
    if let Some(st) = st {
        right = right
            .child(fact(
                "Period",
                text(format!(
                    "{} – {}",
                    fmt::date(st.period_start),
                    fmt::date(st.period_end)
                )),
                &p,
            ))
            .child(fact("Opening", text(fmt::dollars(st.opening_balance)), &p))
            .child(fact("Closing", text(fmt::dollars(st.closing_balance)), &p));
    }
    right = right.child(fact(
        "File",
        kit::link(
            "statement-file",
            file,
            &p,
            cx.listener(move |this, _, _, cx| this.go(Route::Document(doc), cx)),
        )
        .into_any_element(),
        &p,
    ));
    let right = kit::titled_card("reconciliation-statement", &p, "Statement", None, right)
        .into_any_element();
    let mut page = page
        .aria_label(title.clone())
        .child(back)
        .child(
            div()
                .id("reconciliation-title")
                .role(Role::Heading)
                .aria_level(1)
                .text_size(px(if pc.narrow { 20.0 } else { 26.0 }))
                .font_weight(FontWeight::BOLD)
                .text_color(p.text)
                .child(title),
        )
        .child(div().flex().flex_row().child(pill))
        .child(super::cash::split(
            "reconciliation-split",
            pc.width >= 860.0,
            left,
            right,
        ))
        .child(lines_card(
            "cleared",
            "Cleared lines",
            &cleared,
            "It cleared no lines (the account had no activity through this date).",
            pc,
            cx,
        ));
    if !outstanding.is_empty() {
        page = page
            .child(
                div()
                    .id("outstanding-notice")
                    .debug_selector(|| "outstanding-notice".to_string())
                    .role(Role::Note)
                    .w_full()
                    .p(px(12.0))
                    .rounded(px(10.0))
                    .bg(p.hover)
                    .text_size(px(13.0))
                    .text_color(p.text)
                    .child(format!(
                        "{} on the account through {} had not cleared the bank by this statement (outstanding then).",
                        fmt::count(outstanding.len(), "line", "lines"),
                        fmt::date(r.statement_date)
                    )),
            )
            .child(lines_card("outstanding", "Outstanding then", &outstanding, "", pc, cx));
    }
    page = page.child(documents::card(
        pc,
        "reconciliation-documents",
        "Documents",
        &[Subject::Reconciliation(id)],
        &[Subject::Reconciliation(id)],
        "No documents linked to it.",
        cx,
    ));
    let events = history(b, id);
    let routes: Vec<Route> = events.iter().map(|l| Route::JournalEvent(l.seq)).collect();
    let pick = go_pick(routes, cx);
    let hist = div()
        .flex()
        .flex_col()
        .children(events.iter().enumerate().map(|(i, line)| {
            let ev = crate::pages::journal::describe_any(b, line);
            cells_row(
                "history",
                i,
                vec![(ev.text.clone(), 0.0, false, p.text)],
                Some((
                    format!("event {} · {}", line.seq, fmt::timestamp(&line.ts)),
                    p.faint,
                )),
                false,
                &p,
                Some(pick.clone()),
            )
        }));
    page.child(kit::titled_card(
        "reconciliation-history",
        &p,
        "History",
        None,
        hist,
    ))
    .into_any_element()
}

/// A table of account lines, each opening its entry.
fn lines_card(
    id: &'static str,
    title: &'static str,
    rows: &[&Line],
    empty: &str,
    pc: &PageCx<'_>,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let p = pc.p;
    let count = (!rows.is_empty())
        .then(|| kit::pill(rows.len().to_string(), p.muted, p.hover).into_any_element());
    let body = if rows.is_empty() {
        div()
            .text_size(px(13.0))
            .text_color(p.muted)
            .child(empty.to_string())
            .into_any_element()
    } else {
        let narrow = pc.narrow;
        let (dw, ew, amt) = if narrow {
            (64.0, 52.0, 96.0)
        } else {
            (104.0, 70.0, 120.0)
        };
        let routes: Vec<Route> = rows.iter().map(|l| Route::Entry(l.0)).collect();
        let pick = go_pick(routes, cx);
        div()
            .flex()
            .flex_col()
            .child(cells_row(
                id,
                0,
                vec![
                    ("Date".into(), dw, false, p.muted),
                    ("Entry".into(), ew, false, p.muted),
                    ("Description".into(), 0.0, false, p.muted),
                    ("Amount".into(), amt, true, p.muted),
                ],
                None,
                true,
                &p,
                None,
            ))
            .children(
                rows.iter()
                    .enumerate()
                    .map(|(i, (e, _, date, desc, amount, _))| {
                        cells_row(
                            id,
                            i,
                            vec![
                                (
                                    if narrow {
                                        fmt::date_short(*date)
                                    } else {
                                        fmt::date(*date)
                                    },
                                    dw,
                                    false,
                                    p.muted,
                                ),
                                (format!("#{e}"), ew, false, p.muted),
                                (desc.clone(), 0.0, false, p.text),
                                (
                                    fmt::money(*amount),
                                    amt,
                                    true,
                                    if *amount < Decimal::ZERO {
                                        p.negative
                                    } else {
                                        p.text
                                    },
                                ),
                            ],
                            None,
                            false,
                            &p,
                            Some(pick.clone()),
                        )
                    }),
            )
            .into_any_element()
    };
    kit::titled_card(
        SharedString::from(format!("{id}-card")),
        &p,
        title,
        count,
        body,
    )
    .when(false, |d| d)
    .into_any_element()
}
