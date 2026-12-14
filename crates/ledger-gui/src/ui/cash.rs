//! Cash, drawn natively: what's in the bank, where it's been going, how
//! long it lasts, and what's coming in and out next. Every number comes
//! from the egui page's model (pages/cash.rs: `tiles`, `months_in_out`,
//! `runway_of`, `upcoming`, `biggest_outflows_of`); this module lays it
//! out. Also the small pieces the financial pages share: [`bars`] and
//! [`money_row`].

use super::app::WbApp;
use super::charts;
use super::kit::{self, OnPick};
use super::page::PageCx;
use super::theme::Palette;
use crate::fmt;
use crate::nav::Route;
use crate::pages::accounts::RegisterRange;
use crate::pages::cash::{self as model, Runway};
use egui_phosphor::regular as icon;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, Context, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement, Role,
    SharedString, StatefulInteractiveElement, Styled, canvas, div, fill, point, px, size,
};
use rust_decimal::Decimal;
use std::rc::Rc;
use std::sync::Arc;

/// Side by side from this content width (egui: columns(980)).
pub const SPLIT_MIN: f32 = 980.0;

/// The Cash page.
pub fn render(pc: &PageCx<'_>, cx: &mut Context<WbApp>) -> AnyElement {
    let b = pc.books;
    let p = pc.p;
    let page = div()
        .id("cash")
        .debug_selector(|| "cash".to_string())
        .role(Role::Region)
        .aria_label("Cash")
        .w_full()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(kit::page_lead(model::headline(b), pc.narrow, &p));
    if b.cash_accounts.is_empty() {
        return page
            .child(
                kit::card(&p)
                    .id("cash-empty")
                    .debug_selector(|| "cash-empty".to_string())
                    .role(Role::Status)
                    .child(kit::empty(
                        icon::BANK,
                        "No cash accounts found",
                        "Name an asset account \"checking\", \"savings\", or \"cash\", or ask your assistant to set the books' cash accounts.",
                        &p,
                    )),
            )
            .into_any_element();
    }
    let side = pc.width >= SPLIT_MIN;
    let col_w = if side {
        (pc.width - 16.0) / 2.0
    } else {
        pc.width
    };
    // Tiles: up to four across.
    let tiles = model::tiles(b);
    let max = tiles.len().clamp(1, 4);
    let tiles: Vec<AnyElement> = tiles
        .into_iter()
        .enumerate()
        .map(|(i, t)| {
            let color = if t.card || t.delta.is_zero() {
                p.muted
            } else if t.delta > Decimal::ZERO {
                p.positive
            } else {
                p.negative
            };
            let id = t.account;
            let spark = (t.spark.len() > 1)
                .then(|| charts::sparkline(t.spark.clone(), p.accent).into_any_element());
            tile(
                &format!("cash-tile-{i}"),
                t.label.clone(),
                fmt::dollars(t.balance),
                Some((t.sub(), color)),
                spark,
                &p,
                cx.listener(move |this, _, _, cx| open_account(this, id, cx)),
            )
            .into_any_element()
        })
        .collect();
    let months = model::months_in_out(b);
    let groups: Vec<Group> = months
        .iter()
        .map(|(s, i, o)| Group {
            label: s.format("%b").to_string(),
            full_label: s.format("%B %Y").to_string(),
            values: vec![*i, *o],
        })
        .collect();
    let charts_row = split(
        "cash-charts",
        side,
        kit::titled_card(
            "cash-balance-card",
            &p,
            "Cash balance",
            None,
            charts::balance_line(
                Arc::new(b.cash_history()),
                b.today,
                p,
                if pc.narrow { 180.0 } else { 240.0 },
            ),
        )
        .into_any_element(),
        kit::titled_card(
            "cash-months-card",
            &p,
            "Money in and out by month",
            None,
            bars(
                "cash-month",
                &groups,
                &[("In", p.series[1]), ("Out", p.series[2])],
                p,
                col_w,
                None,
            ),
        )
        .into_any_element(),
    );
    let lower = split(
        "cash-lower",
        side,
        runway(pc).into_any_element(),
        coming_up(pc, cx),
    );
    page.child(kit::grid("cash-tiles", pc.width, 200.0, max, tiles))
        .child(charts_row)
        .child(lower)
        .child(biggest_outflows(pc, cx))
        .into_any_element()
}

/// Open an account's register on its default dates (a tile is unrelated
/// to any report's range).
fn open_account(this: &mut WbApp, id: u64, cx: &mut Context<WbApp>) {
    if let Some(t) = this.tab_mut() {
        t.pages.account_range = RegisterRange::Default;
    }
    this.go(Route::Account(id), cx);
}

/// A tile (egui's widgets::kpi) whose label is the account's: a button
/// that opens it.
pub fn tile(
    id: &str,
    label: String,
    value: String,
    sub: Option<(String, Hsla)>,
    spark: Option<AnyElement>,
    p: &Palette,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    let sel = id.to_string();
    let hover = p.hover;
    div()
        .id(SharedString::from(sel.clone()))
        .debug_selector(move || sel.clone())
        .role(Role::Button)
        .aria_label(format!("{label}: {value}"))
        .flex_1()
        .min_w(px(0.0))
        .min_h(px(96.0))
        .p(px(14.0))
        .rounded(px(12.0))
        .bg(p.surface)
        .border_1()
        .border_color(p.border)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .on_click(on_click)
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .text_size(px(12.5))
                .text_color(p.muted)
                .overflow_x_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(label),
        )
        .child(
            div()
                .text_size(px(22.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text)
                .overflow_x_hidden()
                .whitespace_nowrap()
                .child(value),
        )
        .children(sub.map(|(t, c)| div().text_size(px(12.0)).text_color(c).child(t)))
        .children(spark)
}

/// Two pieces side by side when `side`, else stacked.
pub fn split(id: &'static str, side: bool, a: AnyElement, b: AnyElement) -> AnyElement {
    div()
        .id(id)
        .debug_selector(move || id.to_string())
        .w_full()
        .flex()
        .gap(px(16.0))
        .map(|d| {
            if side {
                d.flex_row().items_start()
            } else {
                d.flex_col()
            }
        })
        .child(div().flex_1().min_w(px(0.0)).child(a))
        .child(div().flex_1().min_w(px(0.0)).child(b))
        .into_any_element()
}

fn big(label: &'static str, value: String, color: Hsla, p: &Palette) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(div().text_size(px(12.5)).text_color(p.muted).child(label))
        .child(
            div()
                .text_size(px(22.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color)
                .child(value),
        )
}

fn runway(pc: &PageCx<'_>) -> impl IntoElement {
    let b = pc.books;
    let p = pc.p;
    let r = model::runway_of(b);
    let body = div()
        .id("runway")
        .debug_selector(|| "runway".to_string())
        .flex()
        .flex_col()
        .gap(px(8.0));
    let body = match r {
        Runway::NeedsMonth => body.child(
            div()
                .text_size(px(13.0))
                .text_color(p.muted)
                .child("Needs at least one full month of books."),
        ),
        Runway::TooLarge => body.child(
            div()
                .text_size(px(13.0))
                .text_color(p.muted)
                .child("The figures are too large to compute."),
        ),
        Runway::Burning {
            net,
            months_left,
            out,
            months,
        } => body
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(32.0))
                    .child(big(
                        "Average monthly net cash flow",
                        model::signed_dollars(net),
                        p.negative,
                        &p,
                    ))
                    .child(big(
                        "Runway",
                        months_left
                            .map_or_else(|| fmt::CANT_COMPUTE.into(), |m| format!("{m} months")),
                        p.text,
                        &p,
                    ))
                    .child(big(
                        "Cash runs out around",
                        out.map_or_else(|| "beyond any calendar date".into(), fmt::month),
                        p.warning,
                        &p,
                    )),
            )
            .child(note(model::runway_note(b, months), &p)),
        Runway::Growing { net, months } => body
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(32.0))
                    .child(big(
                        "Average monthly net cash flow",
                        model::signed_dollars(net),
                        p.positive,
                        &p,
                    ))
                    .child(big("Runway", "Cash is growing".into(), p.positive, &p)),
            )
            .child(note(model::runway_note(b, months), &p)),
    };
    kit::titled_card("runway-card", &p, "Burn and runway", None, body)
}

fn note(text: String, p: &Palette) -> impl IntoElement {
    div().text_size(px(12.0)).text_color(p.faint).child(text)
}

fn coming_up(pc: &PageCx<'_>, cx: &mut Context<WbApp>) -> AnyElement {
    let b = pc.books;
    let p = pc.p;
    let items = model::upcoming(b);
    let right = div()
        .text_size(px(12.0))
        .text_color(p.muted)
        .child("open invoices, bills, recurring")
        .into_any_element();
    let body = if items.is_empty() {
        kit::empty(
            icon::CALENDAR_CHECK,
            "Nothing scheduled",
            "No open invoices, bills, or recurring entries due soon.",
            &p,
        )
        .into_any_element()
    } else {
        let (inflow, outflow) = model::upcoming_totals(&items);
        let routes: Vec<Option<Route>> = items.iter().map(|i| i.route.clone()).collect();
        let pick: OnPick = Rc::new({
            let view = cx.entity().downgrade();
            move |i, _, cx| {
                if let Some(r) = routes.get(i).cloned().flatten() {
                    view.update(cx, |this, cx| this.go(r, cx)).ok();
                }
            }
        });
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .id("upcoming-totals")
                    .debug_selector(|| "upcoming-totals".to_string())
                    .text_size(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.text)
                    .child(format!(
                        "Expected in {} · expected out {}",
                        fmt::dollars_or(inflow),
                        fmt::dollars_or(outflow)
                    )),
            )
            .child(
                div()
                    .id("upcoming-list")
                    .max_h(px(260.0))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .children(items.iter().enumerate().map(|(i, it)| {
                        let (txt, c) = match it.amount {
                            Some(a) if a > Decimal::ZERO => {
                                (format!("+{}", fmt::money(a)), p.positive)
                            }
                            a => (fmt::money_or(a), p.text),
                        };
                        money_row(
                            "upcoming",
                            i,
                            fmt::date_short(it.date),
                            if it.date < b.today {
                                p.negative
                            } else {
                                p.muted
                            },
                            it.label.clone(),
                            txt,
                            c,
                            &p,
                            pick.clone(),
                        )
                    })),
            )
            .into_any_element()
    };
    kit::titled_card("coming-up-card", &p, "Coming up", Some(right), body).into_any_element()
}

fn biggest_outflows(pc: &PageCx<'_>, cx: &mut Context<WbApp>) -> AnyElement {
    let b = pc.books;
    let p = pc.p;
    let out = model::biggest_outflows_of(b);
    let ids: Vec<u64> = out.iter().map(|e| e.id).collect();
    let view = cx.entity().downgrade();
    let pick: OnPick = Rc::new(move |i, _, cx| {
        if let Some(id) = ids.get(i).copied() {
            view.update(cx, |this, cx| this.go(Route::Entry(id), cx))
                .ok();
        }
    });
    let body = div().flex().flex_col().when(out.is_empty(), |d| {
        d.child(kit::empty(icon::ARROW_UP_RIGHT, "No payments", "", &p))
    });
    let body = body.children(out.iter().enumerate().map(|(i, e)| {
        money_row(
            "outflow",
            i,
            fmt::date_short(e.date),
            p.muted,
            e.description.clone(),
            fmt::money_or(e.cash_effect),
            p.text,
            &p,
            pick.clone(),
        )
    }));
    kit::titled_card(
        "outflows-card",
        &p,
        "Biggest payments, last 30 days",
        None,
        body,
    )
    .into_any_element()
}

/// A row: a date, a label that clips, an exact amount at the right; a
/// button (selector `{id}-{i}`) that `on_pick` opens.
#[allow(clippy::too_many_arguments)]
pub fn money_row(
    id: &'static str,
    i: usize,
    date: String,
    date_color: Hsla,
    label: String,
    amount: String,
    amount_color: Hsla,
    p: &Palette,
    on_pick: OnPick,
) -> impl IntoElement {
    let hover = p.hover;
    let aria: SharedString = format!("{date}, {label}, {amount}").into();
    div()
        .id((id, i))
        .debug_selector(move || format!("{id}-{i}"))
        .role(Role::Button)
        .aria_label(aria)
        .w_full()
        .min_h(px(30.0))
        .px(px(6.0))
        .rounded(px(6.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .on_click(move |_, w, cx| on_pick(i, w, cx))
        .child(
            div()
                .w(px(58.0))
                .flex_shrink_0()
                .text_size(px(12.5))
                .text_color(date_color)
                .child(date),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .overflow_x_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_size(px(13.0))
                .text_color(p.text)
                .child(label),
        )
        .child(
            div()
                .flex_shrink_0()
                .text_right()
                .text_size(px(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(amount_color)
                .child(amount),
        )
}

/// One group of bars.
#[derive(Clone, Debug)]
pub struct Group {
    pub label: String,
    pub full_label: String,
    pub values: Vec<Decimal>,
}

/// Grouped bars (one per series) over a zero line, a legend above; each
/// group a button (selector `{id}-{i}`) when `on_pick` is given.
pub fn bars(
    id: &'static str,
    groups: &[Group],
    series: &[(&'static str, Hsla)],
    p: Palette,
    width: f32,
    on_pick: Option<OnPick>,
) -> impl IntoElement {
    let (lo, hi, _) = charts::axis(groups.iter().flat_map(|g| g.values.iter().copied()))
        .unwrap_or((Decimal::ZERO, Decimal::ONE, vec![Decimal::ZERO]));
    let plot_h = 180.0f32;
    let gw = (width - 32.0).max(120.0) / groups.len().max(1) as f32;
    let every = (34.0 / gw).ceil().max(1.0) as usize;
    let total = groups.len();
    let colors: Vec<Hsla> = series.iter().map(|s| s.1).collect();
    let names: Vec<&'static str> = series.iter().map(|s| s.0).collect();
    let hover = p.hover;
    div()
        .id(id)
        .debug_selector(move || id.to_string())
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(px(12.0))
                .children(series.iter().map(|(name, color)| {
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(5.0))
                        .child(div().w(px(10.0)).h(px(10.0)).rounded(px(3.0)).bg(*color))
                        .child(div().text_size(px(12.0)).text_color(p.muted).child(*name))
                })),
        )
        .child(
            div()
                .w_full()
                .h(px(plot_h + 22.0))
                .flex()
                .flex_row()
                .children(groups.iter().enumerate().map(|(i, g)| {
                    let vals = g.values.clone();
                    let colors = colors.clone();
                    let bars = canvas(
                        |_, _, _| (),
                        move |b, (), window, _| {
                            let y_of = |v: Decimal| {
                                b.origin.y + b.size.height * (1.0 - charts::position(v, lo, hi))
                            };
                            let y0 = y_of(Decimal::ZERO);
                            let n = vals.len().max(1) as f32;
                            let bw = ((f32::from(b.size.width) * 0.72 - 2.0 * (n - 1.0)) / n)
                                .clamp(2.0, 18.0);
                            let start =
                                b.origin.x + (b.size.width - px(bw * n + 2.0 * (n - 1.0))) * 0.5;
                            window.paint_quad(fill(
                                gpui::Bounds::new(
                                    point(b.origin.x, y0),
                                    size(b.size.width, px(1.0)),
                                ),
                                p.border,
                            ));
                            for (k, (&v, &col)) in vals.iter().zip(&colors).enumerate() {
                                let y = y_of(v);
                                let t = y0.min(y);
                                let bot = y0.max(y).max(t + px(1.5));
                                let x = start + px(k as f32 * (bw + 2.0));
                                window.paint_quad(fill(
                                    gpui::Bounds::new(point(x, t), size(px(bw), bot - t)),
                                    col,
                                ));
                            }
                        },
                    )
                    .w_full()
                    .h(px(plot_h));
                    let label = if (total - 1 - i).is_multiple_of(every) {
                        g.label.clone()
                    } else {
                        String::new()
                    };
                    let aria = format!(
                        "{}: {}",
                        g.full_label,
                        names
                            .iter()
                            .zip(&g.values)
                            .map(|(n, v)| format!("{} {}", n.to_lowercase(), fmt::dollars(*v)))
                            .collect::<Vec<_>>()
                            .join(", ")
                    );
                    let cell = div()
                        .id((id, i))
                        .debug_selector(move || format!("{id}-{i}"))
                        .role(if on_pick.is_some() {
                            Role::Button
                        } else {
                            Role::Image
                        })
                        .aria_label(aria)
                        .flex_1()
                        .min_w(px(10.0))
                        .h_full()
                        .rounded(px(6.0))
                        .flex()
                        .flex_col()
                        .child(bars)
                        .child(
                            div()
                                .h(px(22.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(11.0))
                                .text_color(p.faint)
                                .child(label),
                        );
                    match &on_pick {
                        Some(f) => {
                            let f = f.clone();
                            cell.cursor_pointer()
                                .hover(move |s| s.bg(hover))
                                .on_click(move |_, w, cx| f(i, w, cx))
                        }
                        None => cell,
                    }
                })),
        )
}
