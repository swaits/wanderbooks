//! Company, drawn natively: profile (with provenance), how the books
//! are kept (conventions, decisions, open items), owners, periods,
//! company documents, fixed assets, amortization schedules, recurring
//! entries, vendors, and customers. Every figure and list is
//! pages/company.rs's model; this module lays them out.

use super::app::WbApp;
use super::documents;
use super::kit;
use super::page::PageCx;
use super::parties::{page_column, pair};
use super::theme::Palette;
use crate::books::Books;
use crate::fmt;
use crate::icons as icon;
use crate::nav::Route;
use crate::pages::company::{
    self as model, ConventionRow, DecisionRow, OwnersData, Vendor1099Badge,
};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, ClipboardItem, Context, Div, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Role, SharedString, Stateful, StatefulInteractiveElement, Styled, div, px,
};
use ledger_core::PeriodStatus;
use ledger_store::Subject;

/// Side by side from this content width (egui: columns(980)).
pub const SPLIT_MIN: f32 = 980.0;

/// The Company page's state, per tab.
#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct State {
    /// Selector key of the field copied last, so it says "Copied".
    pub copied: Option<SharedString>,
}

fn go_to(
    r: Route,
    cx: &mut Context<WbApp>,
) -> impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static {
    cx.listener(move |this, _, _, cx| this.go(r.clone(), cx))
}

fn provenance(id: String, by: &str, on: chrono::NaiveDate, p: &Palette) -> Stateful<Div> {
    let text = format!("{by} · {}", fmt::date(on));
    div()
        .id(SharedString::from(id))
        .role(Role::Note)
        .aria_label(text.clone())
        .text_size(px(11.0))
        .text_color(p.muted)
        .child(text)
}

/// A value that copies `copy_text` to the clipboard when clicked.
#[allow(clippy::too_many_arguments)]
fn copyable(
    id: String,
    aria_what: &str,
    display: &str,
    copy_text: String,
    text_size: f32,
    state: &State,
    p: &Palette,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let key: SharedString = id.into();
    let sel = key.clone();
    let click_key = key.clone();
    let copied = state.copied.as_ref() == Some(&key);
    let hover = p.hover;
    let aria = if copied {
        format!("{aria_what}: {display}, copied")
    } else {
        format!("{aria_what}: {display}")
    };
    div()
        .id(key)
        .debug_selector(move || sel.to_string())
        .role(Role::Button)
        .aria_label(aria)
        .aria_description("Click to copy")
        .min_w(px(0.0))
        .rounded(px(6.0))
        .px(px(4.0))
        .py(px(1.0))
        .mx(px(-4.0))
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .on_click(cx.listener(move |this, _, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(copy_text.clone()));
            if let Some(t) = this.tab_mut() {
                t.pages.company.copied = Some(click_key.clone());
            }
            cx.notify();
        }))
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(6.0))
        .child(
            div()
                .min_w(px(0.0))
                .text_size(px(text_size))
                .text_color(p.text)
                .child(display.to_string()),
        )
        .child(if copied {
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(3.0))
                .text_size(px(11.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.positive)
                .child(kit::icon(icon::CHECK, 12.0, p.positive))
                .child("Copied")
                .into_any_element()
        } else {
            kit::icon(icon::COPY, 12.0, p.faint).into_any_element()
        })
        .into_any_element()
}

fn kv(
    row: &model::ProfileRow,
    stack: bool,
    state: &State,
    p: &Palette,
    cx: &mut Context<WbApp>,
) -> Div {
    let val = copyable(
        format!("company-copy-{}", row.key),
        &row.label,
        &row.value,
        row.value.clone(),
        13.0,
        state,
        p,
        cx,
    );
    let mut wrap = div().w_full().flex().flex_col().gap(px(2.0));
    if stack {
        wrap = wrap
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(p.muted)
                    .child(row.label.clone()),
            )
            .child(val);
    } else {
        wrap = wrap.child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_baseline()
                .gap(px(12.0))
                .child(
                    div()
                        .w(px(150.0))
                        .flex_shrink_0()
                        .text_size(px(13.0))
                        .text_color(p.muted)
                        .child(row.label.clone()),
                )
                .child(div().flex_1().min_w(px(0.0)).child(val)),
        );
    }
    if let Some((by, on)) = &row.provenance {
        wrap = wrap.child(provenance(
            format!("company-provenance-{}", row.key),
            by,
            *on,
            p,
        ));
    }
    wrap
}

fn profile_card(
    b: &Books,
    col_w: f32,
    state: &State,
    p: &Palette,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let profile = model::profile_data(b);
    let stack = col_w < 360.0;
    let mut body = div().w_full().flex().flex_col().gap(px(6.0));
    if profile.only_base_currency {
        let msg = "No company facts set yet: your assistant records them as you give them.";
        body = body.child(
            div()
                .id("company-profile-empty")
                .debug_selector(|| "company-profile-empty".to_string())
                .role(Role::Status)
                .aria_label(msg)
                .text_size(px(13.0))
                .text_color(p.muted)
                .child(msg),
        );
    }
    for row in &profile.rows {
        body = body.child(kv(row, stack, state, p, cx));
    }
    body = body.child(
        div()
            .pt(px(4.0))
            .text_size(px(12.0))
            .text_color(p.muted)
            .child(
                "Kept in the books: your assistant changes settings, with who decided and when.",
            ),
    );
    kit::titled_card("company-profile", p, "Profile", None, body).into_any_element()
}

fn conventions_card(
    items: &[ConventionRow],
    state: &State,
    p: &Palette,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let mut body = div().w_full().flex().flex_col().gap(px(10.0));
    for c in items {
        body = body.child(
            div()
                .id(SharedString::from(format!("company-convention-{}", c.id)))
                .role(Role::Group)
                .aria_label(format!("{} ({})", c.title, c.kind_label))
                .w_full()
                .flex()
                .flex_col()
                .gap(px(3.0))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.text)
                                .child(c.title.clone()),
                        )
                        .child(kit::pill(c.kind_label.clone(), p.accent, p.accent_soft)),
                )
                .child(copyable(
                    format!("company-copy-convention-{}", c.id),
                    &c.title,
                    &c.summary,
                    c.body_md.clone(),
                    12.5,
                    state,
                    p,
                    cx,
                ))
                .child(provenance(
                    format!("company-provenance-convention-{}", c.id),
                    &c.decided_by,
                    c.decided_on,
                    p,
                )),
        );
    }
    kit::titled_card(
        "company-conventions",
        p,
        "How the books are kept",
        None,
        body,
    )
    .into_any_element()
}

fn decisions_card(
    items: &[DecisionRow],
    state: &State,
    p: &Palette,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let mut body = div().w_full().flex().flex_col().gap(px(10.0));
    for d in items {
        let mut block = div()
            .id(SharedString::from(format!("company-decision-{}", d.id)))
            .role(Role::Group)
            .aria_label(d.subject.clone())
            .w_full()
            .flex()
            .flex_col()
            .gap(px(3.0))
            .child(
                div()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.text)
                    .child(d.subject.clone()),
            )
            .child(copyable(
                format!("company-copy-decision-{}", d.id),
                &d.subject,
                &d.decision_md,
                d.decision_md.clone(),
                12.5,
                state,
                p,
                cx,
            ));
        if !d.projects.is_empty() {
            let links = d.projects.iter().map(|(cid, label)| {
                let cid = *cid;
                let id = format!("company-decision-{}-project-{cid}", d.id);
                let sel = id.clone();
                let name = label.clone();
                let accent = p.accent;
                div()
                    .id(SharedString::from(id))
                    .debug_selector(move || sel.clone())
                    .role(Role::Link)
                    .aria_label(format!("Open project {name}"))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(4.0))
                    .text_size(px(12.0))
                    .text_color(accent)
                    .cursor_pointer()
                    .hover(|s| s.underline())
                    .on_click(go_to(Route::Project(cid), cx))
                    .child(kit::icon(icon::BRIEFCASE, 12.0, accent))
                    .child(name)
                    .into_any_element()
            });
            block = block.child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .children(links),
            );
        }
        block = block.child(provenance(
            format!("company-provenance-decision-{}", d.id),
            &d.decided_by,
            d.decided_on,
            p,
        ));
        body = body.child(block);
    }
    kit::titled_card("company-decisions", p, "Decisions", None, body).into_any_element()
}

fn open_items_card(items: &[model::OpenItemRow], p: &Palette) -> AnyElement {
    let mut body = div().w_full().flex().flex_col().gap(px(6.0));
    for item in items {
        let due_text = item.due.map(|(due, late)| {
            let when = if late { "overdue since" } else { "due" };
            (format!("{when} {}", fmt::date(due)), late)
        });
        let aria = match &due_text {
            Some((t, _)) => format!("{}, {t}", item.title),
            None => item.title.clone(),
        };
        let id = format!("company-open-item-{}", item.id);
        let sel = id.clone();
        let mut row = div()
            .id(SharedString::from(id))
            .debug_selector(move || sel.clone())
            .role(Role::Group)
            .aria_label(aria)
            .w_full()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(6.0))
            .child(kit::icon(icon::FLAG, 13.0, p.warning))
            .child(
                div()
                    .text_size(px(13.0))
                    .text_color(p.text)
                    .child(item.title.clone()),
            );
        if let Some((t, late)) = due_text {
            row = row.child(
                div()
                    .text_size(px(12.0))
                    .text_color(if late { p.warning } else { p.muted })
                    .child(t),
            );
        }
        body = body.child(row);
    }
    kit::titled_card("company-open-items", p, "Open items", None, body).into_any_element()
}

fn owners_card(b: &Books, p: &Palette) -> AnyElement {
    let body = match model::owners_data(b) {
        OwnersData::Equity(rows) => {
            let mut col = div().w_full().flex().flex_col().gap(px(6.0));
            for (i, row) in rows.into_iter().enumerate() {
                let bal = fmt::accounting(row.balance);
                let id = format!("company-owner-equity-{i}");
                let sel = id.clone();
                col = col.child(
                    div()
                        .id(SharedString::from(id))
                        .debug_selector(move || sel.clone())
                        .role(Role::Group)
                        .aria_label(format!("{}: {bal}", row.label))
                        .w_full()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .justify_between()
                        .items_baseline()
                        .gap(px(8.0))
                        .child(
                            div()
                                .min_w(px(0.0))
                                .text_size(px(13.0))
                                .text_color(p.text)
                                .child(row.label),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.text)
                                .child(bal),
                        ),
                );
            }
            col
        }
        OwnersData::Members(rows) => {
            let mut col = div().w_full().flex().flex_col().gap(px(8.0));
            for (i, m) in rows.into_iter().enumerate() {
                let bal = fmt::dollars(m.balance);
                let id = format!("company-owner-member-{i}");
                let sel = id.clone();
                let mut aria = format!("{} ({}): {bal}", m.name, m.share_pct);
                if let Some(cap) = &m.capital_account {
                    aria.push_str(&format!(", {cap}"));
                }
                let mut block = div()
                    .id(SharedString::from(id))
                    .debug_selector(move || sel.clone())
                    .role(Role::Group)
                    .aria_label(aria)
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .justify_between()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(6.0))
                                    .min_w(px(0.0))
                                    .child(
                                        div()
                                            .text_size(px(13.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p.text)
                                            .child(m.name),
                                    )
                                    .child(kit::pill(m.share_pct, p.accent, p.accent_soft)),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.text)
                                    .child(bal),
                            ),
                    );
                if let Some(cap) = m.capital_account {
                    block = block.child(div().text_size(px(12.0)).text_color(p.muted).child(cap));
                }
                col = col.child(block);
            }
            col
        }
    };
    kit::titled_card("company-owners", p, "Owners", None, body).into_any_element()
}

fn periods_card(b: &Books, p: &Palette, cx: &mut Context<WbApp>) -> AnyElement {
    let periods = b.ledger.list_periods();
    let mut body = div().w_full().flex().flex_col().gap(px(6.0));
    if periods.is_empty() {
        let msg = "No periods yet. Closing a period locks it and moves its earnings into equity.";
        body = body.child(
            div()
                .id("company-periods-empty")
                .debug_selector(|| "company-periods-empty".to_string())
                .role(Role::Status)
                .aria_label(msg)
                .text_size(px(13.0))
                .text_color(p.muted)
                .child(msg),
        );
    }
    for per in periods {
        let (glyph, status_word, color) = match per.status {
            PeriodStatus::Closed => (icon::LOCK, "closed", p.muted),
            PeriodStatus::Open => (icon::LOCK_OPEN, "open", p.warning),
        };
        let dates = format!("{} – {}", fmt::date(per.start), fmt::date(per.end));
        let pid = format!("company-period-{}", per.id);
        let mut row = div()
            .id(SharedString::from(pid))
            .role(Role::Group)
            .aria_label(format!("{}, {status_word}, {dates}", per.name))
            .w_full()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(6.0))
            .child(kit::icon(glyph, 13.0, color))
            .child(
                div()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.text)
                    .child(per.name.clone()),
            )
            .child(div().text_size(px(12.5)).text_color(p.muted).child(dates));
        if let Some(e) = per.closing_entry {
            row = row.child(kit::link(
                format!("company-period-{}-closing", per.id),
                format!("closing entry #{e}"),
                p,
                go_to(Route::Entry(e), cx),
            ));
        }
        body = body.child(row);
    }
    kit::titled_card("company-periods", p, "Periods", None, body).into_any_element()
}

fn progress_bar(id: String, frac: f32, label: &str, p: &Palette) -> Div {
    let pct = frac.clamp(0.0, 1.0);
    let track_id: SharedString = format!("{id}-track").into();
    let fill_id: SharedString = format!("{id}-fill").into();
    let track_sel = track_id.clone();
    let fill_sel = fill_id.clone();
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .id(track_id)
                .debug_selector(move || track_sel.to_string())
                .role(Role::Status)
                .aria_label(label.to_string())
                .w_full()
                .h(px(8.0))
                .rounded(px(4.0))
                .bg(p.hover)
                .overflow_hidden()
                .child(
                    div()
                        .id(fill_id)
                        .debug_selector(move || fill_sel.to_string())
                        .h_full()
                        .w(gpui::relative(pct))
                        .rounded(px(4.0))
                        .bg(p.accent),
                ),
        )
        .child(
            div()
                .text_size(px(11.5))
                .text_color(p.faint)
                .child(label.to_string()),
        )
}

fn assets_card(b: &Books, p: &Palette, cx: &mut Context<WbApp>) -> Option<AnyElement> {
    let rows = model::asset_rows(b);
    if rows.is_empty() {
        return None;
    }
    let accent = p.accent;
    let register = div()
        .id("company-asset-register")
        .debug_selector(|| "company-asset-register".to_string())
        .role(Role::Link)
        .aria_label("Asset register")
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .text_size(px(12.5))
        .text_color(accent)
        .cursor_pointer()
        .hover(|s| s.underline())
        .on_click(go_to(Route::Assets, cx))
        .child("Asset register")
        .child(kit::icon(icon::ARROW_RIGHT, 12.5, accent))
        .into_any_element();
    let mut body = div().w_full().flex().flex_col().gap(px(12.0));
    for a in rows {
        let mut block = div()
            .id(SharedString::from(format!("company-asset-row-{}", a.id)))
            .role(Role::Group)
            .aria_label(format!(
                "{}, {}, {}",
                a.label, a.status_line, a.book_value_text
            ))
            .w_full()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .justify_between()
                    .items_baseline()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_baseline()
                            .gap(px(6.0))
                            .min_w(px(0.0))
                            .child(
                                kit::link(
                                    format!("company-asset-{}", a.id),
                                    a.label,
                                    p,
                                    go_to(Route::Asset(a.id), cx),
                                )
                                .text_size(px(13.5))
                                .font_weight(FontWeight::SEMIBOLD),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(p.muted)
                                    .child(a.status_line),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child(a.book_value_text),
                    ),
            );
        if let Some((frac, label)) = a.progress {
            block = block.child(progress_bar(
                format!("company-asset-{}", a.id),
                frac,
                &label,
                p,
            ));
        }
        body = body.child(block);
    }
    Some(
        kit::titled_card("company-assets", p, "Fixed assets", Some(register), body)
            .into_any_element(),
    )
}

fn schedules_card(b: &Books, p: &Palette) -> Option<AnyElement> {
    let rows = model::schedule_rows(b);
    if rows.is_empty() {
        return None;
    }
    let mut body = div().w_full().flex().flex_col().gap(px(12.0));
    for s in rows {
        let sid = format!("company-schedule-row-{}", s.id);
        let block = match s.plan {
            Err(e) => div()
                .id(SharedString::from(sid))
                .role(Role::Group)
                .aria_label(format!("{}: {e}", s.description))
                .w_full()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text)
                        .child(s.description),
                )
                .child(div().text_size(px(12.0)).text_color(p.negative).child(e)),
            Ok(m) => {
                let mut aria = format!("{}, {}, {}", s.description, m.subtitle, m.progress_label);
                if m.due_count > 0 {
                    aria.push_str(&format!(", {} due", m.due_count));
                }
                div()
                    .id(SharedString::from(sid))
                    .role(Role::Group)
                    .aria_label(aria)
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.text)
                                    .child(s.description),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(p.muted)
                                    .child(m.subtitle),
                            )
                            .when(m.due_count > 0, |d| {
                                d.child(kit::pill(
                                    format!("{} due", m.due_count),
                                    p.warning,
                                    p.warning_soft,
                                ))
                            }),
                    )
                    .child(progress_bar(
                        format!("company-schedule-{}", s.id),
                        m.frac,
                        &m.progress_label,
                        p,
                    ))
            }
        };
        body = body.child(block);
    }
    Some(
        kit::titled_card("company-schedules", p, "Amortization schedules", None, body)
            .into_any_element(),
    )
}

fn recurring_card(b: &Books, p: &Palette) -> Option<AnyElement> {
    let rows = model::recurring_rows(b);
    if rows.is_empty() {
        return None;
    }
    let mut body = div().w_full().flex().flex_col().gap(px(10.0));
    for r in rows {
        let rid = format!("company-recurring-row-{}", r.id);
        body = body.child(
            div()
                .id(SharedString::from(rid))
                .role(Role::Group)
                .aria_label(format!(
                    "{}, {}, {}, {}",
                    r.description, r.subtitle, r.status_text, r.generated_note
                ))
                .w_full()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .justify_between()
                        .items_baseline()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .items_baseline()
                                .gap(px(6.0))
                                .min_w(px(0.0))
                                .child(
                                    div()
                                        .text_size(px(13.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.text)
                                        .child(r.description),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(p.muted)
                                        .child(r.subtitle),
                                ),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(12.5))
                                .text_color(if r.due_now { p.warning } else { p.muted })
                                .child(r.status_text),
                        ),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(p.faint)
                        .child(r.generated_note),
                ),
        );
    }
    Some(
        kit::titled_card("company-recurring", p, "Recurring entries", None, body)
            .into_any_element(),
    )
}

fn party_name(
    id: String,
    name: String,
    party: Option<u64>,
    p: &Palette,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    match party {
        Some(pid) => kit::link(id, name, p, go_to(Route::Party(pid), cx))
            .text_size(px(13.0))
            .font_weight(FontWeight::SEMIBOLD)
            .aria_description("Open this party")
            .into_any_element(),
        None => div()
            .text_size(px(13.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(p.text)
            .child(name)
            .into_any_element(),
    }
}

fn vendors_card(b: &Books, p: &Palette, cx: &mut Context<WbApp>) -> AnyElement {
    let vendors = model::vendor_rows(b);
    let mut body = div().w_full().flex().flex_col().gap(px(6.0));
    if vendors.is_empty() {
        let msg = "No vendors yet.";
        body = body.child(
            div()
                .id("company-vendors-empty")
                .debug_selector(|| "company-vendors-empty".to_string())
                .role(Role::Status)
                .aria_label(msg)
                .text_size(px(13.0))
                .text_color(p.muted)
                .child(msg),
        );
    }
    for v in vendors {
        let mut aria_parts = vec![v.name.clone()];
        match v.badge {
            Vendor1099Badge::Files {
                form_label,
                tin_on_file,
            } => {
                aria_parts.push(form_label.into());
                aria_parts.push(if tin_on_file { "W-9" } else { "no W-9" }.into());
            }
            Vendor1099Badge::NotReportable => aria_parts.push("No 1099".into()),
            Vendor1099Badge::Undecided => {}
        }
        if let Some(paid) = &v.paid_text {
            aria_parts.push(paid.clone());
        }
        let mut left = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(6.0))
            .min_w(px(0.0))
            .child(party_name(
                format!("company-vendor-{}", v.id),
                v.name,
                v.party,
                p,
                cx,
            ));
        match v.badge {
            Vendor1099Badge::Files {
                form_label,
                tin_on_file,
            } => {
                left = left
                    .child(kit::pill(form_label, p.accent, p.accent_soft))
                    .child(if tin_on_file {
                        kit::pill("W-9", p.positive, p.positive_soft)
                    } else {
                        kit::pill("no W-9", p.negative, p.negative_soft)
                    });
            }
            Vendor1099Badge::NotReportable => {
                left = left.child(kit::pill("No 1099", p.muted, p.hover));
            }
            Vendor1099Badge::Undecided => {}
        }
        body = body.child(
            div()
                .id(SharedString::from(format!("company-vendor-row-{}", v.id)))
                .role(Role::Group)
                .aria_label(aria_parts.join(", "))
                .w_full()
                .flex()
                .flex_row()
                .flex_wrap()
                .justify_between()
                .items_baseline()
                .gap(px(8.0))
                .child(left)
                .when_some(v.paid_text, |d, paid| {
                    d.child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(12.5))
                            .text_color(p.muted)
                            .child(paid),
                    )
                }),
        );
    }
    kit::titled_card("company-vendors", p, "Vendors", None, body).into_any_element()
}

fn customers_card(b: &Books, p: &Palette, cx: &mut Context<WbApp>) -> AnyElement {
    let customers = model::customer_rows(b);
    let mut body = div().w_full().flex().flex_col().gap(px(6.0));
    if customers.is_empty() {
        let msg = "No customers yet.";
        body = body.child(
            div()
                .id("company-customers-empty")
                .debug_selector(|| "company-customers-empty".to_string())
                .role(Role::Status)
                .aria_label(msg)
                .text_size(px(13.0))
                .text_color(p.muted)
                .child(msg),
        );
    }
    for c in customers {
        let aria = match &c.owed_text {
            Some(owed) => format!("{}, {owed}", c.name),
            None => c.name.clone(),
        };
        body = body.child(
            div()
                .id(SharedString::from(format!("company-customer-row-{}", c.id)))
                .role(Role::Group)
                .aria_label(aria)
                .w_full()
                .flex()
                .flex_row()
                .flex_wrap()
                .justify_between()
                .items_baseline()
                .gap(px(8.0))
                .child(party_name(
                    format!("company-customer-{}", c.id),
                    c.name,
                    c.party,
                    p,
                    cx,
                ))
                .when_some(c.owed_text, |d, owed| {
                    d.child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(12.5))
                            .text_color(p.muted)
                            .child(owed),
                    )
                }),
        );
    }
    kit::titled_card("company-customers", p, "Customers", None, body).into_any_element()
}

/// The Company page (`Route::Company`).
pub fn render(pc: &PageCx<'_>, cx: &mut Context<WbApp>) -> AnyElement {
    let b = pc.books;
    let p = pc.p;
    let st = &pc.state.company;
    let wide = pc.width >= SPLIT_MIN;
    let col_w = if wide {
        (pc.width - 16.0) / 2.0
    } else {
        pc.width
    };
    let kept = model::kept_data(b);
    let mut left_col = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(profile_card(b, col_w, st, &p, cx));
    if !kept.conventions.is_empty() {
        left_col = left_col.child(conventions_card(&kept.conventions, st, &p, cx));
    }
    if !kept.decisions.is_empty() {
        left_col = left_col.child(decisions_card(&kept.decisions, st, &p, cx));
    }
    if !kept.open_items.is_empty() {
        left_col = left_col.child(open_items_card(&kept.open_items, &p));
    }
    let right_col = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(owners_card(b, &p))
        .child(periods_card(b, &p, cx));
    let subjects = model::company_document_subjects(b);
    let docs = documents::card(
        pc,
        "company-documents",
        "Company documents",
        &subjects,
        &[Subject::Company],
        "No documents linked to the company, its periods, or its schedules yet (formation papers, the operating agreement, tax filings).",
        cx,
    );
    page_column("company", "Company")
        .child(kit::heading(b.settings.company.name.clone(), 1, &p))
        .child(
            div()
                .max_w(px(860.0))
                .text_size(px(13.5))
                .text_color(p.muted)
                .child("The company's profile and the standing parts of its books."),
        )
        .child(pair(
            wide,
            left_col.into_any_element(),
            right_col.into_any_element(),
        ))
        .child(docs)
        .children(assets_card(b, &p, cx))
        .children(schedules_card(b, &p))
        .children(recurring_card(b, &p))
        .child(pair(
            wide,
            vendors_card(b, &p, cx),
            customers_card(b, &p, cx),
        ))
        .into_any_element()
}

#[cfg(all(test, feature = "gpui-tests"))]
mod tests {
    use super::*;
    use crate::data::{Source, load_once};
    use crate::test_support::{Build, cents, d};
    use crate::ui::theme::{RAIL_W, SIDEBAR_W};
    use gpui::{
        Bounds, Entity, Modifiers, MouseButton, NavigationDirection, Pixels, TestAppContext,
        VisualTestContext, px, size,
    };
    use ledger_core::arap::DocumentLine;
    use ledger_core::conventions::{ConventionKind, NewConvention, NewDecision, NewOpenItem};
    use ledger_core::settings::Source as KeptSource;
    use ledger_core::{
        AccountType, Currency, Frequency, Money, NewAsset, NewRecurring, NewSchedule,
        ScheduleConvention, ScheduleKind, Side,
    };
    use std::sync::Arc;

    fn today() -> chrono::NaiveDate {
        chrono::NaiveDate::from_ymd_opt(2026, 3, 18).unwrap()
    }

    fn demo_books() -> (tempfile::TempDir, Arc<Books>) {
        let dir = tempfile::Builder::new()
            .prefix("wb-gpui-company-")
            .tempdir()
            .unwrap();
        crate::demo::build(dir.path(), today()).expect("demo books build");
        let books = load_once(&Source {
            data_dir: dir.path().join("books-data"),
            today: Some(today()),
        })
        .expect("demo books load");
        (dir, Arc::new(books))
    }

    fn sel(s: &str) -> &'static str {
        Box::leak(s.to_string().into_boxed_str())
    }

    fn bounds(cx: &mut VisualTestContext, s: &str) -> Option<Bounds<Pixels>> {
        cx.run_until_parked();
        cx.debug_bounds(sel(s))
    }

    fn drawn(cx: &mut VisualTestContext, s: &str) -> bool {
        bounds(cx, s).is_some()
    }

    fn click(cx: &mut VisualTestContext, s: &str) {
        let b = bounds(cx, s).unwrap_or_else(|| panic!("nothing drawn as `{s}`"));
        cx.simulate_click(b.center(), Modifiers::none());
        cx.run_until_parked();
    }

    fn mouse_back(cx: &mut VisualTestContext) {
        let at = bounds(cx, "crumb").expect("top bar").center();
        let b = MouseButton::Navigate(NavigationDirection::Back);
        cx.simulate_mouse_down(at, b, Modifiers::none());
        cx.simulate_mouse_up(at, b, Modifiers::none());
        cx.run_until_parked();
    }

    fn route(view: &Entity<WbApp>, cx: &mut VisualTestContext) -> Route {
        view.read_with(cx, |v, _| v.route().cloned().expect("a tab"))
    }

    fn open(
        cx: &mut TestAppContext,
        books: Arc<Books>,
        w: f32,
        h: f32,
    ) -> (Entity<WbApp>, &mut VisualTestContext) {
        let (view, cx) = cx.add_window_view(move |_, cx| WbApp::with_books(vec![books], cx));
        cx.simulate_resize(size(px(w), px(h)));
        cx.run_until_parked();
        (view, cx)
    }

    fn a11y_labels(cx: &mut VisualTestContext) -> Vec<String> {
        cx.simulate_accessibility_activation();
        cx.run_until_parked();
        let json = cx
            .update(|w, _| w.debug_a11y_tree_json())
            .expect("a11y tree populated");
        let raw: serde_json::Value = serde_json::from_str(&json).unwrap();
        raw.get("nodes")
            .and_then(|v| v.as_object())
            .map(|map| {
                map.values()
                    .filter_map(|node| {
                        node.get("aria")
                            .and_then(|a| a.get("label"))
                            .and_then(|l| l.as_str())
                            .map(str::to_string)
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    #[gpui::test]
    fn demo_books_company_page_figures_links_copy_and_mouse_back(cx: &mut TestAppContext) {
        let (_dir, b) = demo_books();
        let (view, cx) = open(cx, b.clone(), 1440.0, 3600.0);

        // Navigate through the sidebar link.
        click(cx, "nav-company");
        assert_eq!(route(&view, cx), Route::Company);
        assert!(drawn(cx, "company") && !drawn(cx, "unported"));

        for card_id in [
            "company-profile",
            "company-decisions",
            "company-owners",
            "company-periods",
            "company-documents",
            "company-assets",
            "company-schedules",
            "company-recurring",
            "company-vendors",
            "company-customers",
        ] {
            assert!(drawn(cx, card_id), "expected card {card_id}");
        }

        // Verify accessible figures match the model.
        let labels = a11y_labels(cx);
        let has_label = |needle: &str| labels.iter().any(|l| l.contains(needle));

        assert!(has_label("Juniper Studio LLC"));
        assert!(has_label("EIN: 00-0000000"));
        assert!(has_label("the demo · Jun 2, 2025"));
        assert!(has_label("Accounting basis: Accrual"));
        assert!(has_label("Receipt threshold: $25.00"));

        // Owners: equity balances match Books::balance_on.
        match model::owners_data(&b) {
            OwnersData::Equity(rows) => {
                assert!(!rows.is_empty());
                for row in &rows {
                    let expected = format!("{}: {}", row.label, fmt::accounting(row.balance));
                    assert!(has_label(&expected), "missing equity label `{expected}`");
                }
            }
            OwnersData::Members(_) => panic!("demo company has equity rows"),
        }

        // Profile copy: EIN and receipt threshold.
        click(cx, "company-copy-profile-ein");
        assert_eq!(
            cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
            Some("00-0000000")
        );
        assert_eq!(
            view.read_with(cx, |v, _| v.tab().unwrap().pages.company.copied.clone()),
            Some(SharedString::from("company-copy-profile-ein"))
        );

        click(cx, "company-copy-receipt-threshold");
        assert_eq!(
            cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
            Some("$25.00")
        );

        // Decisions: copy text and click project link, then mouse Back.
        let kept = model::kept_data(&b);
        let dec = &kept.decisions[0];
        click(cx, &format!("company-copy-decision-{}", dec.id));
        assert_eq!(
            cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
            Some(dec.decision_md.as_str())
        );
        let (proj_id, _) = dec.projects[0];
        click(
            cx,
            &format!("company-decision-{}-project-{proj_id}", dec.id),
        );
        assert_eq!(route(&view, cx), Route::Project(proj_id));
        mouse_back(cx);
        assert_eq!(route(&view, cx), Route::Company);

        // Periods: closing entry link opens Entry and mouse Back returns.
        let closed = b
            .ledger
            .list_periods()
            .into_iter()
            .find(|p| p.closing_entry.is_some())
            .expect("demo has a closed period");
        let closing_id = closed.closing_entry.unwrap();
        click(cx, &format!("company-period-{}-closing", closed.id));
        assert_eq!(route(&view, cx), Route::Entry(closing_id));
        mouse_back(cx);
        assert_eq!(route(&view, cx), Route::Company);

        // Company documents: open a document and an "Also on" chip, mouse Back returns.
        let subjects = model::company_document_subjects(&b);
        let docs = b.documents_for(&subjects);
        assert!(!docs.is_empty());
        click(cx, "company-documents-0");
        assert_eq!(route(&view, cx), Route::Document(docs[0].id));
        mouse_back(cx);
        assert_eq!(route(&view, cx), Route::Company);

        let (also_idx, also_target) = docs
            .iter()
            .enumerate()
            .find_map(|(i, d)| {
                b.links_of(d.id)
                    .iter()
                    .copied()
                    .find(|s| *s != Subject::Company)
                    .and_then(|s| b.subject_route(s).map(|r| (i, r)))
            })
            .expect("demo has a company document linked elsewhere");
        click(cx, &format!("company-documents-{also_idx}-also-0"));
        assert_eq!(route(&view, cx), also_target);
        mouse_back(cx);
        assert_eq!(route(&view, cx), Route::Company);

        // Fixed assets: verify figure + progress ratio, asset link, and asset register link.
        let assets = model::asset_rows(&b);
        assert_eq!(assets.len(), 1);
        let a = &assets[0];
        assert!(
            has_label(&a.book_value_text),
            "missing `{}`",
            a.book_value_text
        );
        if let Some((frac, label)) = &a.progress {
            assert!(has_label(label), "missing `{label}`");
            let track = bounds(cx, &format!("company-asset-{}-track", a.id)).unwrap();
            let fill = bounds(cx, &format!("company-asset-{}-fill", a.id)).unwrap();
            let ratio = f32::from(fill.size.width) / f32::from(track.size.width);
            assert!(
                (ratio - *frac).abs() < 0.02,
                "asset ratio {ratio} vs {frac}"
            );
        }
        click(cx, &format!("company-asset-{}", a.id));
        assert_eq!(route(&view, cx), Route::Asset(a.id));
        mouse_back(cx);
        assert_eq!(route(&view, cx), Route::Company);

        click(cx, "company-asset-register");
        assert_eq!(route(&view, cx), Route::Assets);
        mouse_back(cx);
        assert_eq!(route(&view, cx), Route::Company);

        // Amortization schedules: verify label + progress fill ratio.
        let schedules = model::schedule_rows(&b);
        assert_eq!(schedules.len(), 1);
        let sch = &schedules[0];
        if let Ok(m) = &sch.plan {
            assert!(has_label(&m.progress_label));
            let track = bounds(cx, &format!("company-schedule-{}-track", sch.id)).unwrap();
            let fill = bounds(cx, &format!("company-schedule-{}-fill", sch.id)).unwrap();
            let ratio = f32::from(fill.size.width) / f32::from(track.size.width);
            assert!(
                (ratio - m.frac).abs() < 0.02,
                "schedule ratio {ratio} vs {}",
                m.frac
            );
        }

        // Recurring entries: verify description, amount, and status.
        let recurring = model::recurring_rows(&b);
        assert_eq!(recurring.len(), 1);
        assert!(has_label(&recurring[0].description));
        assert!(has_label(&recurring[0].subtitle));

        // Vendors & Customers: verify figures and party links.
        let vendors = model::vendor_rows(&b);
        assert!(!vendors.is_empty());
        for v in &vendors {
            if let Some(paid) = &v.paid_text {
                assert!(has_label(paid), "missing vendor paid `{paid}`");
            }
        }
        let first_vendor = vendors.iter().find(|v| v.party.is_some()).unwrap();
        click(cx, &format!("company-vendor-{}", first_vendor.id));
        assert_eq!(route(&view, cx), Route::Party(first_vendor.party.unwrap()));
        mouse_back(cx);
        assert_eq!(route(&view, cx), Route::Company);

        let customers = model::customer_rows(&b);
        assert!(!customers.is_empty());
        for c in &customers {
            if let Some(owed) = &c.owed_text {
                assert!(has_label(owed), "missing customer owed `{owed}`");
            }
        }
        let first_cust = customers.iter().find(|c| c.party.is_some()).unwrap();
        click(cx, &format!("company-customer-{}", first_cust.id));
        assert_eq!(route(&view, cx), Route::Party(first_cust.party.unwrap()));
        mouse_back(cx);
        assert_eq!(route(&view, cx), Route::Company);
    }

    #[gpui::test]
    fn kept_cards_members_and_empty_states_over_synthetic_books(cx: &mut TestAppContext) {
        let mut b = Build::new("gpui-company-kept");
        let (cash, capital, rent) = (b.cash, b.capital, b.rent);
        let cap_b =
            b.s.add_account("3010", "Member B Capital", AccountType::Equity, None, false)
                .unwrap();
        let prepaid =
            b.s.add_account("1300", "Prepaid", AccountType::Asset, None, false)
                .unwrap();
        let insurance =
            b.s.add_account("6300", "Insurance", AccountType::Expense, None, false)
                .unwrap();
        let equip =
            b.s.add_account("1500", "Equipment", AccountType::Asset, None, false)
                .unwrap();
        let accum =
            b.s.add_account(
                "1510",
                "Accumulated Depreciation",
                AccountType::Asset,
                None,
                false,
            )
            .unwrap();
        let depr =
            b.s.add_account("6800", "Depreciation", AccountType::Expense, None, false)
                .unwrap();

        b.post(d(2026, 1, 2), cash, capital, 600_000);
        b.post(d(2026, 1, 2), cash, cap_b, 400_000);
        b.post(d(2026, 1, 2), prepaid, cash, 120_000);

        let src = |who: &str, on| KeptSource {
            decided_by: who.into(),
            decided_on: on,
            citation: None,
            note: None,
        };
        b.s.set_convention(&NewConvention {
            id: "joint-money".into(),
            title: "Joint money".into(),
            kind: ConventionKind::Policy,
            body_md: "Owner funds are 60/40.\nUnless Tobin says otherwise.".into(),
            structured: None,
            source: src("Tobin Harlow", d(2026, 1, 3)),
        })
        .unwrap();
        b.s.set_convention(&NewConvention {
            id: "old-way".into(),
            title: "The old way".into(),
            kind: ConventionKind::Policy,
            body_md: "Gone now.".into(),
            structured: None,
            source: src("Tobin Harlow", d(2026, 1, 3)),
        })
        .unwrap();
        b.s.retire_convention("old-way", "replaced", &src("Tobin Harlow", d(2026, 1, 4)))
            .unwrap();

        let first =
            b.s.record_decision(&NewDecision {
                subject: "Old threshold".into(),
                decision_md: "Superseded.".into(),
                decided_by: vec!["Tobin Harlow".into()],
                decided_on: d(2026, 1, 5),
                evidence_attachment: None,
                supersedes: None,
                citation: None,
                projects: vec![],
            })
            .unwrap();
        b.s.record_decision(&NewDecision {
            subject: "Materiality policy".into(),
            decision_md: "Expense up to $2,500.".into(),
            decided_by: vec!["Tobin Harlow".into(), "Morgan Ellis".into()],
            decided_on: d(2026, 1, 6),
            evidence_attachment: None,
            supersedes: Some(first),
            citation: None,
            projects: vec![],
        })
        .unwrap();

        b.s.raise_open_item(&NewOpenItem {
            title: "Mail IRS letter".into(),
            detail_md: None,
            due: Some(d(2026, 3, 1)),
            source: src("Tobin Harlow", d(2026, 2, 1)),
        })
        .unwrap();
        b.s.raise_open_item(&NewOpenItem {
            title: "Close October".into(),
            detail_md: None,
            due: Some(d(2026, 10, 15)),
            source: src("Tobin Harlow", d(2026, 2, 1)),
        })
        .unwrap();
        let resolved =
            b.s.raise_open_item(&NewOpenItem {
                title: "Already done".into(),
                detail_md: None,
                due: None,
                source: src("Tobin Harlow", d(2026, 2, 1)),
            })
            .unwrap();
        b.s.resolve_open_item(resolved, "done", &src("Tobin Harlow", d(2026, 2, 2)))
            .unwrap();

        let usd = |c: i64| Money::new(cents(c), Currency::USD);
        b.s.register_schedule(NewSchedule {
            description: "Insurance plan".into(),
            kind: ScheduleKind::PrepaidExpense,
            total: usd(120_000),
            start: d(2026, 1, 1),
            months: 12,
            balance_account: prepaid,
            pl_account: insurance,
            convention: ScheduleConvention::MonthlyEven,
        })
        .unwrap();
        b.s.run_schedules(d(2026, 3, 31)).unwrap();

        // Future-acquired asset & disposed asset.
        b.s.register_asset(NewAsset {
            description: "Future server".into(),
            in_service_date: d(2026, 12, 1),
            cost: usd(200_000),
            salvage_value: usd(0),
            useful_life_months: 36,
            cost_account: equip,
            accum_depr_account: accum,
            expense_account: depr,
        })
        .unwrap();
        let disp =
            b.s.register_asset(NewAsset {
                description: "Old printer".into(),
                in_service_date: d(2026, 1, 1),
                cost: usd(50_000),
                salvage_value: usd(0),
                useful_life_months: 12,
                cost_account: equip,
                accum_depr_account: accum,
                expense_account: depr,
            })
            .unwrap();
        b.s.dispose_asset(disp, d(2026, 2, 1), usd(10_000), cash, depr)
            .unwrap();

        // Schedule with due periods (not run yet).
        b.s.register_schedule(NewSchedule {
            description: "Software license".into(),
            kind: ScheduleKind::PrepaidExpense,
            total: usd(60_000),
            start: d(2026, 1, 1),
            months: 6,
            balance_account: prepaid,
            pl_account: insurance,
            convention: ScheduleConvention::MonthlyEven,
        })
        .unwrap();

        // Ended recurring entry.
        b.s.register_recurring(NewRecurring {
            description: "One-time rent".into(),
            lines: vec![
                (rent, Side::Debit, usd(50_000)),
                (cash, Side::Credit, usd(50_000)),
            ],
            frequency: Frequency::Monthly,
            start: d(2026, 1, 1),
            end: Some(d(2026, 1, 31)),
        })
        .unwrap();
        b.s.run_recurring(d(2026, 1, 31)).unwrap();

        // Multi-member ownership settings + timezone.
        let toml = "[company]\nname = \"Partner Studio LLC\"\ntimezone = \"America/Los_Angeles\"\n\
            [[company.members]]\nname = \"Tobin Harlow\"\nshare = \"60%\"\ncapital_account = \"3000\"\n\
            [[company.members]]\nname = \"Morgan Ellis\"\nshare = \"40%\"\ncapital_account = \"3010\"\n";
        let import =
            ledger_config::codec::import(toml, None, b.s.ledger().settings(), "USD").unwrap();
        b.s.adopt_settings(&import.changes, &src("Tobin Harlow", d(2026, 1, 1)))
            .unwrap();

        let corp_vendor = b.s.add_vendor("Acme Corp").unwrap();
        b.s.set_vendor_1099(
            corp_vendor,
            &ledger_core::Dated1099::from_beginning(
                ledger_core::Decision1099::NotReportable {
                    kind: ledger_core::ExemptReason::Corporation,
                    reason: "Corporation".into(),
                },
                Some(src("Tobin Harlow", d(2026, 1, 1))),
            ),
            None,
        )
        .unwrap();
        b.s.add_vendor("Pending Vendor").unwrap();

        let acme = b.s.add_customer("Acme").unwrap();
        b.s.add_customer("Gamma").unwrap();
        b.s.create_invoice(
            acme,
            d(2026, 3, 1),
            d(2026, 4, 1),
            vec![DocumentLine {
                description: "work".into(),
                amount: cents(120_000),
                class_id: None,
                account: None,
                quantity: None,
                unit_price: None,
            }],
        )
        .unwrap();

        let (_dir, books) = b.books();
        let books = Arc::new(books);
        let (view, cx) = open(cx, books.clone(), 1440.0, 3600.0);
        view.update(cx, |v, cx| v.go(Route::Company, cx));
        cx.run_until_parked();

        assert!(drawn(cx, "company-conventions"));
        assert!(drawn(cx, "company-decisions"));
        assert!(drawn(cx, "company-open-items"));
        assert!(drawn(cx, "company-periods-empty"));
        assert!(!drawn(cx, "company-vendors-empty"));

        let labels = a11y_labels(cx);
        let has_label = |needle: &str| labels.iter().any(|l| l.contains(needle));
        let has_exact = |exact: &str| labels.iter().any(|l| l == exact);

        // Convention shows first line summary, copies full body_md.
        assert!(has_label("Owner funds are 60/40."));
        assert!(!has_label("Unless Tobin says otherwise"));
        assert!(!has_label("The old way"));
        click(cx, "company-copy-convention-joint-money");
        assert_eq!(
            cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
            Some("Owner funds are 60/40.\nUnless Tobin says otherwise.")
        );

        // Decisions: standing shown, superseded omitted.
        assert!(has_label("Materiality policy"));
        assert!(has_label("Tobin Harlow and Morgan Ellis · Jan 6, 2026"));
        assert!(!has_label("Old threshold"));

        // Open items: overdue vs due today vs resolved.
        assert!(has_label("Mail IRS letter, overdue since Mar 1, 2026"));
        assert!(has_label("Close October, due Oct 15, 2026"));
        assert!(!has_label("Already done"));

        // Members: shares + capital balances.
        assert!(has_label("Tobin Harlow (60%): $6,000.00"));
        assert!(has_label("Morgan Ellis (40%): $4,000.00"));

        // Schedule: 3/12 months = 25%, plus due pill on unrun schedule.
        assert!(has_label("$300.00 of $1,200.00 recognized · $900.00 left"));
        assert!(has_label("6 due"));
        let track = bounds(cx, "company-schedule-1-track").unwrap();
        let fill = bounds(cx, "company-schedule-1-fill").unwrap();
        let ratio = f32::from(fill.size.width) / f32::from(track.size.width);
        assert!((ratio - 0.25).abs() < 0.02, "ratio {ratio}");

        // Future asset, disposed asset, timezone, 1099 NotReportable, ended recurring, customer owed vs zero.
        assert!(has_label("Time zone: America/Los_Angeles"));
        assert!(has_label("not on the books until Dec 1, 2026"));
        assert!(has_label("disposed Feb 1, 2026: it left the books"));
        assert!(has_label("Acme Corp, No 1099"));
        assert!(has_exact("Pending Vendor"));
        assert!(has_label("ended"));
        assert!(has_label("Acme, owes $1,200.00"));
        assert!(has_exact("Gamma"));
        assert!(!has_label("owes $0.00"));

        // Minimal empty books hide optional cards and show empty states.
        let mut empty_b = Build::new("gpui-company-empty");
        empty_b
            .s
            .set_convention(&NewConvention {
                id: "retired".into(),
                title: "Retired".into(),
                kind: ConventionKind::Policy,
                body_md: "Old".into(),
                structured: None,
                source: src("Tobin Harlow", d(2026, 1, 1)),
            })
            .unwrap();
        empty_b
            .s
            .retire_convention("retired", "done", &src("Tobin Harlow", d(2026, 1, 2)))
            .unwrap();
        let (_empty_dir, empty_books) = empty_b.books();
        let (empty_view, ecx) = open(cx, Arc::new(empty_books), 1440.0, 1200.0);
        empty_view.update(ecx, |v, cx| v.go(Route::Company, cx));
        ecx.run_until_parked();
        assert!(drawn(ecx, "company-profile-empty"));
        assert!(drawn(ecx, "company-periods-empty"));
        assert!(drawn(ecx, "company-vendors-empty"));
        assert!(drawn(ecx, "company-customers-empty"));
        assert!(!drawn(ecx, "company-conventions"));
        assert!(!drawn(ecx, "company-decisions"));
        assert!(!drawn(ecx, "company-open-items"));
        assert!(!drawn(ecx, "company-assets"));
        assert!(!drawn(ecx, "company-schedules"));
        assert!(!drawn(ecx, "company-recurring"));
    }

    #[gpui::test]
    fn fits_360x400_rail_and_1440x920_desktop(cx: &mut TestAppContext) {
        let (_dir, b) = demo_books();
        let (view, cx) = open(cx, b, 360.0, 400.0);
        view.update(cx, |v, cx| v.go(Route::Company, cx));
        cx.run_until_parked();

        // 360x400 rail: sidebar is 60px, everything fits inside [60, 360], columns stack.
        let rail = bounds(cx, "sidebar").unwrap();
        assert_eq!(rail.size.width, px(RAIL_W));
        for sel in [
            "company",
            "company-profile",
            "company-copy-profile-ein",
            "company-copy-profile-address",
            "company-decisions",
            "company-owners",
            "company-periods",
            "company-documents",
            "company-assets",
            "company-asset-register",
            "company-schedules",
            "company-recurring",
            "company-vendors",
            "company-customers",
        ] {
            let r = bounds(cx, sel).unwrap_or_else(|| panic!("missing `{sel}` at 360x400"));
            assert!(
                r.left() >= px(RAIL_W - 0.5) && r.right() <= px(360.5),
                "`{sel}` overflows 360x400 rail: {r:?}"
            );
        }
        let prof = bounds(cx, "company-profile").unwrap();
        let own = bounds(cx, "company-owners").unwrap();
        assert!(
            own.top() >= prof.bottom() - px(1.0),
            "owners should stack below profile at 360x400: prof={prof:?}, own={own:?}"
        );
        let vend = bounds(cx, "company-vendors").unwrap();
        let cust = bounds(cx, "company-customers").unwrap();
        assert!(
            cust.top() >= vend.bottom() - px(1.0),
            "customers should stack below vendors at 360x400: vend={vend:?}, cust={cust:?}"
        );

        // 1440x920 desktop: full sidebar 224px, pairs sit side by side, nothing overflows 1440px.
        cx.simulate_resize(size(px(1440.0), px(920.0)));
        cx.run_until_parked();
        let side = bounds(cx, "sidebar").unwrap();
        assert_eq!(side.size.width, px(SIDEBAR_W));
        for sel in [
            "company",
            "company-profile",
            "company-decisions",
            "company-owners",
            "company-periods",
            "company-documents",
            "company-assets",
            "company-schedules",
            "company-recurring",
            "company-vendors",
            "company-customers",
        ] {
            let r = bounds(cx, sel).unwrap_or_else(|| panic!("missing `{sel}` at 1440x920"));
            assert!(
                r.left() >= px(SIDEBAR_W - 0.5) && r.right() <= px(1440.5),
                "`{sel}` overflows 1440x920: {r:?}"
            );
        }
        let prof_w = bounds(cx, "company-profile").unwrap();
        let own_w = bounds(cx, "company-owners").unwrap();
        assert!(
            own_w.left() >= prof_w.right() - px(1.0),
            "owners should sit beside profile at 1440x920: prof={prof_w:?}, own={own_w:?}"
        );
        let vend_w = bounds(cx, "company-vendors").unwrap();
        let cust_w = bounds(cx, "company-customers").unwrap();
        assert!(
            cust_w.left() >= vend_w.right() - px(1.0),
            "customers should sit beside vendors at 1440x920: vend={vend_w:?}, cust={cust_w:?}"
        );
    }
}
