//! Documents, drawn natively: the list (search, category, subject,
//! withdrawn; tiles with thumbnails, grouped by category), one document
//! (its pages, picture or text, its facts, everything it is linked to,
//! "Save a copy" and "Open"), and the linked-documents card every other
//! page shows ([`card`]). The model is the egui page's
//! (crate::pages::documents); renders are ui/receipts.rs's.

use super::app::WbApp;
use super::input::{TextField, TextFieldEvent};
use super::kit::{self, Tone};
use super::page::PageCx;
use super::parties::{chip, chip_row, page_column};
use super::receipts::Shown;
use super::theme::Palette;
use crate::books::Books;
use crate::fmt;
use crate::nav::Route;
use crate::pages::documents::{self as model, file_icon, subject_icon};
use egui_phosphor::regular as icon;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, AppContext, Context, Div, Entity, FontWeight, InteractiveElement, IntoElement,
    ObjectFit, ParentElement, SharedString, StatefulInteractiveElement, Styled, StyledImage, div,
    img, px,
};
use ledger_store::{Attachment, Subject};
use std::path::PathBuf;

#[derive(Default)]
pub struct State {
    pub filter: model::State,
    /// The search field, made the first time the list is drawn.
    pub search: Option<Entity<TextField>>,
    /// The subject menu, open.
    pub subjects_open: bool,
    /// What "Save a copy" or "Open" came to, for which document.
    pub said: Option<(u64, Result<String, String>)>,
    /// Where copies go (tests: an isolated folder; else Downloads).
    pub downloads: Option<PathBuf>,
}

fn ensure_search(this: &mut WbApp, cx: &mut Context<WbApp>) {
    if this
        .tab()
        .is_none_or(|t| t.pages.documents.search.is_some())
    {
        return;
    }
    let colors = super::parties::field_colors(&this.mode().palette());
    let f = cx
        .new(|cx| TextField::new("Search file names", colors, cx).placeholder("Search file names"));
    cx.subscribe(&f, |this: &mut WbApp, f, ev: &TextFieldEvent, cx| {
        if matches!(ev, TextFieldEvent::Changed | TextFieldEvent::Submitted) {
            let q = f.read(cx).text().to_string();
            if let Some(t) = this.tab_mut() {
                t.pages.documents.filter.query = q;
            }
            cx.notify();
        }
    })
    .detach();
    if let Some(t) = this.tab_mut() {
        t.pages.documents.search = Some(f);
    }
    cx.notify();
}

/// The list, with `selected`'s detail beside it when wide (under it
/// when narrow).
pub fn render(pc: &PageCx<'_>, selected: Option<u64>, cx: &mut Context<WbApp>) -> AnyElement {
    let b = pc.books;
    let doc = selected.and_then(|id| b.attachments.iter().find(|a| a.id == id));
    match doc {
        None if selected.is_some() => page_column("document", "Document")
            .child(kit::card(&pc.p).child(kit::empty(
                icon::FILE,
                "No such document",
                "It isn't in these books.",
                &pc.p,
            )))
            .into_any_element(),
        None => render_list(pc, None, cx),
        Some(a) => page_column("document", "Document")
            .child(render_document(pc, a, cx))
            .into_any_element(),
    }
}

fn render_list(pc: &PageCx<'_>, selected: Option<u64>, cx: &mut Context<WbApp>) -> AnyElement {
    let b = pc.books;
    let p = pc.p;
    let st = &pc.state.documents;
    if st.search.is_none() {
        let e = cx.entity();
        cx.defer(move |cx| e.update(cx, ensure_search));
    }
    let current = b
        .attachments
        .iter()
        .filter(|a| a.withdrawn_at.is_none())
        .count();
    let f = &st.filter;
    let mut cats = vec![
        chip(
            "documents-cat-all",
            "All",
            f.category.is_none(),
            &p,
            cx.listener(|this, _, _, cx| {
                if let Some(t) = this.tab_mut() {
                    t.pages.documents.filter.category = None;
                }
                cx.notify();
            }),
        )
        .into_any_element(),
    ];
    for c in model::categories(b) {
        let on = f.category.as_deref() == Some(c.as_str());
        let id = format!("documents-cat-{c}");
        let key = c.clone();
        cats.push(
            chip(
                id,
                fmt::label(&c),
                on,
                &p,
                cx.listener(move |this, _, _, cx| {
                    if let Some(t) = this.tab_mut() {
                        t.pages.documents.filter.category = Some(key.clone());
                    }
                    cx.notify();
                }),
            )
            .into_any_element(),
        );
    }
    let subject_name = f
        .subject
        .map_or_else(|| "Any subject".to_string(), |s| b.subject_label(s));
    let subject_menu = st.subjects_open.then(|| {
        let mut items = vec![
            chip(
                "documents-subject-any",
                "Any subject",
                f.subject.is_none(),
                &p,
                cx.listener(|this, _, _, cx| pick_subject(this, None, cx)),
            )
            .into_any_element(),
        ];
        for (i, s) in model::subjects(b).into_iter().enumerate() {
            items.push(
                chip(
                    format!("documents-subject-{i}"),
                    model::chip_label(b, s),
                    f.subject == Some(s),
                    &p,
                    cx.listener(move |this, _, _, cx| pick_subject(this, Some(s), cx)),
                )
                .into_any_element(),
            );
        }
        div()
            .id("documents-subjects")
            .debug_selector(|| "documents-subjects".to_string())
            .w_full()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(px(6.0))
            .children(items)
    });
    let withdrawn = f.show_withdrawn;
    let controls = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .id("documents-search")
                        .debug_selector(|| "documents-search".to_string())
                        .w(if pc.narrow { px(pc.width) } else { px(260.0) })
                        .children(st.search.clone()),
                )
                .child(
                    kit::button(
                        "documents-subject",
                        format!("{subject_name} ▼"),
                        if f.subject.is_some() {
                            Tone::Accent
                        } else {
                            Tone::Plain
                        },
                        &p,
                        cx.listener(|this, _, _, cx| {
                            if let Some(t) = this.tab_mut() {
                                t.pages.documents.subjects_open ^= true;
                            }
                            cx.notify();
                        }),
                    )
                    .aria_label(format!("Subject: {subject_name}")),
                )
                .child(chip(
                    "documents-withdrawn",
                    "Show withdrawn",
                    withdrawn,
                    &p,
                    cx.listener(|this, _, _, cx| {
                        if let Some(t) = this.tab_mut() {
                            t.pages.documents.filter.show_withdrawn ^= true;
                        }
                        cx.notify();
                    }),
                )),
        )
        .children(subject_menu)
        .child(chip_row("Category", icon::FOLDER, cats, &p));
    let page = page_column("documents", "Documents")
        .child(kit::heading("Documents", 1, &p))
        .child(
            div()
                .max_w(px(860.0))
                .text_size(px(13.5))
                .text_color(p.muted)
                .child(format!(
                    "{} on file: receipts that prove entries, and the company's records. Bytes are content-addressed and verified on every read.",
                    fmt::count(current, "document", "documents")
                )),
        )
        .child(controls);
    let docs = model::listed(b, f);
    if docs.is_empty() {
        return page
            .child(kit::card(&p).child(kit::empty(icon::FILES, "No documents", "", &p)))
            .into_any_element();
    }
    let gap = 16.0;
    let per_row = kit::fit_columns(pc.width, 200.0, gap, usize::MAX);
    let tile_w = ((pc.width - gap * (per_row as f32 - 1.0)) / per_row as f32).min(280.0);
    let by_category = f.category.is_none();
    let mut page = page;
    for (category, files) in model::grouped(docs) {
        if by_category {
            page = page.child(
                div()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.muted)
                    .child(fmt::label(&category)),
            );
        }
        page = page.child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(px(gap))
                .children(
                    files
                        .into_iter()
                        .map(|a| tile(pc, a, tile_w, selected == Some(a.id), cx)),
                ),
        );
    }
    page.into_any_element()
}

fn pick_subject(this: &mut WbApp, s: Option<Subject>, cx: &mut Context<WbApp>) {
    if let Some(t) = this.tab_mut() {
        t.pages.documents.filter.subject = s;
        t.pages.documents.subjects_open = false;
    }
    cx.notify();
}

fn tile(pc: &PageCx<'_>, a: &Attachment, w: f32, on: bool, cx: &mut Context<WbApp>) -> AnyElement {
    let b = pc.books;
    let p = pc.p;
    let thumb = pc
        .state
        .receipts
        .thumb(&a.blob_sha, &a.mime_type, b.blob_root());
    let id = a.id;
    let title = model::tile_title(b, a);
    let sub = model::tile_sub(b, a);
    let withdrawn = a.withdrawn_at.is_some();
    let picture = div()
        .w_full()
        .h(px(170.0))
        .rounded(px(6.0))
        .bg(p.hover)
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center()
        .child(match thumb {
            Shown::Pages(pages) => match pages.first() {
                Some(img_) => img(img_.clone())
                    .w_full()
                    .h_full()
                    .object_fit(ObjectFit::Cover)
                    .into_any_element(),
                None => kit::icon(icon::FILE, 28.0, p.faint).into_any_element(),
            },
            Shown::Text { text, .. } => div()
                .size_full()
                .p(px(8.0))
                .text_size(px(10.5))
                .text_color(p.muted)
                .child(text.lines().take(14).collect::<Vec<_>>().join("\n"))
                .into_any_element(),
            Shown::Loading => div().text_color(p.faint).child("…").into_any_element(),
            Shown::Failed(why) => kit::icon(icon::FILE, 28.0, p.faint)
                .id(SharedString::from(format!("doc-thumb-failed-{id}")))
                .debug_selector(move || format!("doc-thumb-failed-{id}"))
                .aria_label(format!("No preview: {why}"))
                .into_any_element(),
        });
    div()
        .id(SharedString::from(format!("doc-tile-{id}")))
        .debug_selector(move || format!("doc-tile-{id}"))
        .role(gpui::Role::Link)
        .aria_label(format!("{title}, {sub}"))
        .w(px(w))
        .p(px(10.0))
        .rounded(px(10.0))
        .bg(if on { p.selected } else { p.surface })
        .border_1()
        .border_color(p.border)
        .hover(|s| s.border_color(p.accent))
        .cursor_pointer()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .on_click(cx.listener(move |this, _, _, cx| this.go(Route::Document(id), cx)))
        .child(picture)
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text)
                .truncate()
                .child(title),
        )
        .child(
            div()
                .text_size(px(11.5))
                .text_color(if withdrawn { p.warning } else { p.muted })
                .truncate()
                .child(sub),
        )
        .into_any_element()
}

fn fact(k: &str, v: impl Into<SharedString>, p: &Palette, narrow: bool) -> Div {
    div()
        .w_full()
        .flex()
        .gap(px(if narrow { 2.0 } else { 20.0 }))
        .when(narrow, |d| d.flex_col())
        .when(!narrow, |d| d.flex_row())
        .child(
            div()
                .w(px(if narrow { 0.0 } else { 120.0 }))
                .when(narrow, |d| d.w_full())
                .flex_shrink_0()
                .text_size(px(12.5))
                .text_color(p.muted)
                .child(k.to_string()),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .text_size(px(13.0))
                .text_color(p.text)
                .child(v.into()),
        )
}

fn render_document(pc: &PageCx<'_>, a: &Attachment, cx: &mut Context<WbApp>) -> AnyElement {
    let b = pc.books;
    let p = pc.p;
    let st = &pc.state.documents;
    let id = a.id;
    let top = div()
        .w_full()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            kit::link(
                "document-back",
                "← Documents",
                &p,
                cx.listener(|this, _, _, cx| this.go(Route::Documents, cx)),
            )
            .aria_label("Back to Documents"),
        )
        .child(
            div()
                .text_size(px(12.5))
                .text_color(p.muted)
                .child(format!("Document {id}")),
        );
    let actions = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap(px(8.0))
        .child(
            kit::button(
                "document-save",
                format!("{} Save a copy", icon::FILE_ARROW_UP),
                Tone::Plain,
                &p,
                cx.listener(move |this, _, _, cx| file_action(this, id, false, cx)),
            )
            .aria_label("Save a copy in your Downloads folder"),
        )
        .child(
            kit::button(
                "document-open",
                format!("{} Open", icon::ARROW_SQUARE_OUT),
                Tone::Plain,
                &p,
                cx.listener(move |this, _, _, cx| file_action(this, id, true, cx)),
            )
            .aria_label("Open a copy with its app"),
        );
    let said = st.said.as_ref().filter(|(d, _)| *d == id).map(|(_, r)| {
        let (text, color) = match r {
            Ok(path) => (format!("Saved {path}"), p.muted),
            Err(why) => (format!("Couldn't save a copy: {why}"), p.warning),
        };
        div()
            .id("document-said")
            .debug_selector(|| "document-said".to_string())
            .text_size(px(12.0))
            .text_color(color)
            .child(text)
    });
    let mut facts = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(fact("Category", fmt::label(&a.category), &p, pc.narrow))
        .child(fact(
            "Type",
            format!("{} · {}", a.mime_type, fmt::bytes(a.size_bytes)),
            &p,
            pc.narrow,
        ))
        .child(fact("Filed", fmt::timestamp(&a.created_at), &p, pc.narrow))
        .child(fact("SHA-256", a.blob_sha.clone(), &p, pc.narrow));
    if let Some(s) = b.statement(a.id) {
        facts = facts
            .child(fact(
                "Statement",
                format!(
                    "{}, {} – {}",
                    b.account_label(s.account_id),
                    fmt::date(s.period_start),
                    fmt::date(s.period_end)
                ),
                &p,
                pc.narrow,
            ))
            .child(fact(
                "Opening",
                fmt::dollars(s.opening_balance),
                &p,
                pc.narrow,
            ))
            .child(fact(
                "Closing",
                fmt::dollars(s.closing_balance),
                &p,
                pc.narrow,
            ));
    }
    let head = kit::card(&p)
        .child(top)
        .child(
            div()
                .id("document-name")
                .debug_selector(|| "document-name".to_string())
                .text_size(px(20.0))
                .font_weight(FontWeight::BOLD)
                .text_color(p.text)
                .child(a.file_name.clone()),
        )
        .child(actions)
        .children(said)
        .child(facts)
        .child(links(pc, a, cx))
        .when_some(a.description.clone(), |d, desc| {
            d.child(div().text_size(px(13.0)).text_color(p.muted).child(desc))
        })
        .when(a.withdrawn_at.is_some(), |d| {
            d.child(kit::pill(
                format!("Withdrawn: {}", a.withdrawn_reason.as_deref().unwrap_or("")),
                p.warning,
                p.warning_soft,
            ))
        });
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(16.0))
        .child(head)
        .child(kit::card(&p).child(preview(pc, a, "document", pc.width - 34.0)))
        .into_any_element()
}

/// Everything a document is linked to: a chip per subject, opening it.
fn links(pc: &PageCx<'_>, a: &Attachment, cx: &mut Context<WbApp>) -> Div {
    let b = pc.books;
    let p = pc.p;
    let links = b.links_of(a.id);
    let mut col = div().w_full().flex().flex_col().gap(px(4.0)).child(
        div()
            .text_size(px(11.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(p.faint)
            .child("LINKED TO"),
    );
    if links.is_empty() {
        col = col.child(
            div()
                .text_size(px(12.5))
                .text_color(p.muted)
                .child("Nothing yet: filed on its own."),
        );
    }
    for (i, s) in links.iter().enumerate() {
        let mut row = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .child(subject_chip(b, *s, &format!("document-link-{i}"), &p, cx));
        if let Subject::Entry(e) = s
            && let Some(x) = b.entry(*e)
        {
            row = row.child(div().text_size(px(11.5)).text_color(p.muted).child(format!(
                "{} · {}",
                fmt::date(x.date),
                fmt::dollars_or(x.amount)
            )));
        }
        if let Subject::Reconciliation(r) = s
            && let Some(r) = b.reconciliation(*r)
            && let Some(why) = &r.voided
        {
            row = row.child(
                div()
                    .text_size(px(11.5))
                    .text_color(p.warning)
                    .child(format!("voided: {why}")),
            );
        }
        col = col.child(row);
    }
    col
}

/// A chip naming a subject; it opens the subject when it has a page.
pub fn subject_chip(
    b: &Books,
    s: Subject,
    id: &str,
    p: &Palette,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let route = b.subject_route(s);
    let label = model::chip_label(b, s);
    let linked = route.is_some();
    let id: SharedString = id.to_string().into();
    let sel = id.clone();
    div()
        .id(id)
        .debug_selector(move || sel.to_string())
        .when(linked, |d| d.role(gpui::Role::Link))
        .aria_label(if linked {
            format!("Open {}", b.subject_label(s))
        } else {
            label.clone()
        })
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .px(px(8.0))
        .py(px(2.0))
        .rounded(px(999.0))
        .bg(if linked { p.accent_soft } else { p.hover })
        .text_size(px(11.5))
        .text_color(if linked { p.accent } else { p.muted })
        .child(kit::icon(
            subject_icon(s),
            12.0,
            if linked { p.accent } else { p.muted },
        ))
        .child(label)
        .when_some(route, |d, r| {
            d.cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| this.go(r.clone(), cx)))
        })
        .into_any_element()
}

/// The file itself: its pages, its picture, or its text (Markdown laid
/// out), at most `width` wide; an integrity error says so, never shows a
/// picture. Its elements are named `{prefix}-pages`, `-text`, `-error`
/// (the Document page and every entry's receipts draw this).
pub fn preview(pc: &PageCx<'_>, a: &Attachment, prefix: &str, width: f32) -> AnyElement {
    let p = pc.p;
    let shown = pc
        .state
        .receipts
        .full(&a.blob_sha, &a.mime_type, pc.books.blob_root());
    let named = |part: &str| {
        let name: SharedString = format!("{prefix}-{part}").into();
        let sel = name.clone();
        div().id(name).debug_selector(move || sel.to_string())
    };
    match shown {
        Shown::Loading => div()
            .text_color(p.faint)
            .child("Rendering…")
            .into_any_element(),
        Shown::Failed(why) => named("error")
            .role(gpui::Role::Alert)
            .aria_label(format!("This file can't be shown: {why}"))
            .text_size(px(13.0))
            .text_color(p.negative)
            .child(format!("This file can't be shown: {why}"))
            .into_any_element(),
        Shown::Pages(pages) => {
            let count = pages.len();
            named("pages")
                .w_full()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .children(pages.into_iter().enumerate().map(|(i, page)| {
                    let s = page.size(0);
                    let (w, h) = (s.width.0 as f32, s.height.0 as f32);
                    let shown_w = w.min(width).max(1.0);
                    let picture = img(page)
                        .id(SharedString::from(format!("{prefix}-page-{i}")))
                        .w(px(shown_w))
                        .h(px(h * shown_w / w.max(1.0)))
                        .object_fit(ObjectFit::Contain);
                    div().flex().flex_col().child(picture).when(count > 1, |d| {
                        d.child(
                            div()
                                .text_size(px(11.0))
                                .text_color(p.faint)
                                .child(format!("Page {} of {count}", i + 1)),
                        )
                    })
                }))
                .into_any_element()
        }
        Shown::Text { text, markdown } => named("text")
            .w_full()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .children(if markdown {
                markdown_blocks(&text, &p)
            } else {
                vec![
                    div()
                        .font_family("monospace")
                        .text_size(px(12.5))
                        .text_color(p.text)
                        .child(text)
                        .into_any_element(),
                ]
            })
            .into_any_element(),
    }
}

/// Markdown as blocks of text: headings, paragraphs, list items, code.
/// No image or link is ever fetched: their text is shown.
fn markdown_blocks(src: &str, p: &Palette) -> Vec<AnyElement> {
    use pulldown_cmark::{Event, Parser, Tag, TagEnd};
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut level = 0usize;
    let mut code = false;
    let mut item = false;
    let flush =
        |out: &mut Vec<AnyElement>, cur: &mut String, level: usize, code: bool, item: bool| {
            let text = std::mem::take(cur);
            if text.trim().is_empty() {
                return;
            }
            let d = div().text_color(p.text);
            let d = if level > 0 {
                d.text_size(px(if level == 1 { 20.0 } else { 16.0 }))
                    .font_weight(FontWeight::SEMIBOLD)
            } else if code {
                d.font_family("monospace")
                    .text_size(px(12.5))
                    .bg(p.hover)
                    .p(px(8.0))
                    .rounded(px(6.0))
            } else {
                d.text_size(px(13.5))
            };
            let text = if item {
                format!("•  {}", text.trim())
            } else {
                text
            };
            out.push(d.child(text).into_any_element());
        };
    for ev in Parser::new(src) {
        match ev {
            Event::Start(Tag::Heading { level: l, .. }) => level = l as usize,
            Event::Start(Tag::CodeBlock(_)) => code = true,
            Event::Start(Tag::Item) => item = true,
            Event::End(TagEnd::Heading(_)) => {
                flush(&mut out, &mut cur, level, code, item);
                level = 0;
            }
            Event::End(TagEnd::CodeBlock) => {
                flush(&mut out, &mut cur, level, code, item);
                code = false;
            }
            Event::End(TagEnd::Paragraph) | Event::End(TagEnd::Item) => {
                flush(&mut out, &mut cur, level, code, item);
                item = false;
            }
            Event::Text(t) | Event::Code(t) => cur.push_str(&t),
            Event::SoftBreak => cur.push(' '),
            Event::HardBreak => cur.push('\n'),
            _ => {}
        }
    }
    flush(&mut out, &mut cur, level, code, item);
    out
}

/// "Save a copy" (and "Open"): a copy in Downloads, never over a file
/// there, opened with its app on "Open"; tests never open one.
fn file_action(this: &mut WbApp, id: u64, open: bool, cx: &mut Context<WbApp>) {
    let Some(t) = this.tab_mut() else { return };
    let Some(b) = t.books.clone() else { return };
    let Some(a) = b.attachments.iter().find(|a| a.id == id) else {
        return;
    };
    let dir = t
        .pages
        .documents
        .downloads
        .clone()
        .unwrap_or_else(crate::export::downloads_dir);
    let result = model::save_copy_in(&b, a, &dir).map(|path| {
        if open {
            open_saved(&path);
        }
        path.display().to_string()
    });
    t.pages.documents.said = Some((id, result));
    cx.notify();
}

#[cfg(not(test))]
fn open_saved(path: &std::path::Path) {
    crate::export::open(path);
}
#[cfg(test)]
fn open_saved(_: &std::path::Path) {}

/// The documents linked to `subjects`: each file's name (opening its
/// page), its category and description, and the other places it is
/// linked (`here` left out) as chips that open them. The egui
/// documents_card_with's INVARIANTS hold: exactly
/// Books::documents_for(subjects), in order; empty says `empty`.
#[allow(clippy::too_many_arguments)]
pub fn card(
    pc: &PageCx<'_>,
    id: &'static str,
    title: &str,
    subjects: &[Subject],
    here: &[Subject],
    empty: &str,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let b = pc.books;
    let p = pc.p;
    let docs = b.documents_for(subjects);
    let count = (!docs.is_empty())
        .then(|| kit::pill(docs.len().to_string(), p.muted, p.hover).into_any_element());
    let body = if docs.is_empty() {
        div()
            .text_size(px(13.0))
            .text_color(p.muted)
            .child(empty.to_string())
    } else {
        let mut col = div().w_full().flex().flex_col().gap(px(8.0));
        for (i, d) in docs.iter().enumerate() {
            if i > 0 {
                col = col.child(kit::rule(&p));
            }
            let doc = d.id;
            let elsewhere: Vec<Subject> = b
                .links_of(d.id)
                .iter()
                .copied()
                .filter(|s| !here.contains(s))
                .collect();
            let chips: Vec<AnyElement> = elsewhere
                .iter()
                .enumerate()
                .map(|(k, s)| subject_chip(b, *s, &format!("{id}-{i}-also-{k}"), &p, cx))
                .collect();
            col = col.child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .gap(px(8.0))
                    .child(kit::icon(file_icon(d), 18.0, p.muted))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                kit::link(
                                    format!("{id}-{i}"),
                                    d.file_name.clone(),
                                    &p,
                                    cx.listener(move |this, _, _, cx| {
                                        this.go(Route::Document(doc), cx)
                                    }),
                                )
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(p.muted)
                                    .child(model::card_sub(b, d)),
                            )
                            .when(!chips.is_empty(), |c| {
                                c.child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(px(4.0))
                                        .child(
                                            div()
                                                .text_size(px(11.5))
                                                .text_color(p.faint)
                                                .child("Also on"),
                                        )
                                        .children(chips),
                                )
                            }),
                    ),
            );
        }
        col
    };
    kit::titled_card(id, &p, title.to_string(), count, body).into_any_element()
}
