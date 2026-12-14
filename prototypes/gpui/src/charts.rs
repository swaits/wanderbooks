//! Custom GPUI charts matching `crates/ledger-gui/src/charts.rs`:
//! - `cash_step_chart`: step-line cash history with soft fill & axis labels (`canvas` + `PathBuilder`)
//! - `grouped_bar_chart`: grouped Income / Spending / Net bars with legend, responsive axis thinning, and click drilldown
//! - `expense_hbars`: ranked horizontal expense bars with click drilldown
//! - `sparkline`: compact 12-month trend line for the Cash KPI tile

use crate::model::{ExpenseBar, MonthBar, fmt_compact, fmt_date_short, fmt_dollars};
use crate::theme::{Palette, ui_font};
use chrono::{Days, NaiveDate};
use gpui::prelude::FluentBuilder;
use gpui::{
    App, Bounds, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement, PathBuilder,
    Pixels, Role, SharedString, StatefulInteractiveElement, Styled, TextAlign, TextRun, Window,
    canvas, div, fill, point, px, size,
};
use rust_decimal::Decimal;
use std::sync::Arc;

fn dec_to_f64(d: Decimal) -> f64 {
    d.try_into().unwrap_or(0.0)
}

/// Nice axis ticks covering `[lo, hi]`, matching `crates/ledger-gui/src/charts.rs::ticks`.
pub fn nice_ticks(lo: f64, hi: f64, n: usize) -> Vec<f64> {
    let n = n.max(1);
    let fallback = || if lo == hi { vec![lo] } else { vec![lo, hi] };
    let span = (hi - lo).max(f64::MIN_POSITIVE);
    if !span.is_finite() {
        return fallback();
    }
    let raw = span / n as f64;
    let mut mag = 10f64.powf(raw.log10().floor());
    for _ in 0..4 {
        for m in [1.0, 2.0, 2.5, 5.0] {
            let step = m * mag;
            if !step.is_finite() || step <= 0.0 || span / step > n as f64 {
                continue;
            }
            let (k0, k1) = ((lo / step).floor(), (hi / step).ceil());
            if !(k0.is_finite() && k1.is_finite()) || k1 - k0 + 1.0 > (n + 2) as f64 {
                continue;
            }
            let v: Vec<f64> = (0..=(k1 - k0) as i64)
                .map(|k| (k0 + k as f64) * step)
                .collect();
            if v.iter().all(|x| x.is_finite())
                && v.windows(2).all(|w| w[1] > w[0])
                && v.first().is_some_and(|f| *f <= lo)
                && v.last().is_some_and(|l| *l >= hi)
            {
                return v;
            }
        }
        mag *= 10.0;
    }
    fallback()
}

fn money_axis_label(v: f64) -> String {
    fmt_compact(Decimal::from_f64_retain(v).unwrap_or_default())
}

struct LabelSpec {
    origin: gpui::Point<Pixels>,
    font_size: Pixels,
    color: Hsla,
    align: TextAlign,
    align_width: Option<Pixels>,
}

fn paint_label(text: String, spec: LabelSpec, window: &mut Window, cx: &mut App) {
    let len = text.len();
    let run = TextRun {
        len,
        font: ui_font(FontWeight::NORMAL),
        color: spec.color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let shaped =
        window
            .text_system()
            .shape_line(SharedString::from(text), spec.font_size, &[run], None);
    let _ = shaped.paint(
        spec.origin,
        spec.font_size * 1.25,
        spec.align,
        spec.align_width,
        window,
        cx,
    );
}

/// Compact 12-month sparkline inside the Cash on hand KPI tile.
pub fn sparkline(values: Vec<f64>, color: Hsla) -> impl IntoElement {
    canvas(
        move |_bounds, _window, _cx| (),
        move |bounds, (), window, _cx| {
            if values.len() < 2 || bounds.size.width <= px(2.0) || bounds.size.height <= px(2.0) {
                return;
            }
            let lo = values.iter().copied().fold(f64::MAX, f64::min);
            let hi = values.iter().copied().fold(f64::MIN, f64::max);
            let span = (hi - lo).max(1e-9);
            let n = (values.len() - 1) as f32;

            let mut pb = PathBuilder::stroke(px(1.5));
            for (i, v) in values.iter().enumerate() {
                let x = bounds.origin.x + bounds.size.width * (i as f32 / n);
                let frac = ((v - lo) / span) as f32;
                let y = bounds.origin.y + bounds.size.height * (1.0 - frac);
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

/// Cash over time step-line chart matching `charts::balance_line`.
pub fn cash_step_chart(
    points: Arc<Vec<(NaiveDate, Decimal)>>,
    until: NaiveDate,
    palette: Palette,
    height: f32,
) -> impl IntoElement {
    canvas(
        move |_bounds, _window, _cx| (),
        move |bounds, (), window, cx| {
            if points.is_empty() || bounds.size.width <= px(80.0) {
                return;
            }
            let first = points[0].0;
            let last = until.max(points[points.len() - 1].0);
            let days = (last - first).num_days().max(1) as f64;

            let vals: Vec<f64> = points.iter().map(|(_, v)| dec_to_f64(*v)).collect();
            let raw_lo = vals.iter().copied().fold(0.0f64, f64::min);
            let raw_hi = vals
                .iter()
                .copied()
                .fold(f64::MIN, f64::max)
                .max(raw_lo + 1.0);
            let ticks = nice_ticks(raw_lo, raw_hi, 4);
            let lo = ticks[0].min(raw_lo);
            let hi = ticks[ticks.len() - 1].max(raw_hi);

            let left_pad = px(54.0);
            let top_pad = px(6.0);
            let right_pad = px(8.0);
            let bottom_pad = px(22.0);
            let plot_w = (bounds.size.width - left_pad - right_pad).max(px(20.0));
            let plot_h = (bounds.size.height - top_pad - bottom_pad).max(px(20.0));
            let plot_left = bounds.origin.x + left_pad;
            let plot_top = bounds.origin.y + top_pad;
            let plot_bottom = plot_top + plot_h;

            let x_of = |d: NaiveDate| -> Pixels {
                let frac = ((d - first).num_days() as f64 / days).clamp(0.0, 1.0) as f32;
                plot_left + plot_w * frac
            };
            let y_of = |v: f64| -> Pixels {
                let frac = ((v - lo) / (hi - lo)).clamp(0.0, 1.0) as f32;
                plot_bottom - plot_h * frac
            };

            // Horizontal gridlines & Y labels.
            for &t in &ticks {
                let yy = y_of(t);
                window.paint_quad(fill(
                    Bounds::new(point(plot_left, yy), size(plot_w, px(1.0))),
                    palette.border,
                ));
                paint_label(
                    money_axis_label(t),
                    LabelSpec {
                        origin: point(bounds.origin.x, yy - px(7.0)),
                        font_size: px(11.0),
                        color: palette.faint,
                        align: TextAlign::Right,
                        align_width: Some(left_pad - px(8.0)),
                    },
                    window,
                    cx,
                );
            }

            // X date labels.
            let n_labels = ((f32::from(plot_w) / 90.0) as usize).clamp(1, 4);
            for i in 0..=n_labels {
                let d = first
                    .checked_add_days(Days::new(
                        ((days * i as f64) / n_labels as f64).round() as u64
                    ))
                    .map_or(last, |d| d.min(last));
                let xx = x_of(d);
                let (origin_x, align, w) = if i == 0 {
                    (xx, TextAlign::Left, Some(px(64.0)))
                } else if i == n_labels {
                    (xx - px(64.0), TextAlign::Right, Some(px(64.0)))
                } else {
                    (xx - px(32.0), TextAlign::Center, Some(px(64.0)))
                };
                paint_label(
                    fmt_date_short(d),
                    LabelSpec {
                        origin: point(origin_x, plot_bottom + px(5.0)),
                        font_size: px(11.0),
                        color: palette.faint,
                        align,
                        align_width: w,
                    },
                    window,
                    cx,
                );
            }

            // Build step polyline & soft fill rectangles under each horizontal step.
            let mut step_pts: Vec<gpui::Point<Pixels>> = Vec::with_capacity(points.len() * 2 + 1);
            for (i, (d, v)) in points.iter().enumerate() {
                let px_x = x_of(*d);
                if i > 0
                    && let Some(prev) = step_pts.last()
                {
                    step_pts.push(point(px_x, prev.y));
                }
                step_pts.push(point(px_x, y_of(dec_to_f64(*v))));
            }
            if let Some(prev) = step_pts.last() {
                step_pts.push(point(x_of(last), prev.y));
            }

            let base_y = y_of(0.0f64.clamp(lo, hi));
            let mut soft = palette.accent;
            soft.a = 0.12;
            for w in step_pts.windows(2) {
                if (f32::from(w[0].y) - f32::from(w[1].y)).abs() < 0.1 && w[1].x > w[0].x {
                    let top = w[0].y.min(base_y);
                    let bot = w[0].y.max(base_y);
                    window.paint_quad(fill(
                        Bounds::new(point(w[0].x, top), size(w[1].x - w[0].x, bot - top)),
                        soft,
                    ));
                }
            }

            if step_pts.len() >= 2 {
                let mut pb = PathBuilder::stroke(px(2.0));
                pb.move_to(step_pts[0]);
                for &pt in &step_pts[1..] {
                    pb.line_to(pt);
                }
                if let Ok(path) = pb.build() {
                    window.paint_path(path, palette.accent);
                }
            }
        },
    )
    .w_full()
    .h(px(height))
}

/// Grouped bar chart ("Income and spending by month") with legend, custom GPUI
/// canvas bars, and accessible clickable month columns for P&L drilldown.
pub fn grouped_bar_chart(
    groups: &[MonthBar],
    selected_month: Option<usize>,
    palette: Palette,
    avail_width: f32,
    on_select: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let on_select = Arc::new(on_select);
    let series = [
        ("Income", palette.series[1]),
        ("Spending", palette.series[2]),
        ("Net", palette.series[0]),
    ];

    let all: Vec<f64> = groups
        .iter()
        .flat_map(|g| {
            [
                dec_to_f64(g.revenue),
                dec_to_f64(g.expenses),
                dec_to_f64(g.net),
            ]
        })
        .collect();
    let raw_lo = all.iter().copied().fold(0.0f64, f64::min);
    let raw_hi = all
        .iter()
        .copied()
        .fold(f64::MIN, f64::max)
        .max(raw_lo + 1.0);
    let ticks = nice_ticks(raw_lo, raw_hi, 4);
    let lo = ticks[0].min(raw_lo);
    let hi = ticks[ticks.len() - 1].max(raw_hi);

    let plot_height = 188.0f32;
    let y_axis_w = 50.0f32;
    let plot_w_est = (avail_width - y_axis_w - 32.0).max(120.0);
    let gw_est = plot_w_est / groups.len().max(1) as f32;
    let label_every = (34.0 / gw_est).ceil().max(1.0) as usize;
    let total_groups = groups.len();

    let ticks_bg = ticks.clone();
    let chart_bg = canvas(
        move |_bounds, _window, _cx| (),
        move |bounds, (), window, cx| {
            let plot_left = bounds.origin.x + px(y_axis_w);
            let plot_w = (bounds.size.width - px(y_axis_w)).max(px(16.0));
            let plot_h = bounds.size.height;
            let y_of = |v: f64| -> Pixels {
                let frac = ((v - lo) / (hi - lo)).clamp(0.0, 1.0) as f32;
                bounds.origin.y + plot_h * (1.0 - frac)
            };
            for &t in &ticks_bg {
                let yy = y_of(t);
                window.paint_quad(fill(
                    Bounds::new(point(plot_left, yy), size(plot_w, px(1.0))),
                    palette.border,
                ));
                paint_label(
                    money_axis_label(t),
                    LabelSpec {
                        origin: point(bounds.origin.x, yy - px(7.0)),
                        font_size: px(11.0),
                        color: palette.faint,
                        align: TextAlign::Right,
                        align_width: Some(px(y_axis_w - 8.0)),
                    },
                    window,
                    cx,
                );
            }
        },
    )
    .absolute()
    .inset_0();

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.0))
        // Legend
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(12.0))
                .children(series.into_iter().map(|(name, color)| {
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(5.0))
                        .child(div().w(px(10.0)).h(px(10.0)).rounded(px(3.0)).bg(color))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(palette.muted)
                                .child(name),
                        )
                })),
        )
        // Plot area: gridlines canvas behind interactive month columns
        .child(
            div()
                .relative()
                .w_full()
                .h(px(plot_height + 22.0))
                .child(div().w_full().h(px(plot_height)).relative().child(chart_bg))
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left(px(y_axis_w))
                        .right_0()
                        .bottom_0()
                        .flex()
                        .flex_row()
                        .items_end()
                        .children(groups.iter().enumerate().map(|(gi, g)| {
                            let is_selected = selected_month == Some(gi);
                            let show_label = (total_groups - 1 - gi).is_multiple_of(label_every);
                            let on_select = on_select.clone();
                            let vals = [
                                dec_to_f64(g.revenue),
                                dec_to_f64(g.expenses),
                                dec_to_f64(g.net),
                            ];
                            let colors = [palette.series[1], palette.series[2], palette.series[0]];
                            let a11y_label = format!(
                                "{}: Income {}, Spending {}, Net {}",
                                g.full_label,
                                fmt_dollars(g.revenue),
                                fmt_dollars(g.expenses),
                                fmt_dollars(g.net)
                            );
                            let label_text = if show_label {
                                g.label.clone()
                            } else {
                                String::new()
                            };

                            let bars_canvas = canvas(
                                move |_bounds, _window, _cx| (),
                                move |bounds, (), window, _cx| {
                                    let y_of = |v: f64| -> Pixels {
                                        let frac = ((v - lo) / (hi - lo)).clamp(0.0, 1.0) as f32;
                                        bounds.origin.y + bounds.size.height * (1.0 - frac)
                                    };
                                    let y0 = y_of(0.0);
                                    let n = 3.0f32;
                                    let gap = 2.0f32;
                                    let bw = ((f32::from(bounds.size.width) * 0.72
                                        - gap * (n - 1.0))
                                        / n)
                                        .clamp(2.0, 18.0);
                                    let total_w = bw * n + gap * (n - 1.0);
                                    let start_x =
                                        bounds.origin.x + (bounds.size.width - px(total_w)) * 0.5;
                                    for (si, (&v, &col)) in vals.iter().zip(&colors).enumerate() {
                                        let y1 = y_of(v);
                                        let top = y0.min(y1);
                                        let bot = y0.max(y1).max(top + px(1.5));
                                        let x0 = start_x + px(si as f32 * (bw + gap));
                                        let mut q = fill(
                                            Bounds::new(point(x0, top), size(px(bw), bot - top)),
                                            col,
                                        );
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
                            .h(px(plot_height));

                            div()
                                .id(("bar-month", gi))
                                .debug_selector(move || format!("bar-month-{gi}"))
                                .role(Role::Button)
                                .aria_label(a11y_label)
                                .aria_selected(is_selected)
                                .flex_1()
                                .min_w(px(12.0))
                                .h_full()
                                .rounded(px(6.0))
                                .cursor_pointer()
                                .when(is_selected, |el| el.bg(palette.selected))
                                .hover(|s| s.bg(palette.hover))
                                .on_click(move |_ev, window, cx| on_select(gi, window, cx))
                                .flex()
                                .flex_col()
                                .child(bars_canvas)
                                .child(
                                    div()
                                        .h(px(22.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_size(px(11.0))
                                        .text_color(palette.faint)
                                        .child(label_text),
                                )
                        })),
                ),
        )
}

/// Ranked horizontal expense bars ("Where the money went, this year").
pub fn expense_hbars(
    rows: &[ExpenseBar],
    palette: Palette,
    on_select: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let on_select = Arc::new(on_select);
    let max_val = rows
        .iter()
        .map(|r| dec_to_f64(r.amount).abs())
        .fold(0.0f64, f64::max)
        .max(1e-9);

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .children(rows.iter().enumerate().map(|(i, row)| {
            let on_select = on_select.clone();
            let pct = (dec_to_f64(row.amount).abs() / max_val).clamp(0.02, 1.0) as f32;
            let amount_str = fmt_dollars(row.amount);
            let a11y_label = format!("{}: {}", row.name, amount_str);
            div()
                .id(("expense-bar", i))
                .debug_selector(move || format!("expense-bar-{i}"))
                .role(Role::Button)
                .aria_label(a11y_label)
                .w_full()
                .min_h(px(30.0))
                .px(px(6.0))
                .py(px(4.0))
                .rounded(px(6.0))
                .cursor_pointer()
                .hover(|s| s.bg(palette.hover))
                .on_click(move |_ev, window, cx| on_select(i, window, cx))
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
                        .text_color(palette.text)
                        .child(row.name.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(24.0))
                        .h(px(12.0))
                        .flex()
                        .items_center()
                        .child(
                            div()
                                .h(px(12.0))
                                .w(gpui::relative(pct))
                                .min_w(px(3.0))
                                .rounded(px(3.0))
                                .bg(palette.series[2]),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(13.0))
                        .text_color(palette.text)
                        .child(amount_str),
                )
        }))
}
