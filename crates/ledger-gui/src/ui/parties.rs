//! Parties, drawn natively: the directory (search, role, archived,
//! period and sort filters) and one party completely (its money over a
//! period, a member's capital account, facts, W-9 and W-4, records,
//! projects, entries, history). Every number and filter is the egui
//! page's model (pages/parties.rs: `sorted`, `role_counts`, `w9_status`,
//! `tin_on_file`, `in_kind_text`) or [`Books`]'s; this module lays them
//! out. A taxpayer ID is never drawn past its last four: the full number
//! is read from the vault only when its copy button is clicked, straight
//! to the clipboard.

use super::app::WbApp;
use super::input::{TextField, TextFieldColors, TextFieldEvent};
use super::kit::{self, OnPick, Tone};
use super::page::PageCx;
use super::theme::Palette;
use crate::books::{Books, PartyFlow};
use crate::fmt;
use crate::nav::{ReportKind, Route};
use crate::pages::parties::{
    self as model, Sort, W9Status, in_kind_text, masked_tin, role_counts, role_label, roles_text,
    sorted, tin_on_file, w9_status,
};
use chrono::Datelike;
use egui_phosphor::regular as icon;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, AppContext, ClipboardItem, Context, Div, Entity, FontWeight, Hsla,
    InteractiveElement, IntoElement, ParentElement, Role as Aria, SharedString, Stateful,
    StatefulInteractiveElement, Styled, div, px,
};
use ledger_core::money::neg;
use ledger_core::{Party, PartyId, Role};
use rust_decimal::Decimal;
use std::rc::Rc;

/// The parties pages' state, per tab.
#[derive(Default)]
pub struct State {
    /// The directory's filters (the egui page's own model).
    pub filter: model::State,
    /// The search field, made the first time the directory is drawn.
    pub search: Option<Entity<TextField>>,
    /// The copy button that copied last (it says "Copied").
    pub copied: Option<SharedString>,
    /// Why the vault could not give a TIN, when it could not.
    pub tin_error: Option<String>,
}

// ---- pieces the parties and projects pages share ----

/// A filter chip: lit when `on`; its accessible label says so.
pub fn chip(
    id: impl Into<SharedString>,
    text: impl Into<SharedString>,
    on: bool,
    p: &Palette,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> Stateful<Div> {
    let text: SharedString = text.into();
    let aria = if on {
        format!("{text}, selected")
    } else {
        text.to_string()
    };
    kit::button(
        id,
        text,
        if on { Tone::Accent } else { Tone::Plain },
        p,
        on_click,
    )
    .rounded(px(999.0))
    .aria_label(aria)
}

/// A row of chips with a muted label in front.
pub fn chip_row(label: &str, glyph: &str, chips: Vec<AnyElement>, p: &Palette) -> Div {
    div()
        .w_full()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(6.0))
        .child(
            div()
                .flex()
                .flex_row()
                .gap(px(4.0))
                .items_center()
                .text_size(px(12.5))
                .text_color(p.muted)
                .child(kit::icon(glyph, 13.0, p.muted))
                .child(label.to_string()),
        )
        .children(chips)
}

/// A number tile that opens nothing: label, value, the line under it,
/// and how it is worked out (its accessible description).
pub fn tile(
    id: String,
    label: String,
    value: String,
    sub: Option<(String, Hsla)>,
    how: String,
    p: &Palette,
) -> AnyElement {
    div()
        .id(SharedString::from(id.clone()))
        .debug_selector(move || id.clone())
        .role(Aria::Group)
        .aria_label(format!("{label}: {value}"))
        .aria_description(how)
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(96.0))
        .p(px(14.0))
        .rounded(px(12.0))
        .bg(p.surface)
        .border_1()
        .border_color(p.border)
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(div().text_size(px(12.5)).text_color(p.muted).child(label))
        .child(
            div()
                .text_size(px(22.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text)
                .whitespace_nowrap()
                .overflow_x_hidden()
                .child(value),
        )
        .children(sub.map(|(t, c)| div().text_size(px(12.0)).text_color(c).child(t)))
        .into_any_element()
}

/// A facts card's row: a muted key, then its value.
pub fn fact(key: &str, value: impl IntoElement, p: &Palette) -> Div {
    div()
        .w_full()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap(px(12.0))
        .text_size(px(13.0))
        .child(
            div()
                .w(px(130.0))
                .flex_shrink_0()
                .text_color(p.muted)
                .child(key.to_string()),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .text_color(p.text)
                .child(value),
        )
}

/// A value that isn't recorded.
pub fn not_recorded(p: &Palette) -> Div {
    div().text_color(p.faint).child("not recorded")
}

/// Small muted text that wraps.
pub fn note(text: impl Into<SharedString>, p: &Palette) -> Div {
    div()
        .w_full()
        .text_size(px(11.5))
        .text_color(p.faint)
        .child(text.into())
}

/// A page's column of cards.
pub fn page_column(id: &'static str, label: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.to_string())
        .role(Aria::Region)
        .aria_label(label)
        .w_full()
        .flex()
        .flex_col()
        .gap(px(16.0))
}

/// Two cards side by side when wide, stacked when not.
pub fn pair(wide: bool, a: AnyElement, b: AnyElement) -> Div {
    div()
        .w_full()
        .flex()
        .gap(px(16.0))
        .when(wide, |d| d.flex_row().items_start())
        .when(!wide, |d| d.flex_col())
        .child(div().flex_1().min_w(px(0.0)).child(a))
        .child(div().flex_1().min_w(px(0.0)).child(b))
}

/// A copy button for `text`, saying "Copied" while it was the last one
/// clicked.
pub fn copy(
    id: &str,
    label: &str,
    text: String,
    state: &State,
    p: &Palette,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let sid: SharedString = id.to_string().into();
    let copied = state.copied.as_ref() == Some(&sid);
    let key = sid.clone();
    kit::button(
        sid,
        if copied { "Copied ✓" } else { label },
        if copied { Tone::Done } else { Tone::Bare },
        p,
        cx.listener(move |this, _, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
            if let Some(t) = this.tab_mut() {
                t.pages.parties.copied = Some(key.clone());
            }
            cx.notify();
        }),
    )
    .aria_label(label.to_string())
    .into_any_element()
}

/// A route-opening listener.
fn go_to(
    r: Route,
    cx: &mut Context<WbApp>,
) -> impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static {
    cx.listener(move |this, _, _, cx| this.go(r.clone(), cx))
}

/// A row-picking listener over `routes`.
pub fn pick_routes(routes: Vec<Route>, cx: &mut Context<WbApp>) -> OnPick {
    let e = cx.entity();
    Rc::new(move |i, _, cx| {
        if let Some(r) = routes.get(i).cloned() {
            e.update(cx, |this, cx| this.go(r, cx));
        }
    })
}

/// The journal events at `events` (indexes into [`Books::journal`]),
/// each opening its journal line.
pub fn history(
    id: &'static str,
    b: &Books,
    events: &[usize],
    p: &Palette,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let mut rows = Vec::new();
    let mut routes = Vec::new();
    for &i in events {
        let Some(line) = b.journal.get(i) else {
            continue;
        };
        let ev = crate::pages::journal::describe_any(b, line);
        rows.push(vec![
            SharedString::from(ev.text),
            SharedString::from(format!("#{}", line.seq)),
        ]);
        routes.push(Route::JournalEvent(line.seq));
    }
    let body: AnyElement = if rows.is_empty() {
        div()
            .text_size(px(13.0))
            .text_color(p.muted)
            .child("No journal events name it.")
            .into_any_element()
    } else {
        kit::table(
            kit::Table {
                id,
                header: vec!["Event".into(), "Line".into()],
                rows,
            },
            p,
            Some(pick_routes(routes, cx)),
        )
        .into_any_element()
    };
    kit::titled_card(format!("{id}-card"), p, "History", None, body).into_any_element()
}

/// The text field's colors from the palette.
pub fn field_colors(p: &Palette) -> TextFieldColors {
    TextFieldColors {
        text: p.text,
        placeholder: p.faint,
        background: p.surface,
        border: p.border,
        border_focused: p.accent,
        selection: p.accent_soft,
        caret: p.accent,
    }
}

/// Make the directory's search field once: its text is the filter's
/// query.
fn ensure_search(this: &mut WbApp, cx: &mut Context<WbApp>) {
    if this.tab().is_none_or(|t| t.pages.parties.search.is_some()) {
        return;
    }
    let colors = field_colors(&this.mode().palette());
    let query = this
        .tab()
        .map(|t| t.pages.parties.filter.query.clone())
        .unwrap_or_default();
    let f = cx.new(|cx| {
        let mut f = TextField::new("Search names", colors, cx).placeholder("Search names");
        f.set_text(&query, cx);
        f
    });
    cx.subscribe(&f, |this: &mut WbApp, f, ev: &TextFieldEvent, cx| {
        if matches!(ev, TextFieldEvent::Changed | TextFieldEvent::Submitted) {
            let q = f.read(cx).text().to_string();
            if let Some(t) = this.tab_mut() {
                t.pages.parties.filter.query = q;
            }
            cx.notify();
        }
    })
    .detach();
    if let Some(t) = this.tab_mut() {
        t.pages.parties.search = Some(f);
    }
    cx.notify();
}

/// The period chips: each of [`Books::party_periods`], the chosen one lit.
fn period_chips(
    b: &Books,
    party: Option<PartyId>,
    st: &State,
    p: &Palette,
    cx: &mut Context<WbApp>,
) -> Div {
    let chips = b
        .party_periods(party)
        .into_iter()
        .enumerate()
        .map(|(i, x)| {
            chip(
                format!("party-period-{i}"),
                b.party_period_label(x),
                st.filter.period == x,
                p,
                cx.listener(move |this, _, _, cx| {
                    if let Some(t) = this.tab_mut() {
                        t.pages.parties.filter.period = x;
                    }
                    cx.notify();
                }),
            )
            .into_any_element()
        })
        .collect();
    chip_row("Period", icon::CALENDAR_BLANK, chips, p)
}

/// Money in a column: "—" when zero.
fn money_or_dash(d: Decimal) -> String {
    if d.is_zero() {
        "—".into()
    } else {
        fmt::money(d)
    }
}

/// The net column: paid out plain, more received with a plus.
pub fn net_text(net: Decimal) -> String {
    if net < Decimal::ZERO {
        format!("+{}", fmt::money(neg(net)))
    } else {
        money_or_dash(net)
    }
}

/// The party directory.
pub fn render_list(pc: &PageCx<'_>, cx: &mut Context<WbApp>) -> AnyElement {
    let b = pc.books;
    let p = pc.p;
    let st = &pc.state.parties;
    if st.search.is_none() {
        let e = cx.entity();
        cx.defer(move |cx| e.update(cx, ensure_search));
    }
    let page = page_column("parties", "Parties")
        .child(kit::heading("Parties", 1, &p))
        .child(
            div()
                .max_w(px(860.0))
                .text_size(px(13.5))
                .text_color(p.muted)
                .child("Everyone the company deals with — vendors, contractors, customers, platforms, agencies — and what the company paid each and received from each. Click one for everything the books hold about them."),
        );
    if b.ledger.parties().next().is_none() {
        return page
            .child(kit::card(&p).child(kit::empty(
                icon::ADDRESS_BOOK,
                "No parties yet",
                "Vendors, customers, contractors, and anyone else the company deals with appear here once your assistant adds them.",
                &p,
            )))
            .into_any_element();
    }
    let f = &st.filter;
    let archived = b.ledger.parties().filter(|x| x.archived).count();
    let search = div()
        .w_full()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(8.0))
        .child(
            div()
                .id("parties-search")
                .debug_selector(|| "parties-search".to_string())
                .w(if pc.narrow { px(pc.width) } else { px(280.0) })
                .children(st.search.clone()),
        )
        .when(archived > 0, |d| {
            let on = f.show_archived;
            d.child(chip(
                "parties-archived",
                format!("Show archived ({archived})"),
                on,
                &p,
                cx.listener(move |this, _, _, cx| {
                    if let Some(t) = this.tab_mut() {
                        t.pages.parties.filter.show_archived = !on;
                    }
                    cx.notify();
                }),
            ))
        });
    let all = b
        .ledger
        .parties()
        .filter(|x| f.show_archived || !x.archived)
        .count();
    let mut roles = vec![
        chip(
            "party-role-all",
            format!("All {all}"),
            f.role.is_none(),
            &p,
            cx.listener(|this, _, _, cx| {
                if let Some(t) = this.tab_mut() {
                    t.pages.parties.filter.role = None;
                }
                cx.notify();
            }),
        )
        .into_any_element(),
    ];
    for (r, n) in role_counts(b, f.show_archived) {
        let on = f.role == Some(r);
        roles.push(
            chip(
                format!("party-role-{}", role_label(r)),
                format!("{} {n}", role_label(r)),
                on,
                &p,
                cx.listener(move |this, _, _, cx| {
                    if let Some(t) = this.tab_mut() {
                        t.pages.parties.filter.role = if on { None } else { Some(r) };
                    }
                    cx.notify();
                }),
            )
            .into_any_element(),
        );
    }
    let sorts = [
        (Sort::Name, "Name"),
        (Sort::PaidOut, "Paid out"),
        (Sort::ReceivedIn, "Received in"),
        (Sort::Net, "Net"),
    ]
    .into_iter()
    .map(|(x, label)| {
        chip(
            format!("party-sort-{label}"),
            label,
            f.sort == x,
            &p,
            cx.listener(move |this, _, _, cx| {
                if let Some(t) = this.tab_mut() {
                    t.pages.parties.filter.sort = x;
                }
                cx.notify();
            }),
        )
        .into_any_element()
    })
    .collect();
    let page = page
        .child(search)
        .child(chip_row("Role", icon::USERS, roles, &p))
        .child(period_chips(b, None, st, &p, cx))
        .child(chip_row("Sort", icon::SORT_DESCENDING, sorts, &p));
    let missing: Vec<&str> = b
        .ledger
        .parties()
        .filter(|x| !x.archived && w9_status(b, x) == W9Status::Missing)
        .map(|x| x.label())
        .collect();
    let page = page.when(!missing.is_empty(), |d| {
        d.child(
            div()
                .id("parties-w9-missing")
                .debug_selector(|| "parties-w9-missing".to_string())
                .role(Aria::Alert)
                .w_full()
                .p(px(12.0))
                .rounded(px(10.0))
                .bg(p.warning_soft)
                .text_size(px(13.0))
                .text_color(p.warning)
                .child(format!(
                    "No W-9 on file for {}: collect one before the next payment.",
                    missing.join(", ")
                )),
        )
    });
    let rows = sorted(b, f);
    if rows.is_empty() {
        return page
            .child(
                kit::card(&p)
                    .id("parties-none")
                    .debug_selector(|| "parties-none".to_string())
                    .role(Aria::Status)
                    .child(kit::empty(
                        icon::MAGNIFYING_GLASS,
                        "No matching parties",
                        "Try a different search or role.",
                        &p,
                    )),
            )
            .into_any_element();
    }
    let wide = pc.width >= 900.0;
    let mut header: Vec<SharedString> = vec!["Name".into()];
    if wide {
        header.push("Roles".into());
    }
    header.extend([
        "W-9".into(),
        "Paid out".into(),
        "Received in".into(),
        "Net".into(),
    ]);
    let routes: Vec<Route> = rows.iter().map(|(x, _)| Route::Party(x.id)).collect();
    let table_rows = rows
        .iter()
        .map(|(x, flow)| {
            let name = if x.archived {
                format!("{} (archived)", x.label())
            } else {
                x.label().to_string()
            };
            let mut r: Vec<SharedString> = vec![name.into()];
            if wide {
                r.push(roles_text(x).into());
            }
            r.extend([
                w9_status(b, x).text().into(),
                money_or_dash(flow.paid).into(),
                money_or_dash(flow.received).into(),
                net_text(flow.net()).into(),
            ]);
            r
        })
        .collect();
    let period_label = b.party_period_label(f.period);
    page.child(
        kit::card(&p).child(kit::table(
            kit::Table {
                id: "party-list",
                header,
                rows: table_rows,
            },
            &p,
            Some(pick_routes(routes, cx)),
        )),
    )
    .child(note(
        format!("{period_label}, cash basis: Paid out is the money each party's posted entries paid it, from cash, a card, or a member or lender paying for the company; Received in is the money that came in from it; Net is paid out less received (a plus means more came in). Property contributed or distributed in kind is on each party's page."),
        &p,
    ))
    .into_any_element()
}

/// The money tiles over the chosen period.
fn tiles(b: &Books, party: &Party, flow: &PartyFlow, st: &State, p: &Palette) -> Vec<AnyElement> {
    let info = b.party(party.id).cloned().unwrap_or_default();
    let year = b.today.year();
    let period = st.filter.period;
    let span = b.party_span(period);
    let label = b.party_period_label(period);
    let span_words = format!("{} – {}", fmt::date(span.0), fmt::date(span.1));
    let basis = Some((format!("{label} · cash basis"), p.muted));
    let net = flow.net();
    let mut out = vec![
        tile(
            "party-paid".into(),
            "Paid out".into(),
            fmt::dollars(flow.paid),
            basis.clone(),
            format!(
                "{label}, {span_words}, cash basis: the money this party's posted entries paid it, net of reversals. A bill counts once it is paid."
            ),
            p,
        ),
        tile(
            "party-received".into(),
            "Received in".into(),
            fmt::dollars(flow.received),
            basis,
            format!(
                "{label}, {span_words}, cash basis: the money this party's posted entries brought in (net of reversals)."
            ),
            p,
        ),
        tile(
            "party-net".into(),
            "Net".into(),
            fmt::dollars(net.abs()),
            Some(if net < Decimal::ZERO {
                ("more received than paid".into(), p.positive)
            } else if net.is_zero() {
                ("even".into(), p.muted)
            } else {
                ("more paid than received".into(), p.muted)
            }),
            "Paid out less received in.".into(),
            p,
        ),
    ];
    if party.customer.is_some() {
        out.push(tile(
            "party-invoiced".into(),
            format!("Invoiced in {year}"),
            fmt::dollars_or(info.invoiced_ytd),
            None,
            "The totals of its invoices dated since January 1.".into(),
            p,
        ));
        out.push(tile(
            "party-open-invoices".into(),
            "Open invoices".into(),
            fmt::dollars_or(info.open_invoices),
            None,
            "What its invoices still have owing to the company today.".into(),
            p,
        ));
    }
    if party.vendor.is_some() {
        out.push(tile(
            "party-open-bills".into(),
            "Open bills".into(),
            fmt::dollars_or(info.open_bills),
            (!info.bills.is_empty()).then(|| {
                (
                    format!("{} billed in {year}", fmt::dollars_or(info.billed_ytd)),
                    p.muted,
                )
            }),
            "What the company still owes on its bills today.".into(),
            p,
        ));
    }
    let tax_year = b.party_period_year(period);
    let form = if tax_year == year {
        info.form_1099.clone().zip(info.threshold_1099)
    } else {
        b.party_1099(party.id, tax_year)
    };
    if let Some((l, threshold)) = &form {
        use ledger_core::Status1099 as S;
        let sub = match l.status {
            S::Reportable => (
                format!("Reportable · threshold {}", fmt::dollars(*threshold)),
                p.warning,
            ),
            S::UnderThreshold => (
                format!("Under the {} threshold", fmt::dollars(*threshold)),
                p.muted,
            ),
            S::NotReportable => ("Not reportable".into(), p.muted),
            S::Undetermined if l.decision_needed => ("Needs a 1099 decision".into(), p.warning),
            S::Undetermined => ("Undetermined: how was it paid?".into(), p.warning),
        };
        out.push(tile(
            "party-1099".into(),
            format!("1099 amount, {tax_year}"),
            fmt::dollars(l.paid),
            Some(sub),
            "What counts toward its 1099 in the calendar year, from the 1099 worksheet: posted entries tagged with its vendor record, paid by check, ACH, transfer or cash, net of refunds and reversals.".into(),
            p,
        ));
    }
    out
}

/// Who they are: names, website, address, ids, the TIN's last four.
fn facts_card(
    b: &Books,
    party: &Party,
    st: &State,
    p: &Palette,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let text = |v: &Option<String>| -> AnyElement {
        match v {
            Some(t) => div().child(t.clone()).into_any_element(),
            None => not_recorded(p).into_any_element(),
        }
    };
    let id = party.id;
    let tin: AnyElement = match &party.tin {
        Some(t) => div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(px(8.0))
            .items_center()
            .child(
                div()
                    .id("party-tin")
                    .debug_selector(|| "party-tin".to_string())
                    .aria_label(tin_on_file(t))
                    .child(tin_on_file(t)),
            )
            .when(t.vault_record.is_some(), |d| {
                d.child(tin_copy("party-tin-copy", id, st, p, cx))
            })
            .into_any_element(),
        None => not_recorded(p).into_any_element(),
    };
    let mut body = div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(fact("Name", div().child(party.name.clone()), p))
        .child(fact("Display name", text(&party.display_name), p))
        .child(fact("Website", text(&party.website), p))
        .child(fact("Address", text(&party.address), p))
        .child(fact(
            "Party id",
            div()
                .flex()
                .flex_row()
                .gap(px(8.0))
                .child(id.to_string())
                .child(copy(
                    "party-copy-id",
                    "Copy party id",
                    id.to_string(),
                    st,
                    p,
                    cx,
                )),
            p,
        ))
        .child(fact("Taxpayer ID", tin, p));
    for (i, &a) in party.creditor_of.iter().enumerate() {
        body = body.child(fact(
            if i == 0 { "Owed on" } else { "" },
            kit::link(
                format!("party-owed-{a}"),
                b.account_name(a),
                p,
                go_to(Route::Account(a), cx),
            ),
            p,
        ));
    }
    if let Some(v) = party.vendor {
        body = body.child(fact(
            "Vendor record",
            kit::link(
                "party-vendor-record",
                format!("vendor {v}"),
                p,
                go_to(Route::Company, cx),
            ),
            p,
        ));
    }
    if let Some(c) = party.customer {
        body = body.child(fact(
            "Customer record",
            kit::link(
                "party-customer-record",
                format!("customer {c}"),
                p,
                go_to(Route::Company, cx),
            ),
            p,
        ));
    }
    if let Some(n) = &party.notes {
        body = body.child(fact("Notes", div().child(n.clone()), p));
    }
    kit::titled_card("party-facts", p, "Facts", None, body).into_any_element()
}

/// The button that copies a full TIN from the vault to the clipboard:
/// never drawn, never kept.
fn tin_copy(
    id: &'static str,
    party: PartyId,
    st: &State,
    p: &Palette,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let sid: SharedString = id.into();
    let copied = st.copied.as_ref() == Some(&sid);
    let err = st.tin_error.clone();
    div()
        .flex()
        .flex_row()
        .gap(px(6.0))
        .child(
            kit::button(
                sid.clone(),
                if copied {
                    "Copied ✓"
                } else {
                    "Copy full TIN"
                },
                if copied { Tone::Done } else { Tone::Bare },
                p,
                cx.listener(move |this, _, _, cx| {
                    let Some(b) = this.tab().and_then(|t| t.books.clone()) else {
                        return;
                    };
                    let got = b.tin_from_vault(party);
                    if let Ok(t) = &got {
                        cx.write_to_clipboard(ClipboardItem::new_string(t.clone()));
                    }
                    if let Some(t) = this.tab_mut() {
                        t.pages.parties.copied = got.is_ok().then(|| sid.clone());
                        t.pages.parties.tin_error = got.err();
                    }
                    cx.notify();
                }),
            )
            .aria_label("Copy the full taxpayer ID from the encrypted vault")
            .aria_description(
                "Read from the vault and never shown; the books keep only the last four.",
            ),
        )
        .children(err.map(|e| div().text_size(px(12.0)).text_color(p.negative).child(e)))
        .into_any_element()
}

/// The W-9: what it said (never more of the TIN than its last four), or
/// that it's missing, with the prompt that collects one.
fn w9_card(
    b: &Books,
    party: &Party,
    st: &State,
    p: &Palette,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let status = w9_status(b, party);
    let pill = match &status {
        W9Status::OnFile { .. } => Some(kit::pill("On file", p.positive, p.positive_soft)),
        W9Status::Missing => Some(kit::pill("Missing", p.warning, p.warning_soft)),
        W9Status::MarkedOnFile => Some(kit::pill("Facts not recorded", p.muted, p.hover)),
        W9Status::NotNeeded => None,
    };
    let body: AnyElement = match &party.w9 {
        None => {
            let text = if status == W9Status::MarkedOnFile {
                "Its vendor record says a W-9 is on file, but what the form says isn't recorded here. Record its facts so the 1099 worksheet can be checked against it."
            } else {
                "No W-9 on file. Collect one before the next payment: the 1099 the company files for them needs their taxpayer identification number."
            };
            let prompt = model::collect_w9_prompt(b, party);
            let copied = st.copied.as_deref() == Some("party-w9-prompt");
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(if status == W9Status::Missing {
                            p.warning
                        } else {
                            p.muted
                        })
                        .child(text),
                )
                .child(kit::copy_button(
                    "party-w9-prompt",
                    "collecting the W-9",
                    prompt,
                    copied,
                    p,
                    {
                        let e = cx.entity();
                        move |_, cx| {
                            e.update(cx, |this, cx| {
                                if let Some(t) = this.tab_mut() {
                                    t.pages.parties.copied = Some("party-w9-prompt".into());
                                }
                                cx.notify();
                            })
                        }
                    },
                ))
                .into_any_element()
        }
        Some(w) => {
            let tin = div()
                .flex()
                .flex_row()
                .gap(px(8.0))
                .child(
                    div()
                        .id("party-w9-tin")
                        .debug_selector(|| "party-w9-tin".to_string())
                        .aria_label(masked_tin(&w.tin_last4))
                        .child(masked_tin(&w.tin_last4)),
                )
                .when(w.vault_record.is_some(), |d| {
                    d.child(tin_copy("party-w9-tin-copy", party.id, st, p, cx))
                });
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(fact("Received", div().child(fmt::date(w.received)), p))
                .child(fact("Entity type", div().child(w.entity_type.clone()), p))
                .child(fact(
                    "Exempt payee code",
                    div().child(w.exempt_payee_code.clone().unwrap_or("none".into())),
                    p,
                ))
                .child(fact(
                    "FATCA code",
                    div().child(w.fatca_code.clone().unwrap_or("none".into())),
                    p,
                ))
                .child(fact("TIN", tin, p))
                .child(fact("Kept at", div().child(w.kept_at.clone()), p))
                .children(w.vault_record.as_ref().map(|h| {
                    fact(
                        "Vault record",
                        div().child(format!("sha256 {}…", &h[..h.len().min(12)])),
                        p,
                    )
                }))
                .into_any_element()
        }
    };
    kit::titled_card(
        "party-w9",
        p,
        "W-9",
        pill.map(IntoElement::into_any_element),
        body,
    )
    .into_any_element()
}

/// The W-4: what it said (never the SSN), or that it's missing.
fn w4_card(party: &Party, p: &Palette) -> AnyElement {
    let (pill, body): (Div, AnyElement) = match &party.w4 {
        Some(w) => (
            kit::pill("On file", p.positive, p.positive_soft),
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(fact("Received", div().child(fmt::date(w.received)), p))
                .child(fact("Work state", div().child(w.state.clone()), p))
                .child(fact("Kept at", div().child(w.kept_at.clone()), p))
                .into_any_element(),
        ),
        None => (
            kit::pill("Missing", p.warning, p.warning_soft),
            div()
                .text_size(px(12.5))
                .text_color(p.warning)
                .child("No W-4 facts recorded for this employee.")
                .into_any_element(),
        ),
    };
    kit::titled_card("party-w4", p, "W-4", Some(pill.into_any_element()), body).into_any_element()
}

/// Its vendor and customer records' counts, and the 1099 worksheet.
fn records_card(b: &Books, party: &Party, p: &Palette, cx: &mut Context<WbApp>) -> AnyElement {
    let info = b.party(party.id).cloned().unwrap_or_default();
    let mut body = div().flex().flex_col().gap(px(6.0));
    if party.vendor.is_some() {
        body = body.child(fact(
            "Bills",
            div().child(fmt::count(info.bills.len(), "bill", "bills")),
            p,
        ));
    }
    if party.customer.is_some() {
        body = body.child(fact(
            "Invoices",
            div().child(fmt::count(info.invoices.len(), "invoice", "invoices")),
            p,
        ));
    }
    if info.form_1099.is_some() {
        body = body.child(kit::link(
            "party-1099-report",
            "Open the 1099 worksheet",
            p,
            go_to(Route::Reports(ReportKind::Vendor1099), cx),
        ));
    }
    if party.vendor.is_none() && party.customer.is_none() {
        body = body.child(
            div()
                .text_size(px(12.5))
                .text_color(p.muted)
                .child("No vendor or customer record."),
        );
    }
    kit::titled_card("party-records", p, "Linked records", None, body).into_any_element()
}

/// What the money paid out went to, by account; each opens its register.
fn what_for_card(
    b: &Books,
    flow: &PartyFlow,
    label: &str,
    p: &Palette,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let body: AnyElement = if flow.what_for.is_empty() {
        div()
            .text_size(px(13.0))
            .text_color(p.muted)
            .child(format!("Nothing paid out in {}.", label.to_lowercase()))
            .into_any_element()
    } else {
        let routes = flow
            .what_for
            .iter()
            .map(|(a, _)| Route::Account(*a))
            .collect();
        let rows = flow
            .what_for
            .iter()
            .map(|(a, d)| vec![b.account_label(*a).into(), fmt::money(*d).into()])
            .collect();
        kit::table(
            kit::Table {
                id: "party-what-for",
                header: vec!["Account".into(), "Amount".into()],
                rows,
            },
            p,
            Some(pick_routes(routes, cx)),
        )
        .into_any_element()
    };
    kit::titled_card("party-what-for-card", p, "What for", None, body).into_any_element()
}

/// The money by month over the period (its last 24 months at most).
fn months_card(
    b: &Books,
    id: PartyId,
    span: (chrono::NaiveDate, chrono::NaiveDate),
    p: &Palette,
    width: f32,
) -> AnyElement {
    let clipped = Books::last_months(span, 24);
    let months = b.party_months(id, clipped);
    let body: AnyElement = if months
        .iter()
        .all(|m| m.paid.is_zero() && m.received.is_zero())
    {
        kit::empty(icon::CHART_BAR, "No money moved", "", p).into_any_element()
    } else {
        let groups: Vec<super::cash::Group> = months
            .iter()
            .map(|m| super::cash::Group {
                label: m.month.format("%b").to_string(),
                full_label: m.month.format("%B %Y").to_string(),
                values: vec![m.paid, m.received],
            })
            .collect();
        super::cash::bars(
            "party-month",
            &groups,
            &[("Paid out", p.series[2]), ("Received in", p.series[1])],
            *p,
            width,
            None,
        )
        .into_any_element()
    };
    kit::titled_card("party-months-card", p, "By month", None, body).into_any_element()
}

/// One party, completely.
pub fn render_party(pc: &PageCx<'_>, id: PartyId, cx: &mut Context<WbApp>) -> AnyElement {
    let b = pc.books;
    let p = pc.p;
    let st = &pc.state.parties;
    let Some(party) = b.ledger.get_party(id) else {
        return page_column("party", "Party")
            .child(kit::card(&p).child(kit::empty(
                icon::ADDRESS_BOOK,
                "No such party",
                "It isn't in these books.",
                &p,
            )))
            .into_any_element();
    };
    let info = b.party(id).cloned().unwrap_or_default();
    let roles = party.all_roles();
    let wide = pc.width >= 860.0;
    let col_w = if wide {
        (pc.width - 16.0) / 2.0
    } else {
        pc.width
    } - 34.0;
    let top = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(8.0))
        .child(
            kit::link("party-back", "← Parties", &p, go_to(Route::Parties, cx))
                .aria_label("Back to Parties"),
        )
        .child(
            div()
                .text_size(px(12.5))
                .text_color(p.muted)
                .child(format!("· Party {id}")),
        );
    let mut pills: Vec<AnyElement> = Vec::new();
    if roles.is_empty() {
        pills.push(kit::pill("No role yet", p.muted, p.hover).into_any_element());
    }
    for r in &roles {
        let (fg, bg) = if r.gets_1099() {
            (p.accent, p.accent_soft)
        } else {
            (p.muted, p.hover)
        };
        pills.push(kit::pill(role_label(*r), fg, bg).into_any_element());
    }
    if party.archived {
        pills.push(kit::pill("Archived", p.warning, p.warning_soft).into_any_element());
    }
    let span = b.party_span(st.filter.period);
    let flow = b.party_flow(id, span, true);
    let label = b.party_period_label(st.filter.period);
    let mut page = page_column("party", "Party")
        .child(top)
        .child(kit::heading(party.label().to_string(), 1, &p))
        .when(party.display_name.is_some(), |d| {
            d.child(
                div()
                    .text_size(px(12.5))
                    .text_color(p.muted)
                    .child(format!("Legal name {}", party.name)),
            )
        })
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(px(6.0))
                .children(pills),
        )
        .child(period_chips(b, Some(id), st, &p, cx))
        .child(kit::grid(
            "party-tiles",
            pc.width,
            170.0,
            6,
            tiles(b, party, &flow, st, &p),
        ))
        .children(in_kind_text(&flow).map(|t| {
            div()
                .id("party-in-kind")
                .debug_selector(|| "party-in-kind".to_string())
                .text_size(px(12.5))
                .text_color(p.muted)
                .child(t)
        }));
    // A member's page is their capital account statement too.
    if let Some(cs) = b.capital_statement(id, span) {
        page = page.child(super::capital::card(
            b,
            &cs,
            party.label(),
            &pc.state.capital,
            &p,
            cx,
        ));
    }
    page = page.child(pair(
        wide,
        what_for_card(b, &flow, &label, &p, cx),
        months_card(b, id, span, &p, col_w),
    ));
    let mut right = div().flex().flex_col().gap(px(16.0));
    let mut any = false;
    if b.files_1099(party) || party.w9.is_some() {
        right = right.child(w9_card(b, party, st, &p, cx));
        any = true;
    }
    if roles.contains(&Role::Employee) || party.w4.is_some() {
        right = right.child(w4_card(party, &p));
        any = true;
    }
    if !any || party.vendor.is_some() || party.customer.is_some() {
        right = right.child(records_card(b, party, &p, cx));
    }
    page = page.child(pair(
        wide,
        facts_card(b, party, st, &p, cx),
        right.into_any_element(),
    ));
    let projects = b.ledger.projects_of_party(id);
    if !projects.is_empty() {
        let routes = projects.iter().map(|c| Route::Project(*c)).collect();
        let rows = projects
            .iter()
            .map(|c| {
                let f = b.ledger.project_facts(*c).unwrap_or_default();
                let net = ledger_core::project_to_date(&b.ledger, *c, b.today)
                    .ok()
                    .map(|t| t.net());
                vec![
                    b.project_label(*c).into(),
                    f.status.words().into(),
                    fmt::dollars_or(net).into(),
                ]
            })
            .collect();
        page = page.child(kit::titled_card(
            "party-projects",
            &p,
            "Projects",
            None,
            kit::table(
                kit::Table {
                    id: "party-project-list",
                    header: vec!["Project".into(), "Status".into(), "Net to date".into()],
                    rows,
                },
                &p,
                Some(pick_routes(routes, cx)),
            ),
        ));
    }
    let mut routes = Vec::new();
    let mut rows = Vec::new();
    for e in info.entries.iter().filter_map(|e| b.entry(*e)) {
        routes.push(Route::Entry(e.id));
        let mut r: Vec<SharedString> = vec![
            format!("#{} {}", e.id, e.description).into(),
            fmt::date(e.date).into(),
        ];
        r.push(fmt::dollars_or(e.amount).into());
        rows.push(r);
    }
    let entries: AnyElement = if rows.is_empty() {
        div()
            .text_size(px(13.0))
            .text_color(p.muted)
            .child("No entries name it yet.")
            .into_any_element()
    } else {
        kit::table(
            kit::Table {
                id: "party-entries",
                header: vec!["Entry".into(), "Date".into(), "Amount".into()],
                rows,
            },
            &p,
            Some(pick_routes(routes, cx)),
        )
        .into_any_element()
    };
    page.child(kit::titled_card(
        "party-entries-card",
        &p,
        "Entries",
        Some(
            div()
                .text_size(px(12.5))
                .text_color(p.muted)
                .child(fmt::count(info.entries.len(), "entry", "entries"))
                .into_any_element(),
        ),
        entries,
    ))
    .child(history("party-history", b, &info.events, &p, cx))
    .into_any_element()
}
