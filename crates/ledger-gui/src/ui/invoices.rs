//! Invoices and bills, drawn natively: the list (money in or money out,
//! its tiles tied to the receivables or payables account, a filter, each
//! row opening its document) and one document (its figures, details,
//! lines, timeline, PDFs and the entry that recorded it). Every figure
//! comes from pages/invoices.rs's model (`items`, `totals`, `visible`,
//! `tie_out`, `head`, `details`, `timeline_what`) and `Books`: read only.

use super::accounts::{cells_row, copy_chip, go_pick};
use super::app::WbApp;
use super::kit::{self, Kpi, Tone};
use super::page::PageCx;
use crate::fmt;
use crate::nav::Route;
use crate::pages::invoices::{
    Filter, Totals, bill_flags, details, head, invoice_pdf, issued_copy, items, route_of,
    status_text, tie_out, timeline_what, totals, visible,
};
use egui_phosphor::regular as icon;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, Role,
    SharedString, StatefulInteractiveElement, Styled, div, px,
};
use ledger_core::{DocRef, DocStatus};
use std::path::PathBuf;

/// The invoices pages' state, per tab.
#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct State {
    pub filter: Filter,
    /// What the last PDF save said: where it went, or why not.
    pub said: Option<Result<String, String>>,
    /// Where saved PDFs go (None: the Downloads folder); tests set their
    /// own, so no two share one.
    pub dest: Option<PathBuf>,
}

/// The page's lead and its "Ask your assistant" copy, when one is served.
fn header(
    pc: &PageCx<'_>,
    title: &str,
    lead: &str,
    what: &str,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let p = pc.p;
    let ask = pc.owner.is_some().then(|| {
        copy_chip(
            "ask",
            "Ask your assistant",
            crate::connect::sentence(&pc.books.settings.company.name, what),
            &pc.state.accounts,
            &p,
            cx,
        )
        .into_any_element()
    });
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    kit::heading(title.to_string(), 1, &p).text_size(px(if pc.narrow {
                        20.0
                    } else {
                        26.0
                    })),
                )
                .children(ask),
        )
        .when(!lead.is_empty(), |d| {
            d.child(
                div()
                    .max_w(px(860.0))
                    .text_size(px(if pc.narrow { 13.5 } else { 15.0 }))
                    .text_color(p.muted)
                    .child(lead.to_string()),
            )
        })
        .into_any_element()
}

/// Money in (invoices) or money out (bills).
pub fn render_list(pc: &PageCx<'_>, bills: bool, cx: &mut Context<WbApp>) -> AnyElement {
    let b = pc.books;
    let p = pc.p;
    let st = &pc.state.invoices;
    let side =
        |id: &'static str, label: &'static str, on: bool, to: Route, cx: &mut Context<WbApp>| {
            kit::button(
                id,
                label,
                if on { Tone::Accent } else { Tone::Plain },
                &p,
                cx.listener(move |this, _, _, cx| this.go(to.clone(), cx)),
            )
            .aria_selected(on)
        };
    let sides = div()
        .id("invoices-side")
        .role(Role::Group)
        .aria_label("Money in or money out")
        .flex()
        .flex_row()
        .flex_wrap()
        .gap(px(6.0))
        .child(side(
            "invoices-side-in",
            "Money in (invoices)",
            !bills,
            Route::Receivables,
            cx,
        ))
        .child(side(
            "invoices-side-out",
            "Money out (bills)",
            bills,
            Route::Payables,
            cx,
        ));
    let all = items(b, bills);
    let Totals {
        owed,
        late,
        late_n,
        open_n,
        unknown,
    } = totals(&all);
    let (what, who) = if bills {
        ("You owe", "bills")
    } else {
        ("Owed to you", "invoices")
    };
    let tie = tie_out(b, bills);
    let size = if pc.narrow { 20.0 } else { 24.0 };
    let filter_to = |f: Filter, cx: &mut Context<WbApp>| -> kit::OnClick {
        Box::new(cx.listener(move |this: &mut WbApp, _, _, cx| {
            if let Some(t) = this.tab_mut() {
                t.pages.invoices.filter = f;
            }
            cx.notify();
        }))
    };
    let tiles = vec![
        kit::kpi_tile(
            Kpi {
                id: "invoices-owed",
                label: what,
                value: if unknown {
                    "Can't compute".into()
                } else {
                    fmt::dollars(owed)
                },
                sub: Some((
                    fmt::count(
                        open_n,
                        &format!("open {}", &who[..who.len() - 1]),
                        &format!("open {who}"),
                    ),
                    p.muted,
                )),
                spark: None,
                how: "What the open documents still owe, together, as of today.",
            },
            size,
            &p,
            filter_to(Filter::Open, cx),
        )
        .into_any_element(),
        kit::kpi_tile(
            Kpi {
                id: "invoices-overdue",
                label: "Overdue",
                value: fmt::dollars(late),
                sub: Some((
                    fmt::count(late_n, "past its due date", "past their due date"),
                    if late_n > 0 { p.warning } else { p.muted },
                )),
                spark: None,
                how: "Of that, what is past its due date.",
            },
            size,
            &p,
            filter_to(Filter::Overdue, cx),
        )
        .into_any_element(),
        {
            let accounts = Route::Accounts;
            kit::kpi_tile(
                Kpi {
                    id: "invoices-ledger",
                    label: "Ledger",
                    value: tie.0.clone(),
                    sub: Some((tie.1.clone(), if tie.2 { p.muted } else { p.warning })),
                    spark: None,
                    how: "The receivables (or payables) account against its documents: they agree unless a line on it is no document's.",
                },
                size,
                &p,
                cx.listener(move |this, _, _, cx| this.go(accounts.clone(), cx)),
            )
            .into_any_element()
        },
    ];
    let filters = div()
        .id("invoices-filter")
        .role(Role::Group)
        .aria_label("Show")
        .flex()
        .flex_row()
        .flex_wrap()
        .gap(px(6.0))
        .children(Filter::ALL.into_iter().map(|(f, label)| {
            let on = st.filter == f;
            kit::button(
                SharedString::from(format!("filter-{}", label.to_lowercase())),
                label,
                if on { Tone::Accent } else { Tone::Plain },
                &p,
                filter_to(f, cx),
            )
            .aria_selected(on)
        }));
    let rows = visible(&all, st.filter);
    let body = if rows.is_empty() {
        let (title, text) = if all.is_empty() {
            (
                if bills { "No bills" } else { "No invoices" },
                if bills {
                    "A vendor's bill appears here once your assistant records it."
                } else {
                    "An invoice appears here once your assistant creates it."
                },
            )
        } else {
            ("Nothing here", "No document matches this filter.")
        };
        div()
            .id("invoices-empty")
            .debug_selector(|| "invoices-empty".to_string())
            .role(Role::Status)
            .child(kit::empty(icon::RECEIPT, title, text, &p))
            .into_any_element()
    } else {
        let wide = pc.width >= 900.0;
        let narrow = pc.narrow;
        let (dw, amt) = if narrow { (64.0, 92.0) } else { (104.0, 116.0) };
        let head = |t: &str, w: f32, right: bool| (t.to_string(), w, right, p.muted);
        let mut header = vec![
            head("Document", if narrow { 0.0 } else { 110.0 }, false),
            head(if bills { "Vendor" } else { "Customer" }, 0.0, false),
        ];
        if narrow {
            header.truncate(1);
        }
        if wide {
            header.push(head("Date", dw, false));
        }
        header.push(head("Due", dw, false));
        if !narrow {
            header.push(head("Status", 120.0, false));
        }
        if wide {
            header.push(head("Total", amt, true));
        }
        header.push(head("Still owed", amt, true));
        if bills && wide {
            header.push(head("Discount by", dw, false));
        }
        let routes: Vec<Route> = rows.iter().map(|it| route_of(it.doc)).collect();
        let pick = go_pick(routes, cx);
        let date = |d| {
            if narrow {
                fmt::date_short(d)
            } else {
                fmt::date(d)
            }
        };
        div()
            .id("invoices-table")
            .debug_selector(|| "invoices-table".to_string())
            .role(Role::Table)
            .flex()
            .flex_col()
            .child(cells_row("doc", 0, header, None, true, &p, None))
            .children(rows.iter().enumerate().map(|(i, it)| {
                let (status, total, owes, late) = match &it.state {
                    Ok(Some(s)) => (
                        status_text(s, it.date, b.today),
                        fmt::money(s.total),
                        fmt::money(s.outstanding),
                        s.overdue_days > 0,
                    ),
                    Ok(None) => ("Unknown".into(), String::new(), String::new(), false),
                    Err(_) => ("Can't compute".into(), String::new(), String::new(), false),
                };
                let (discount_by, d_open, d_soon, due_soon) = bill_flags(it, b.today);
                let due_soon = bills && due_soon;
                let mut cells = vec![
                    (
                        it.name.clone(),
                        if narrow { 0.0 } else { 110.0 },
                        false,
                        p.text,
                    ),
                    (it.party.clone(), 0.0, false, p.text),
                ];
                if narrow {
                    cells.truncate(1);
                }
                if wide {
                    cells.push((date(it.date), dw, false, p.text));
                }
                cells.push((
                    date(it.due),
                    dw,
                    false,
                    if late || due_soon { p.warning } else { p.text },
                ));
                if !narrow {
                    cells.push((
                        status.clone(),
                        120.0,
                        false,
                        if late { p.warning } else { p.muted },
                    ));
                }
                if wide {
                    cells.push((total, amt, true, p.text));
                }
                cells.push((owes.clone(), amt, true, p.text));
                if bills && wide {
                    cells.push((
                        discount_by.map(fmt::date).unwrap_or_default(),
                        dw,
                        false,
                        if bills && d_soon {
                            p.warning
                        } else if bills && d_open {
                            p.text
                        } else {
                            p.muted
                        },
                    ));
                }
                let sub = narrow.then(|| (format!("{} · {status}", it.party), p.muted));
                cells_row("doc", i, cells, sub, false, &p, Some(pick.clone()))
            }))
            .into_any_element()
    };
    div()
        .id("invoices")
        .debug_selector(|| "invoices".to_string())
        .role(Role::Region)
        .aria_label(if bills { "Bills" } else { "Invoices" })
        .w_full()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(header(
            pc,
            "Invoices & Bills",
            "What customers owe the company and what it owes vendors, each figure read from the ledger, tied to its account. Your assistant issues, records and voids them.",
            if bills {
                "enter a new bill"
            } else {
                "create a new invoice"
            },
            cx,
        ))
        .child(sides)
        .child(kit::grid("invoices-tiles", pc.width, 200.0, 3, tiles))
        .child(filters)
        .child(kit::card(&p).child(body))
        .into_any_element()
}

fn missing(id: &'static str, title: &str, p: &super::theme::Palette) -> AnyElement {
    kit::card(p)
        .id(id)
        .debug_selector(move || id.to_string())
        .role(Role::Status)
        .child(kit::empty(icon::RECEIPT, title, "", p))
        .into_any_element()
}

/// Save `bytes` as `stem.ext` where this tab's PDFs go, then (`open`)
/// open it; the page says where it went or why not.
fn save(
    this: &mut WbApp,
    stem: &str,
    ext: &str,
    bytes: Result<Vec<u8>, String>,
    open: bool,
    cx: &mut Context<WbApp>,
) {
    let Some(t) = this.tab_mut() else { return };
    let dir = t
        .pages
        .invoices
        .dest
        .clone()
        .unwrap_or_else(crate::export::downloads_dir);
    let result = bytes
        .and_then(|bytes| {
            ledger_store::saving::save_new(
                &dir,
                &crate::export::file_name(stem, ext),
                &crate::export::file_name("wanderbooks file", ext),
                &bytes,
            )
        })
        .inspect(|path| {
            if open {
                open_saved(path);
            }
        })
        .map(|path| path.display().to_string());
    t.pages.invoices.said = Some(result);
    cx.notify();
}

/// Open a saved file with the desktop's viewer; tests never open one.
#[cfg(not(test))]
fn open_saved(path: &std::path::Path) {
    crate::export::open(path);
}
#[cfg(test)]
fn open_saved(_: &std::path::Path) {}

/// "Save invoice PDF" and "Open" (as of today, re-created from the
/// books); with its issued copy filed, "Save issued copy" and "Open
/// issued copy" (the very bytes the customer got). Writes nothing to the
/// books.
fn pdf_actions(pc: &PageCx<'_>, id: ledger_core::InvoiceId, cx: &mut Context<WbApp>) -> AnyElement {
    let p = pc.p;
    let b = pc.books.clone();
    let fresh = |open: bool, cx: &mut Context<WbApp>| -> kit::OnClick {
        let b = b.clone();
        Box::new(cx.listener(move |this, _, _, cx| {
            save(
                this,
                &format!("invoice-{id}"),
                "pdf",
                invoice_pdf(&b, id),
                open,
                cx,
            )
        }))
    };
    let mut row = div()
        .id("invoice-pdf")
        .role(Role::Group)
        .aria_label("Invoice PDF")
        .flex()
        .flex_row()
        .flex_wrap()
        .gap(px(6.0))
        .child(
            kit::button(
                "invoice-pdf-save",
                format!("{} Save invoice PDF", icon::FILE_PDF),
                Tone::Plain,
                &p,
                fresh(false, cx),
            )
            .aria_description("As of today, re-created from the books, in your Downloads folder"),
        )
        .child(
            kit::button(
                "invoice-pdf-open",
                format!("{} Open", icon::ARROW_SQUARE_OUT),
                Tone::Plain,
                &p,
                fresh(true, cx),
            )
            .aria_description("As of today, in your Downloads folder, opened with its app"),
        );
    if let Some(a) = issued_copy(&b, id) {
        let a = a.clone();
        let issued = |open: bool, cx: &mut Context<WbApp>| -> kit::OnClick {
            let (b, a) = (b.clone(), a.clone());
            Box::new(cx.listener(move |this, _, _, cx| {
                let (stem, ext) = crate::export::split_name(&a.file_name);
                save(this, stem, ext, b.attachment_bytes(&a), open, cx)
            }))
        };
        row = row
            .child(
                kit::button(
                    "invoice-issued-save",
                    format!("{} Save issued copy", icon::FILE_PDF),
                    Tone::Plain,
                    &p,
                    issued(false, cx),
                )
                .aria_description(
                    "The copy that was sent, as it was filed, in your Downloads folder",
                ),
            )
            .child(
                kit::button(
                    "invoice-issued-open",
                    format!("{} Open issued copy", icon::ARROW_SQUARE_OUT),
                    Tone::Plain,
                    &p,
                    issued(true, cx),
                )
                .aria_description("The copy that was sent, opened with its app"),
            );
    }
    let said = pc.state.invoices.said.clone().map(|r| match r {
        Ok(path) => (format!("Saved {path}"), p.muted),
        Err(why) => (format!("Couldn't save it: {why}"), p.warning),
    });
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(row)
        .children(said.map(|(text, color)| {
            div()
                .id("invoice-pdf-status")
                .debug_selector(|| "invoice-pdf-status".to_string())
                .role(Role::Status)
                .aria_label(text.clone())
                .text_size(px(12.0))
                .text_color(color)
                .child(text)
        }))
        .into_any_element()
}

/// One invoice or bill: its figures, details, lines and timeline.
pub fn render_doc(pc: &PageCx<'_>, doc: DocRef, cx: &mut Context<WbApp>) -> AnyElement {
    let b = pc.books;
    let p = pc.p;
    let l = &b.ledger;
    let invoice = matches!(doc, DocRef::Invoice(_));
    let Some((name, party, date, due, entry, lines)) = head(l, doc) else {
        return missing(
            "invoice-missing",
            if invoice {
                "No such invoice"
            } else {
                "No such bill"
            },
            &p,
        );
    };
    let st = match b.doc_today(doc) {
        Ok(Some(st)) => st,
        Ok(None) => return missing("invoice-missing", "Not in the books as of today", &p),
        Err(e) => {
            return missing(
                "invoice-missing",
                &format!("Its figures can't be computed: {e}"),
                &p,
            );
        }
    };
    let back = if invoice {
        Route::Receivables
    } else {
        Route::Payables
    };
    let crumbs = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(8.0))
        .child(kit::link(
            "invoice-back",
            format!("← {}", if invoice { "Invoices" } else { "Bills" }),
            &p,
            cx.listener(move |this, _, _, cx| this.go(back.clone(), cx)),
        ))
        .child(copy_chip(
            "doc-name",
            "Copy number",
            name.clone(),
            &pc.state.accounts,
            &p,
            cx,
        ));
    let status = status_text(&st, date, b.today);
    let size = if pc.narrow { 20.0 } else { 24.0 };
    let tile = |id: &'static str,
                label: &'static str,
                value: String,
                how: &'static str,
                cx: &mut Context<WbApp>| {
        let text = value.clone();
        let key = id.to_string();
        kit::kpi_tile(
            Kpi {
                id,
                label,
                value,
                sub: None,
                spark: None,
                how,
            },
            size,
            &p,
            cx.listener(move |this, _, _, cx| {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.clone()));
                if let Some(t) = this.tab_mut() {
                    t.pages.accounts.copied = Some(key.clone());
                }
                cx.notify();
            }),
        )
        .aria_description(format!("{how} Click to copy it."))
        .into_any_element()
    };
    let tiles = vec![
        tile(
            "doc-total",
            "Total",
            fmt::dollars(st.total),
            "The sum of its lines.",
            cx,
        ),
        tile(
            "doc-paid",
            if invoice { "Received" } else { "Paid" },
            fmt::dollars(st.paid),
            "Payments against it that still stand: a reversed payment no longer counts.",
            cx,
        ),
        tile(
            "doc-owed",
            "Still owed",
            fmt::dollars(st.outstanding),
            "Its total less what stands against it.",
            cx,
        ),
        tile("doc-status", "Status", status.clone(), "As of today.", cx),
    ];
    let copied_note = pc
        .state
        .accounts
        .copied
        .as_deref()
        .filter(|k| k.starts_with("doc-") && *k != "doc-name")
        .map(|_| {
            div()
                .id("doc-copied")
                .debug_selector(|| "doc-copied".to_string())
                .role(Role::Status)
                .text_size(px(12.0))
                .text_color(p.positive)
                .child("Copied ✓")
        });
    let facts = details(l, doc);
    let details_card = (!facts.is_empty()).then(|| {
        kit::titled_card(
            "invoice-details",
            &p,
            "Details",
            None,
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .children(facts.into_iter().map(|(label, value)| {
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(12.0))
                        .child(
                            div()
                                .w(px(130.0))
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
                })),
        )
    });
    let amt = if pc.narrow { 92.0 } else { 116.0 };
    let proj_w = if pc.narrow { 0.0 } else { 200.0 };
    let line_routes: Vec<Option<Route>> = lines
        .iter()
        .map(|x| x.class_id.map(Route::Project))
        .collect();
    let view = cx.entity().downgrade();
    let line_pick: kit::OnPick = std::rc::Rc::new(move |i, _, cx| {
        if let Some(Some(r)) = line_routes.get(i).cloned() {
            view.update(cx, |this, cx| this.go(r, cx)).ok();
        }
    });
    let mut lines_head = vec![("Description".to_string(), 0.0, false, p.muted)];
    if !pc.narrow {
        lines_head.push(("Project".into(), proj_w, false, p.muted));
    }
    lines_head.push(("Amount".into(), amt, true, p.muted));
    let lines_body = div()
        .flex()
        .flex_col()
        .child(cells_row("line", 0, lines_head, None, true, &p, None))
        .children(lines.iter().enumerate().map(|(i, x)| {
            let project = x
                .class_id
                .and_then(|c| l.get_class(c))
                .map(|c| c.name.clone())
                .unwrap_or_default();
            let mut cells = vec![(x.description.clone(), 0.0, false, p.text)];
            if !pc.narrow {
                cells.push((project.clone(), proj_w, false, p.muted));
            }
            cells.push((fmt::money(x.amount), amt, true, p.text));
            let sub = (pc.narrow && !project.is_empty()).then_some((project, p.muted));
            cells_row(
                "line",
                i,
                cells,
                sub,
                false,
                &p,
                x.class_id.is_some().then(|| line_pick.clone()),
            )
        }));
    let timeline = l.doc_lines(doc);
    let dw = if pc.narrow { 64.0 } else { 104.0 };
    let routes: Vec<Route> = timeline.iter().map(|t| Route::Entry(t.entry)).collect();
    let pick = go_pick(routes, cx);
    let timeline_body = div()
        .flex()
        .flex_col()
        .child(cells_row(
            "timeline",
            0,
            vec![
                ("Date".into(), dw, false, p.muted),
                ("What".into(), 0.0, false, p.muted),
                (
                    "Entry".into(),
                    if pc.narrow { 52.0 } else { 90.0 },
                    false,
                    p.muted,
                ),
                ("Amount".into(), amt, true, p.muted),
            ],
            None,
            true,
            &p,
            None,
        ))
        .children(timeline.iter().enumerate().map(|(i, t)| {
            let what = timeline_what(l, t, b.today);
            cells_row(
                "timeline",
                i,
                vec![
                    (
                        if pc.narrow {
                            fmt::date_short(t.date)
                        } else {
                            fmt::date(t.date)
                        },
                        dw,
                        false,
                        p.text,
                    ),
                    (what, 0.0, false, p.text),
                    (
                        format!("#{}", t.entry),
                        if pc.narrow { 52.0 } else { 90.0 },
                        false,
                        p.muted,
                    ),
                    (fmt::money(t.amount), amt, true, p.text),
                ],
                None,
                false,
                &p,
                Some(pick.clone()),
            )
        }));
    let pdf = match doc {
        DocRef::Invoice(id) => Some(pdf_actions(pc, id, cx)),
        DocRef::Bill(_) => None,
    };
    let void = st.status == DocStatus::Void;
    div()
        .id("invoice")
        .debug_selector(|| "invoice".to_string())
        .role(Role::Region)
        .aria_label(name.clone())
        .w_full()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(crumbs)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    kit::heading(name.clone(), 1, &p)
                        .text_size(px(if pc.narrow { 20.0 } else { 26.0 }))
                        .font_weight(FontWeight::BOLD),
                )
                .child(
                    div()
                        .id("invoice-sub")
                        .debug_selector(|| "invoice-sub".to_string())
                        .text_size(px(14.0))
                        .text_color(p.muted)
                        .child(format!(
                            "{party} · dated {} · due {}",
                            fmt::date(date),
                            fmt::date(due)
                        )),
                )
                .when(void, |d| {
                    d.child(div().flex().child(kit::pill("Void", p.muted, p.hover)))
                }),
        )
        .child(kit::grid("invoice-tiles", pc.width, 180.0, 4, tiles))
        .children(copied_note)
        .children(details_card)
        .child(kit::titled_card(
            "invoice-lines",
            &p,
            "Lines",
            None,
            lines_body,
        ))
        .child(kit::titled_card(
            "invoice-timeline",
            &p,
            "Timeline",
            None,
            timeline_body,
        ))
        .children(pdf)
        .child(kit::link(
            "invoice-entry",
            format!(
                "{} Open the entry that recorded it (#{entry})",
                icon::ARROW_SQUARE_OUT
            ),
            &p,
            cx.listener(move |this, _, _, cx| this.go(Route::Entry(entry), cx)),
        ))
        .into_any_element()
}
