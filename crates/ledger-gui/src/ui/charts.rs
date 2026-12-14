//! GPUI charts over the books' own numbers (the egui viewer's charts.rs,
//! drawn natively): a sparkline, the cash step line, grouped monthly bars
//! and ranked horizontal bars. Amounts stay `Decimal` until the last step:
//! only a dimensionless screen position crosses to floating point.

use super::theme::{Palette, ui_font};
use crate::fmt;
use chrono::{Days, NaiveDate};
use gpui::prelude::FluentBuilder;
use gpui::{
    App, Bounds, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement, PathBuilder,
    Pixels, Role, SharedString, StatefulInteractiveElement, Styled, TextAlign, TextRun, Window,
    canvas, div, fill, point, px, size,
};
use ledger_core::kernel::Amount;
use rust_decimal::Decimal;
use std::sync::Arc;

/// Where `value` sits between `lo` and `hi`, 0 to 1 (0 when it can't be
/// worked out).
pub fn position(value: Decimal, lo: Decimal, hi: Decimal) -> f32 {
    Amount::checked_sub(hi, lo)
        .and_then(|span| Amount::checked_div(Amount::checked_sub(value, lo)?, span))
        .map(|x| x.clamp(Decimal::ZERO, Decimal::ONE))
        .and_then(|x| x.try_into().ok())
        .unwrap_or(0.0)
}

/// The axis over `values`: zero included, grid lines on 1, 2 or 5 times a
/// power of ten, about four of them. `None` when the span is too large to
/// work out.
pub fn axis(values: impl Iterator<Item = Decimal>) -> Option<(Decimal, Decimal, Vec<Decimal>)> {
    let (min, max) = values.fold((Decimal::ZERO, Decimal::ZERO), |(lo, hi), x| {
        (lo.min(x), hi.max(x))
    });
    let span = Amount::checked_sub(max, min)?;
    let mut step = Decimal::ONE;
    let mut magnitude = Decimal::ONE;
    for factor in [2, 5, 10].into_iter().cycle() {
        if Amount::checked_mul(step, Decimal::from(4)).is_none_or(|limit| limit >= span) {
            break;
        }
        step = Amount::checked_mul(magnitude, Decimal::from(factor))?;
        if factor == 10 {
            magnitude = step;
        }
    }
    let lo = Amount::checked_mul(step, Amount::checked_div(min, step)?.floor())?;
    let hi = Amount::checked_mul(step, Amount::checked_div(max, step)?.ceil())?
        .max(if min == max { step } else { max });
    let mut ticks = vec![lo];
    while let Some(&last) = ticks.last()
        && last < hi
        && ticks.len() < 64
    {
        ticks.push(Amount::checked_add(last, step)?);
    }
    Some((lo, hi, ticks))
}

struct Label {
    origin: gpui::Point<Pixels>,
    color: Hsla,
    align: TextAlign,
    width: Pixels,
}

fn paint_label(text: String, l: Label, window: &mut Window, cx: &mut App) {
    let size = px(11.0);
    let run = TextRun {
        len: text.len(),
        font: ui_font(FontWeight::NORMAL),
        color: l.color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let shaped = window
        .text_system()
        .shape_line(SharedString::from(text), size, &[run], None);
    let _ = shaped.paint(l.origin, size * 1.25, l.align, Some(l.width), window, cx);
}

/// A small trend line (the Cash KPI's last twelve month ends).
pub fn sparkline(values: Vec<Decimal>, color: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            if values.len() < 2 || bounds.size.width <= px(2.0) {
                return;
            }
            let lo = values.iter().copied().fold(Decimal::MAX, Decimal::min);
            let hi = values.iter().copied().fold(Decimal::MIN, Decimal::max);
            let n = (values.len() - 1) as f32;
            let mut pb = PathBuilder::stroke(px(1.5));
            for (i, v) in values.iter().enumerate() {
                let x = bounds.origin.x + bounds.size.width * (i as f32 / n);
                let y = bounds.origin.y + bounds.size.height * (1.0 - position(*v, lo, hi));
                if i == 0 {
                    pb.move_to(point(x, y));
                } else {
                    pb.line_to(point(x, y));
                }
            }
            if let Ok(path) = pb.build() {
                window.paint_path(path, color);
            }
        },
    )
    .w_full()
    .h(px(24.0))
}

/// A balance over time as a step line with a soft fill (egui's
/// charts::balance_line): `points` are (date, balance after that day),
/// drawn through `until`.
pub fn balance_line(
    points: Arc<Vec<(NaiveDate, Decimal)>>,
    until: NaiveDate,
    p: Palette,
    height: f32,
) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, cx| {
            if points.is_empty() || bounds.size.width <= px(80.0) {
                return;
            }
            let Some((lo, hi, ticks)) = axis(points.iter().map(|(_, v)| *v)) else {
                return;
            };
            let first = points[0].0;
            let last = until.max(points[points.len() - 1].0);
            let days = (last - first).num_days().max(1) as f64;
            let (left, top, right, bottom) = (px(54.0), px(6.0), px(8.0), px(22.0));
            let w = (bounds.size.width - left - right).max(px(20.0));
            let h = (bounds.size.height - top - bottom).max(px(20.0));
            let x0 = bounds.origin.x + left;
            let y1 = bounds.origin.y + top + h;
            let x_of = |d: NaiveDate| {
                x0 + w * (((d - first).num_days() as f64 / days).clamp(0.0, 1.0) as f32)
            };
            let y_of = |v: Decimal| y1 - h * position(v, lo, hi);
            for &t in &ticks {
                let y = y_of(t);
                window.paint_quad(fill(Bounds::new(point(x0, y), size(w, px(1.0))), p.border));
                paint_label(
                    fmt::compact(t),
                    Label {
                        origin: point(bounds.origin.x, y - px(7.0)),
                        color: p.faint,
                        align: TextAlign::Right,
                        width: left - px(8.0),
                    },
                    window,
                    cx,
                );
            }
            let n = ((f32::from(w) / 90.0) as usize).clamp(1, 4);
            for i in 0..=n {
                let d = first
                    .checked_add_days(Days::new(((days * i as f64) / n as f64).round() as u64))
                    .map_or(last, |d| d.min(last));
                let x = x_of(d);
                let (ox, align) = if i == 0 {
                    (x, TextAlign::Left)
                } else if i == n {
                    (x - px(64.0), TextAlign::Right)
                } else {
                    (x - px(32.0), TextAlign::Center)
                };
                paint_label(
                    fmt::date_short(d),
                    Label {
                        origin: point(ox, y1 + px(5.0)),
                        color: p.faint,
                        align,
                        width: px(64.0),
                    },
                    window,
                    cx,
                );
            }
            let mut pts: Vec<gpui::Point<Pixels>> = Vec::with_capacity(points.len() * 2 + 1);
            for (i, (d, v)) in points.iter().enumerate() {
                let x = x_of(*d);
                if i > 0
                    && let Some(prev) = pts.last()
                {
                    pts.push(point(x, prev.y));
                }
                pts.push(point(x, y_of(*v)));
            }
            if let Some(prev) = pts.last() {
                pts.push(point(x_of(last), prev.y));
            }
            let base = y_of(Decimal::ZERO);
            let mut soft = p.accent;
            soft.a = 0.12;
            for s in pts.windows(2) {
                if s[0].y == s[1].y && s[1].x > s[0].x {
                    let t = s[0].y.min(base);
                    let b = s[0].y.max(base);
                    window.paint_quad(fill(
                        Bounds::new(point(s[0].x, t), size(s[1].x - s[0].x, b - t)),
                        soft,
                    ));
                }
            }
            if pts.len() >= 2 {
                let mut pb = PathBuilder::stroke(px(2.0));
                pb.move_to(pts[0]);
                for &pt in &pts[1..] {
                    pb.line_to(pt);
                }
                if let Ok(path) = pb.build() {
                    window.paint_path(path, p.accent);
                }
            }
        },
    )
    .w_full()
    .h(px(height))
}

/// One month of the grouped bars.
#[derive(Clone, Debug)]
pub struct MonthBar {
    /// Axis label ("Mar").
    pub label: String,
    /// Spoken label ("March 2026").
    pub full_label: String,
    pub revenue: Decimal,
    pub expenses: Decimal,
    pub net: Decimal,
}

pub use super::kit::OnPick;

/// Income, spending and net by month, each month a button (selector
/// `bar-month-{i}`) that `on_pick` opens.
pub fn grouped_bars(
    groups: &[MonthBar],
    p: Palette,
    width: f32,
    on_pick: OnPick,
) -> impl IntoElement {
    let series = [
        ("Income", p.series[1]),
        ("Spending", p.series[2]),
        ("Net", p.series[0]),
    ];
    let (lo, hi, ticks) = axis(groups.iter().flat_map(|g| [g.revenue, g.expenses, g.net]))
        .unwrap_or((Decimal::ZERO, Decimal::ONE, vec![Decimal::ZERO]));
    let plot_h = 188.0f32;
    let axis_w = 50.0f32;
    let gw = (width - axis_w - 32.0).max(120.0) / groups.len().max(1) as f32;
    let every = (34.0 / gw).ceil().max(1.0) as usize;
    let total = groups.len();
    let grid = canvas(
        |_, _, _| (),
        move |bounds, (), window, cx| {
            let x0 = bounds.origin.x + px(axis_w);
            let w = (bounds.size.width - px(axis_w)).max(px(16.0));
            for &t in &ticks {
                let y = bounds.origin.y + bounds.size.height * (1.0 - position(t, lo, hi));
                window.paint_quad(fill(Bounds::new(point(x0, y), size(w, px(1.0))), p.border));
                paint_label(
                    fmt::compact(t),
                    Label {
                        origin: point(bounds.origin.x, y - px(7.0)),
                        color: p.faint,
                        align: TextAlign::Right,
                        width: px(axis_w - 8.0),
                    },
                    window,
                    cx,
                );
            }
        },
    )
    .absolute()
    .inset_0();
    let hover = p.hover;
    div()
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
                .children(series.into_iter().map(|(name, color)| {
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(5.0))
                        .child(div().w(px(10.0)).h(px(10.0)).rounded(px(3.0)).bg(color))
                        .child(div().text_size(px(12.0)).text_color(p.muted).child(name))
                })),
        )
        .child(
            div()
                .relative()
                .w_full()
                .h(px(plot_h + 22.0))
                .child(div().w_full().h(px(plot_h)).relative().child(grid))
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left(px(axis_w))
                        .right_0()
                        .bottom_0()
                        .flex()
                        .flex_row()
                        .children(groups.iter().enumerate().map(|(i, g)| {
                            let vals = [g.revenue, g.expenses, g.net];
                            let colors = [p.series[1], p.series[2], p.series[0]];
                            let bars = canvas(
                                |_, _, _| (),
                                move |b, (), window, _| {
                                    let y_of = |v: Decimal| {
                                        b.origin.y + b.size.height * (1.0 - position(v, lo, hi))
                                    };
                                    let y0 = y_of(Decimal::ZERO);
                                    let bw = ((f32::from(b.size.width) * 0.72 - 4.0) / 3.0)
                                        .clamp(2.0, 18.0);
                                    let start =
                                        b.origin.x + (b.size.width - px(bw * 3.0 + 4.0)) * 0.5;
                                    for (k, (&v, &col)) in vals.iter().zip(&colors).enumerate() {
                                        let y = y_of(v);
                                        let t = y0.min(y);
                                        let bot = y0.max(y).max(t + px(1.5));
                                        let x = start + px(k as f32 * (bw + 2.0));
                                        let mut q =
                                            fill(Bounds::new(point(x, t), size(px(bw), bot - t)), col);
                                        q.corner_radii = gpui::Corners {
                                            top_left: px(3.0),
                                            top_right: px(3.0),
                                            bottom_right: px(0.0),
                                            bottom_left: px(0.0),
                                        };
                                        window.paint_quad(q);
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
                            let on_pick = on_pick.clone();
                            div()
                                .id(("bar-month", i))
                                .debug_selector(move || format!("bar-month-{i}"))
                                .role(Role::Button)
                                .aria_label(format!(
                                    "{}: income {}, spending {}, net {}. Opens that month's profit and loss.",
                                    g.full_label,
                                    fmt::dollars(g.revenue),
                                    fmt::dollars(g.expenses),
                                    fmt::dollars(g.net)
                                ))
                                .flex_1()
                                .min_w(px(12.0))
                                .h_full()
                                .rounded(px(6.0))
                                .cursor_pointer()
                                .hover(move |s| s.bg(hover))
                                .on_click(move |_, w, cx| on_pick(i, w, cx))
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
                                )
                        })),
                ),
        )
}

/// Ranked horizontal bars, each row a button (selector `hbar-{i}`).
pub fn hbars(
    rows: &[(String, Decimal)],
    color: Hsla,
    p: Palette,
    on_pick: OnPick,
) -> impl IntoElement {
    let max = rows.iter().map(|r| r.1.abs()).max().unwrap_or_default();
    let hover = p.hover;
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .children(rows.iter().enumerate().map(|(i, (name, amount))| {
            let on_pick = on_pick.clone();
            let pct = position(amount.abs(), Decimal::ZERO, max);
            let shown = fmt::dollars(*amount);
            div()
                .id(("hbar", i))
                .debug_selector(move || format!("hbar-{i}"))
                .role(Role::Button)
                .aria_label(format!("{name}: {shown}"))
                .w_full()
                .min_h(px(30.0))
                .px(px(6.0))
                .py(px(4.0))
                .rounded(px(6.0))
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .on_click(move |_, w, cx| on_pick(i, w, cx))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .w(px(124.0))
                        .flex_shrink_0()
                        .overflow_x_hidden()
                        .whitespace_nowrap()
                        .text_size(px(13.0))
                        .text_color(p.text)
                        .child(name.clone()),
                )
                .child(
                    div().flex_1().min_w(px(24.0)).h(px(12.0)).child(
                        div()
                            .h(px(12.0))
                            .w(gpui::relative(pct))
                            .min_w(px(3.0))
                            .rounded(px(3.0))
                            .bg(color),
                    ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(13.0))
                        .text_color(p.text)
                        .when(amount.is_sign_negative(), |d| d.text_color(p.negative))
                        .child(shown),
                )
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adjacent_cents_survive_until_the_pixel() {
        let cents = |n: i64| Decimal::new(9_000_000_000_000_000_000 + n, 2);
        assert_eq!(position(cents(1), cents(0), cents(2)), 0.5);
        let (lo, hi, ticks) = axis([Decimal::from(-17), Decimal::from(3)].into_iter()).unwrap();
        assert_eq!((lo, hi), (Decimal::from(-20), Decimal::from(5)));
        assert!(ticks.contains(&Decimal::ZERO));
    }

    #[test]
    fn an_axis_too_large_to_work_out_is_none_not_a_panic() {
        assert!(axis([Decimal::MIN, Decimal::MAX].into_iter()).is_none());
    }
}
