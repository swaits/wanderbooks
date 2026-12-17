//! One entry, drawn natively: what it is (status, origin, parties,
//! reversals, its asset), its facts, every line with its totals, the
//! invoice or bill it records, its receipts and documents, and every
//! journal event that touched it. The numbers are pages/entry.rs's
//! (`line_totals`, `share_text`, `document_of`); nothing is summed here.

use super::accounts::copy_chip;
use super::app::WbApp;
use super::documents::{preview, subject_chip};
use super::kit;
use super::page::PageCx;
use super::theme::Palette;
use crate::books::{Books, EntryInfo};
use crate::fmt;
use crate::icons as icon;
use crate::nav::Route;
use crate::pages::entry::{
    attachment_facts, attachments_of, attachments_title, class_names, document_of, line_totals,
    linked_elsewhere, no_attachments_text, recorded_and_posted, reimbursement_notes, share_text,
};
use crate::pages::journal::describe_any;
use crate::pages::parties::{party_icon, roles_text};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, Context, Div, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement,
    Role, SharedString, StatefulInteractiveElement, Styled, div, px,
};
use ledger_core::{EntryStatus, Side};

/// A section's small capital title.
fn section(title: &str, p: &Palette) -> Div {
    div()
        .pt(px(10.0))
        .text_size(px(11.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(p.faint)
        .child(title.to_uppercase())
}

/// A key and its value.
fn fact(k: &str, v: impl IntoElement, p: &Palette) -> Div {
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap(px(12.0))
        .items_center()
        .child(
            div()
                .w(px(80.0))
                .flex_shrink_0()
                .text_size(px(12.5))
                .text_color(p.muted)
                .child(k.to_string()),
        )
        .child(div().min_w(px(0.0)).text_size(px(13.0)).child(v))
}

/// An amount column cell.
fn amt(text: String, w: f32, color: Hsla, strong: bool) -> Div {
    div()
        .w(px(w))
        .flex_shrink_0()
        .text_right()
        .whitespace_nowrap()
        .text_size(px(13.0))
        .when(strong, |d| d.font_weight(FontWeight::SEMIBOLD))
        .text_color(color)
        .child(text)
}

/// The entry `e`, `width` wide. Its close button goes back to the list.
pub fn detail(pc: &PageCx<'_>, e: &EntryInfo, width: f32, cx: &mut Context<WbApp>) -> AnyElement {
    let b: &Books = pc.books;
    let p = pc.p;
    let id = e.id;
    let copied = &pc.state.accounts;
    let mut d = kit::card(&p)
        .id("entry")
        .debug_selector(|| "entry".to_string())
        .role(Role::Region)
        .aria_label(format!("Entry #{id}"))
        .flex()
        .flex_col()
        .gap(px(6.0));
    let Some(entry) = b.ledger.get_entry(id) else {
        return d.into_any_element();
    };
    d = d.child(
        div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(p.muted)
                    .child(format!("Entry #{id}")),
            )
            .child(copy_chip(
                &format!("entry-{id}-number"),
                "Copy number",
                format!("#{id}"),
                copied,
                &p,
                cx,
            ))
            .child(div().flex_1())
            .child(kit::icon_button(
                "entry-close",
                icon::X,
                "Close",
                true,
                &p,
                cx.listener(|this, _, _, cx| this.go(Route::Transactions, cx)),
            )),
    );
    d = d.child(
        div()
            .id("entry-title")
            .role(Role::Heading)
            .aria_level(2)
            .text_size(px(21.0))
            .font_weight(FontWeight::BOLD)
            .text_color(p.text)
            .child(e.description.clone()),
    );
    let mut pills = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap(px(6.0))
        .child(match e.status {
            EntryStatus::Posted => kit::pill("Posted", p.positive, p.positive_soft),
            EntryStatus::Draft => kit::pill("Draft — not in any report", p.warning, p.warning_soft),
        })
        .child(kit::pill(e.origin, p.muted, p.hover));
    if let Some(v) = &e.vendor
        && e.parties.is_empty()
    {
        pills = pills.child(kit::pill(v.clone(), p.muted, p.hover));
    }
    if e.missing_receipt {
        pills = pills.child(kit::pill("Missing receipt", p.negative, p.negative_soft));
    }
    d = d.child(pills);
    for (key, label, to) in [
        (
            "entry-reverses",
            e.reversal_of.map(|o| format!("Reverses #{o}")),
            e.reversal_of,
        ),
        (
            "entry-reversed-by",
            e.reversed_by.map(|r| format!("Reversed by #{r}")),
            e.reversed_by,
        ),
    ] {
        if let (Some(label), Some(to)) = (label, to) {
            d = d.child(kit::link(
                key,
                label,
                &p,
                cx.listener(move |this, _, _, cx| this.go(Route::Entry(to), cx)),
            ));
        }
    }
    let several = e.parties.len() > 1;
    for share in &e.parties {
        let Some(party) = b.ledger.get_party(share.id) else {
            continue;
        };
        let mut text = party.label().to_string();
        let what = share_text(share, several, e.reversal_of);
        if !what.is_empty() {
            text.push_str(&format!(" · {what}"));
        }
        let pid = party.id;
        d = d.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(kit::icon(party_icon(party), 14.0, p.accent))
                .child(
                    kit::link(
                        SharedString::from(format!("entry-party-{pid}")),
                        text,
                        &p,
                        cx.listener(move |this, _, _, cx| this.go(Route::Party(pid), cx)),
                    )
                    .aria_description(format!(
                        "{} this entry is with ({}): open them",
                        if several {
                            "One of the parties"
                        } else {
                            "The party"
                        },
                        roles_text(party).to_lowercase()
                    )),
                ),
        );
    }
    if several && e.parties.iter().any(|x| x.resolved.is_none()) {
        d = d.child(
            div()
                .text_size(px(12.5))
                .text_color(p.negative)
                .child("The parties' shares don't add up to what this entry moved"),
        );
    }
    if e.parties.is_empty()
        && let Some(why) = b.ledger.entry_no_party(id)
    {
        let text = format!("No counterparty: {why}");
        d = d.child(
            div()
                .id("entry-no-party")
                .debug_selector(|| "entry-no-party".to_string())
                .role(Role::Note)
                .aria_label(text.clone())
                .aria_description("Marked as having no counterparty (entry.no_party)")
                .text_size(px(12.5))
                .text_color(p.muted)
                .child(text),
        );
    }
    if let Some(&asset) = b.entry_assets.get(&id) {
        d = d.child(
            kit::link(
                "entry-asset",
                b.asset_label(asset),
                &p,
                cx.listener(move |this, _, _, cx| this.go(Route::Asset(asset), cx)),
            )
            .aria_description("Open this fixed asset"),
        );
    }

    // Facts.
    let (created, posted) = recorded_and_posted(b, e);
    let amount = fmt::dollars_or(e.amount);
    let mut facts = div()
        .id("entry-facts")
        .debug_selector(|| "entry-facts".to_string())
        .pt(px(10.0))
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(fact("Date", fmt::date(e.date), &p))
        .child(fact(
            "Amount",
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .id("entry-amount")
                        .debug_selector(|| "entry-amount".to_string())
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(amount.clone()),
                )
                .child(copy_chip(
                    &format!("entry-{id}-amount"),
                    "Copy",
                    fmt::plain(&amount).unwrap_or_default(),
                    copied,
                    &p,
                    cx,
                )),
            &p,
        ));
    if let Some(c) = created {
        facts = facts.child(fact("Recorded", c, &p));
    }
    if e.status == EntryStatus::Posted
        && let Some(t) = posted
    {
        facts = facts.child(fact("Posted", t, &p));
    }
    d = d.child(facts);

    // Lines.
    let amt_w = ((width - 26.0) * 0.25).clamp(64.0, 104.0);
    let classes = class_names(b);
    let mut lines = div()
        .id("entry-lines")
        .debug_selector(|| "entry-lines".to_string())
        .role(Role::Table)
        .aria_label("Lines")
        .w_full()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .px(px(12.0))
        .py(px(8.0))
        .rounded(px(10.0))
        .border_1()
        .border_color(p.border)
        .child(
            div()
                .flex()
                .flex_row()
                .gap(px(8.0))
                .text_size(px(12.0))
                .text_color(p.muted)
                .child(div().flex_1().child("Account"))
                .child(amt("Debit".into(), amt_w, p.muted, false))
                .child(amt("Credit".into(), amt_w, p.muted, false)),
        );
    for (i, line) in entry.lines().iter().enumerate() {
        let a = fmt::money(line.amount.amount);
        let (dr, cr) = match line.side {
            Side::Debit => (a, String::new()),
            Side::Credit => (String::new(), a),
        };
        let account = line.account;
        let mut name = div()
            .flex_1()
            .min_w(px(0.0))
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(6.0))
            .child(
                kit::link(
                    SharedString::from(format!("entry-line-{i}-account")),
                    b.account_label(account),
                    &p,
                    cx.listener(move |this, _, _, cx| this.go(Route::Account(account), cx)),
                )
                .tooltip(super::navigation::text_tooltip(b.account_label(account), p))
                .max_w_full()
                .min_w(px(0.0))
                .truncate()
                .text_size(px(13.5)),
            );
        if let Some(c) = line.class_id
            && let Some(n) = classes.get(&c)
        {
            name = name.child(
                kit::link(
                    SharedString::from(format!("entry-line-{i}-project")),
                    n.clone(),
                    &p,
                    cx.listener(move |this, _, _, cx| this.go(Route::Project(c), cx)),
                )
                .tooltip(super::navigation::text_tooltip(n.clone(), p))
                .max_w_full()
                .min_w(px(0.0))
                .truncate()
                .text_size(px(11.5))
                .text_color(p.muted)
                .aria_description("Open this project"),
            );
        }
        if let (Some(cur), Some(fa)) = (&line.foreign_currency, line.foreign_amount) {
            name = name.child(div().text_size(px(11.5)).text_color(p.muted).child(format!(
                "{} {}",
                fmt::money(fa),
                cur.code()
            )));
        }
        lines = lines.child(
            div()
                .id(("entry-line", i))
                .debug_selector(move || format!("entry-line-{i}"))
                .role(Role::Row)
                .aria_label(format!(
                    "{}, {}{}",
                    b.account_label(account),
                    if dr.is_empty() { "credit " } else { "debit " },
                    if dr.is_empty() { &cr } else { &dr }
                ))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(name)
                .child(amt(dr, amt_w, p.text, false))
                .child(amt(cr, amt_w, p.text, false)),
        );
    }
    let (dr, cr) = line_totals(entry);
    let totalled = dr.is_some() && cr.is_some();
    let balanced = totalled && dr == cr;
    let state = if balanced {
        "✓ Balanced"
    } else if totalled {
        "Out of balance"
    } else {
        "Too large to total"
    };
    lines = lines.child(kit::rule(&p)).child(
        div()
            .id("entry-totals")
            .debug_selector(|| "entry-totals".to_string())
            .role(Role::Row)
            .aria_label(format!(
                "{state}, debits {}, credits {}",
                fmt::money_or(dr),
                fmt::money_or(cr)
            ))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .flex_1()
                    .text_size(px(12.0))
                    .text_color(if balanced { p.positive } else { p.negative })
                    .child(state),
            )
            .child(amt(fmt::money_or(dr), amt_w, p.text, true))
            .child(amt(fmt::money_or(cr), amt_w, p.text, true)),
    );
    d = d.child(section("Lines", &p)).child(lines);

    // What members paid, what was repaid, what is still owed (WB-ledger-15):
    // read from the report built with the picture, never recomputed here.
    let notes = reimbursement_notes(b, id);
    if !notes.is_empty() {
        let mut r = div()
            .id("entry-reimbursement")
            .debug_selector(|| "entry-reimbursement".to_string())
            .role(Role::Group)
            .aria_label("Reimbursement")
            .w_full()
            .flex()
            .flex_col()
            .gap(px(3.0))
            .px(px(12.0))
            .py(px(8.0))
            .rounded(px(10.0))
            .border_1()
            .border_color(p.border);
        for (i, n) in notes.into_iter().enumerate() {
            let color = if n.warn {
                p.warning
            } else if n.head {
                p.text
            } else {
                p.muted
            };
            let line = match n.to {
                Some(to) => kit::link(
                    SharedString::from(format!("entry-reimbursement-{i}")),
                    n.text,
                    &p,
                    cx.listener(move |this, _, _, cx| this.go(Route::Entry(to), cx)),
                )
                .into_any_element(),
                None => div()
                    .id(("entry-reimbursement-line", i))
                    .debug_selector(move || format!("entry-reimbursement-{i}"))
                    .role(Role::Note)
                    .aria_label(n.text.clone())
                    .min_w(px(0.0))
                    .text_size(px(if n.head { 13.0 } else { 12.5 }))
                    .when(n.head, |d| d.font_weight(FontWeight::SEMIBOLD))
                    .text_color(color)
                    .child(n.text)
                    .into_any_element(),
            };
            r = r.child(div().min_w(px(0.0)).child(line));
        }
        d = d.child(section("Reimbursement", &p)).child(r);
    }

    // The invoice or bill it records (BS-statement-5 statement 6).
    if let Some(doc) = document_of(b, id) {
        let mut t = div()
            .id("entry-document")
            .debug_selector(|| "entry-document".to_string())
            .role(Role::Table)
            .aria_label(doc.title.clone())
            .flex()
            .flex_col()
            .gap(px(4.0))
            .px(px(12.0))
            .py(px(8.0))
            .rounded(px(10.0))
            .border_1()
            .border_color(p.border)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .text_size(px(12.0))
                    .text_color(p.muted)
                    .child(div().flex_1().child("Line"))
                    .child(amt("Amount".into(), amt_w, p.muted, false)),
            );
        for (i, l) in doc.lines.iter().enumerate() {
            let mut name = div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(px(6.0))
                .child(
                    div()
                        .id(SharedString::from(format!("entry-doc-{i}-desc")))
                        .role(Role::Note)
                        .aria_label(l.description.clone())
                        .text_size(px(13.5))
                        .text_color(p.text)
                        .child(l.description.clone()),
                );
            if let Some(c) = l.class_id
                && let Some(n) = classes.get(&c)
            {
                name = name.child(
                    kit::link(
                        SharedString::from(format!("entry-doc-{i}-project")),
                        n.clone(),
                        &p,
                        cx.listener(move |this, _, _, cx| this.go(Route::Project(c), cx)),
                    )
                    .text_size(px(11.5))
                    .text_color(p.muted),
                );
            }
            t = t.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .child(name)
                    .child(amt(fmt::money(l.amount), amt_w, p.text, false)),
            );
        }
        d = d.child(section(&doc.title, &p)).child(t);
    }

    // Receipts and documents.
    let files = attachments_of(b, id);
    d = d.child(section(attachments_title(files.len()), &p));
    if files.is_empty() {
        d = d.child(
            div()
                .id("entry-no-receipt")
                .debug_selector(|| "entry-no-receipt".to_string())
                .text_size(px(12.5))
                .text_color(if e.missing_receipt {
                    p.negative
                } else {
                    p.muted
                })
                .child(no_attachments_text(b, e)),
        );
    }
    for a in files {
        let aid = a.id;
        let elsewhere = linked_elsewhere(b, a, id);
        let mut f = div()
            .id(("entry-file", aid as usize))
            .debug_selector(move || format!("entry-file-{aid}"))
            .role(Role::Group)
            .aria_label(a.file_name.clone())
            .flex()
            .flex_col()
            .gap(px(3.0));
        if !elsewhere.is_empty() {
            let mut chips = div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(p.faint)
                        .child("Linked to"),
                );
            for (j, s) in elsewhere.into_iter().enumerate() {
                chips = chips.child(subject_chip(
                    b,
                    s,
                    &format!("entry-file-{aid}-link-{j}"),
                    &p,
                    cx,
                ));
            }
            f = f.child(chips);
        }
        f = f
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(kit::icon(
                        if a.mime_type == "application/pdf" {
                            icon::FILE_PDF
                        } else {
                            icon::FILE_IMAGE
                        },
                        18.0,
                        p.muted,
                    ))
                    .child(
                        kit::link(
                            SharedString::from(format!("entry-file-{aid}-open")),
                            a.file_name.clone(),
                            &p,
                            cx.listener(move |this, _, _, cx| this.go(Route::Document(aid), cx)),
                        )
                        .font_weight(FontWeight::SEMIBOLD),
                    ),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(p.muted)
                    .child(attachment_facts(a)),
            );
        if let Some(when) = &a.withdrawn_at {
            f = f.child(kit::pill(
                format!(
                    "Withdrawn {}: {}",
                    fmt::timestamp(when),
                    a.withdrawn_reason.as_deref().unwrap_or("")
                ),
                p.warning,
                p.warning_soft,
            ));
        }
        if let Some(desc) = &a.description {
            f = f.child(
                div()
                    .id(SharedString::from(format!("entry-file-{aid}-desc")))
                    .role(Role::Note)
                    .aria_label(desc.clone())
                    .text_size(px(12.5))
                    .text_color(p.muted)
                    .child(desc.clone()),
            );
        }
        // The file itself, within the card's and its frame's padding.
        f = f.child(
            div()
                .w_full()
                .p(px(8.0))
                .rounded(px(6.0))
                .border_1()
                .border_color(p.border)
                .child(preview(
                    pc,
                    a,
                    &format!("entry-file-{aid}"),
                    (width - 52.0).max(1.0),
                )),
        );
        d = d.child(f);
    }

    // History.
    let mut history = div()
        .id("entry-history")
        .debug_selector(|| "entry-history".to_string())
        .role(Role::List)
        .aria_label("History")
        .flex()
        .flex_col()
        .gap(px(4.0));
    for &i in &e.events {
        let line = &b.journal[i];
        let ev = describe_any(b, line);
        let seq = line.seq;
        history = history.child(
            div()
                .flex()
                .flex_row()
                .items_start()
                .gap(px(8.0))
                .child(kit::icon(ev.icon, 14.0, p.muted))
                .child(
                    div()
                        .min_w(px(0.0))
                        .flex_1()
                        .flex()
                        .flex_col()
                        .child(
                            kit::link(
                                SharedString::from(format!("entry-event-{seq}")),
                                ev.text.clone(),
                                &p,
                                cx.listener(move |this, _, _, cx| {
                                    this.go(Route::JournalEvent(seq), cx)
                                }),
                            )
                            .max_w_full()
                            .min_w(px(0.0))
                            .truncate()
                            .tooltip(super::navigation::text_tooltip(ev.text, p))
                            .text_color(p.text),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(p.faint)
                                .child(format!("event {seq} · {}", fmt::timestamp(&line.ts))),
                        ),
                ),
        );
    }
    d.child(section("History", &p))
        .child(history)
        .into_any_element()
}
