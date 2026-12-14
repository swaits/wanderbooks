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
use super::theme::{MONO_FONT_FAMILY, Palette, mono_font};
use crate::books::Books;
use crate::fmt;
use crate::icons as icon;
use crate::nav::Route;
use crate::pages::documents::{self as model, file_icon, subject_icon};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, AppContext, Bounds, ClipboardItem, Context, CursorStyle, DispatchPhase, Div,
    Element, ElementId, Entity, FocusHandle, FontStyle, FontWeight, GlobalElementId,
    HighlightStyle, Hitbox, HitboxBehavior, Hsla, InspectorElementId, InteractiveElement,
    IntoElement, KeyDownEvent, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ObjectFit, ParentElement, Pixels, Role, SharedString, StatefulInteractiveElement,
    StrikethroughStyle, Styled, StyledImage, StyledText, TextAlign, UnderlineStyle, Window, div,
    fill, img, point, px,
};
use ledger_store::{Attachment, Subject};
use std::cell::RefCell;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;

/// Wider than this, an open document sits beside the list.
const SPLIT_MIN: f32 = 900.0;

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
    /// What was last copied on the Document page (`(doc_id, field)`).
    pub copied: Option<(u64, &'static str)>,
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

/// The list, with `selected`'s detail beside it when wide (in its place
/// when narrow).
pub fn render(pc: &PageCx<'_>, selected: Option<u64>, cx: &mut Context<WbApp>) -> AnyElement {
    let b = pc.books;
    let doc = selected.and_then(|id| b.attachments.iter().find(|a| a.id == id));
    match doc {
        None if selected.is_some() => page_column("document", "Document")
            .child(
                kit::card(&pc.p)
                    .child(
                        kit::link(
                            "document-back",
                            "← Documents",
                            &pc.p,
                            cx.listener(|this, _, _, cx| this.go(Route::Documents, cx)),
                        )
                        .aria_label("Back to Documents"),
                    )
                    .child(kit::empty(
                        icon::FILE,
                        "No such document",
                        "It isn't in these books.",
                        &pc.p,
                    )),
            )
            .into_any_element(),
        None => render_list(pc, None, pc.width, cx),
        Some(a) if pc.width >= SPLIT_MIN => {
            let detail_w = (pc.width * 0.5).max(440.0);
            let list_w = (pc.width - detail_w - 16.0).max(1.0);
            div()
                .id("documents-split")
                .debug_selector(|| "documents-split".to_string())
                .w_full()
                .flex()
                .flex_row()
                .items_start()
                .gap(px(16.0))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .child(render_list(pc, Some(a.id), list_w, cx)),
                )
                .child(
                    div().w(px(detail_w)).flex_shrink_0().child(
                        page_column("document", "Document")
                            .child(render_document(pc, a, detail_w, true, cx)),
                    ),
                )
                .into_any_element()
        }
        Some(a) => page_column("document", "Document")
            .child(render_document(pc, a, pc.width, false, cx))
            .into_any_element(),
    }
}

fn render_list(
    pc: &PageCx<'_>,
    selected: Option<u64>,
    width: f32,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let b = pc.books;
    let p = pc.p;
    let st = &pc.state.documents;
    let list_narrow = width < 560.0;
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
                        .w(if list_narrow {
                            px(width)
                        } else {
                            px(260.0_f32.min(width))
                        })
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
    let per_row = kit::fit_columns(width, 200.0, gap, usize::MAX);
    let tile_w = ((width - gap * (per_row as f32 - 1.0)) / per_row as f32).min(280.0);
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
                .id(SharedString::from(format!("doc-thumb-text-{id}")))
                .debug_selector(move || format!("doc-thumb-text-{id}"))
                .size_full()
                .p(px(8.0))
                .overflow_hidden()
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
        .aria_selected(on)
        .w(px(w))
        .p(px(10.0))
        .rounded(px(10.0))
        .bg(if on { p.selected } else { p.surface })
        .border_1()
        .border_color(if on { p.accent } else { p.border })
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

fn fact_el(k: &str, v: impl IntoElement, p: &Palette, narrow: bool) -> Div {
    div()
        .w_full()
        .flex()
        .gap(px(if narrow { 2.0 } else { 20.0 }))
        .when(narrow, |d| d.flex_col())
        .when(!narrow, |d| d.flex_row().items_center())
        .child(
            div()
                .when(narrow, |d| d.w_full())
                .when(!narrow, |d| d.w(px(120.0)).flex_shrink_0())
                .text_size(px(12.5))
                .text_color(p.muted)
                .child(k.to_string()),
        )
        .child(
            div()
                .when(narrow, |d| d.w_full())
                .when(!narrow, |d| d.flex_1())
                .min_w(px(0.0))
                .text_size(px(13.0))
                .text_color(p.text)
                .child(v),
        )
}

fn fact(k: &str, v: impl Into<SharedString>, p: &Palette, narrow: bool) -> Div {
    fact_el(k, v.into(), p, narrow)
}

/// A value that copies `value` to the clipboard when clicked.
#[allow(clippy::too_many_arguments)]
fn copy_value(
    id: &'static str,
    doc_id: u64,
    field: &'static str,
    aria_what: &str,
    display: Div,
    value: String,
    copied: Option<(u64, &'static str)>,
    p: &Palette,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let is_copied = copied == Some((doc_id, field));
    let aria = if is_copied {
        format!("{aria_what}: {value}, copied")
    } else {
        format!("{aria_what}: {value}")
    };
    let hover = p.hover;
    div()
        .id(id)
        .debug_selector(move || id.to_string())
        .role(Role::Button)
        .aria_label(aria)
        .aria_description("Click to copy")
        .w_full()
        .min_w(px(0.0))
        .rounded(px(6.0))
        .px(px(4.0))
        .py(px(1.0))
        .mx(px(-4.0))
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .on_click(cx.listener(move |this, _, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(value.clone()));
            if let Some(t) = this.tab_mut() {
                t.pages.documents.copied = Some((doc_id, field));
            }
            cx.notify();
        }))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .child(display)
        .child(if is_copied {
            div()
                .flex_shrink_0()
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

fn render_document(
    pc: &PageCx<'_>,
    a: &Attachment,
    width: f32,
    split: bool,
    cx: &mut Context<WbApp>,
) -> AnyElement {
    let b = pc.books;
    let p = pc.p;
    let st = &pc.state.documents;
    let id = a.id;
    let doc_narrow = pc.narrow || width < 500.0;
    let top = if split {
        div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(p.muted)
                    .child(format!("Document {id}")),
            )
            .child(kit::icon_button(
                "document-back",
                icon::X,
                "Close document",
                true,
                &p,
                cx.listener(|this, _, _, cx| this.go(Route::Documents, cx)),
            ))
    } else {
        div()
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
            )
    };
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
    let sha_el = copy_value(
        "document-sha",
        id,
        "sha",
        "SHA-256",
        div()
            .flex_1()
            .min_w(px(0.0))
            .font(mono_font())
            .text_size(px(11.5))
            .text_color(p.text)
            .truncate()
            .child(a.blob_sha.clone()),
        a.blob_sha.clone(),
        st.copied,
        &p,
        cx,
    );
    let mut facts = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(fact("Category", fmt::label(&a.category), &p, doc_narrow))
        .child(fact(
            "Type",
            format!("{} · {}", a.mime_type, fmt::bytes(a.size_bytes)),
            &p,
            doc_narrow,
        ))
        .child(fact("Filed", fmt::timestamp(&a.created_at), &p, doc_narrow))
        .child(fact_el("SHA-256", sha_el, &p, doc_narrow));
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
                doc_narrow,
            ))
            .child(fact(
                "Opening",
                fmt::dollars(s.opening_balance),
                &p,
                doc_narrow,
            ))
            .child(fact(
                "Closing",
                fmt::dollars(s.closing_balance),
                &p,
                doc_narrow,
            ));
    }
    let name_el = copy_value(
        "document-name",
        id,
        "name",
        "File name",
        div()
            .flex_1()
            .min_w(px(0.0))
            .text_size(px(20.0))
            .font_weight(FontWeight::BOLD)
            .text_color(p.text)
            .child(a.file_name.clone()),
        a.file_name.clone(),
        st.copied,
        &p,
        cx,
    );
    let head = kit::card(&p)
        .child(top)
        .child(name_el)
        .child(actions)
        .children(said)
        .child(facts)
        .child(links(pc, a, cx))
        .when_some(a.description.clone(), |d, desc| {
            d.child(
                div()
                    .id("document-description")
                    .debug_selector(|| "document-description".to_string())
                    .role(Role::Note)
                    .aria_label(desc.clone())
                    .text_size(px(13.0))
                    .text_color(p.muted)
                    .child(desc),
            )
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
        .child(kit::card(&p).child(preview(pc, a, "document", (width - 34.0).max(1.0))))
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
        let msg = "Nothing yet: filed on its own.";
        col = col.child(
            div()
                .id("document-links-empty")
                .role(Role::Status)
                .aria_label(msg)
                .text_size(px(12.5))
                .text_color(p.muted)
                .child(msg),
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
                markdown_blocks(prefix, &text, &p)
            } else {
                vec![
                    div()
                        .w_full()
                        .min_w(px(0.0))
                        .font(mono_font())
                        .text_size(px(12.5))
                        .text_color(p.text)
                        .child(selectable_text(
                            format!("{prefix}-plain-text"),
                            text.clone(),
                            StyledText::new(SharedString::from(text)),
                            p.selected,
                        ))
                        .into_any_element(),
                ]
            })
            .into_any_element(),
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct InlineStyle {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    pub link: bool,
    pub image: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct InlineSpan {
    pub range: Range<usize>,
    pub style: InlineStyle,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct StyledRunText {
    pub text: String,
    pub spans: Vec<InlineSpan>,
}

impl StyledRunText {
    fn push(&mut self, s: &str, style: InlineStyle) {
        if s.is_empty() {
            return;
        }
        let start = self.text.len();
        self.text.push_str(s);
        let end = self.text.len();
        if let Some(last) = self.spans.last_mut()
            && last.style == style
            && last.range.end == start
        {
            last.range.end = end;
        } else {
            self.spans.push(InlineSpan {
                range: start..end,
                style,
            });
        }
    }

    fn is_empty(&self) -> bool {
        self.text.trim().is_empty()
    }

    fn trim_end_ws(&mut self) {
        let trimmed = self.text.trim_end().len();
        if trimmed < self.text.len() {
            self.text.truncate(trimmed);
            self.spans.retain_mut(|s| {
                if s.range.start >= trimmed {
                    false
                } else {
                    s.range.end = s.range.end.min(trimmed);
                    true
                }
            });
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum MdBlock {
    Heading {
        level: usize,
        content: StyledRunText,
        quote: usize,
    },
    Paragraph {
        content: StyledRunText,
        quote: usize,
    },
    ListItem {
        depth: usize,
        marker: String,
        content: StyledRunText,
        quote: usize,
    },
    CodeBlock {
        text: String,
        quote: usize,
    },
    Rule {
        quote: usize,
    },
    Table {
        alignments: Vec<pulldown_cmark::Alignment>,
        headers: Vec<StyledRunText>,
        rows: Vec<Vec<StyledRunText>>,
        quote: usize,
    },
}

enum ListKind {
    Bullet,
    Ordered(u64),
}

struct TableBuilder {
    alignments: Vec<pulldown_cmark::Alignment>,
    headers: Vec<StyledRunText>,
    rows: Vec<Vec<StyledRunText>>,
    cur_row: Vec<StyledRunText>,
}

#[derive(Default)]
struct MdState {
    strong: usize,
    emphasis: usize,
    strike: usize,
    link: usize,
    image: usize,
    heading: usize,
    code_block: bool,
    quote: usize,
    lists: Vec<ListKind>,
    item_needs_marker: Vec<bool>,
    cur: StyledRunText,
    table: Option<TableBuilder>,
    blocks: Vec<MdBlock>,
}

impl MdState {
    fn inline_style(&self, code: bool) -> InlineStyle {
        InlineStyle {
            bold: self.strong > 0,
            italic: self.emphasis > 0 || self.image > 0,
            strike: self.strike > 0,
            code,
            link: self.link > 0,
            image: self.image > 0,
        }
    }

    fn flush_text_block(&mut self) {
        let mut content = std::mem::take(&mut self.cur);
        content.trim_end_ws();
        if content.is_empty() {
            return;
        }
        if self.heading > 0 {
            self.blocks.push(MdBlock::Heading {
                level: self.heading,
                content,
                quote: self.quote,
            });
        } else if self.code_block {
            self.blocks.push(MdBlock::CodeBlock {
                text: content.text,
                quote: self.quote,
            });
        } else if !self.lists.is_empty() {
            let marker = if self.item_needs_marker.last().copied().unwrap_or(false) {
                if let Some(last) = self.item_needs_marker.last_mut() {
                    *last = false;
                }
                match self.lists.last_mut() {
                    Some(ListKind::Bullet) => "•".to_string(),
                    Some(ListKind::Ordered(n)) => {
                        let m = format!("{n}.");
                        *n += 1;
                        m
                    }
                    None => String::new(),
                }
            } else {
                String::new()
            };
            self.blocks.push(MdBlock::ListItem {
                depth: self.lists.len(),
                marker,
                content,
                quote: self.quote,
            });
        } else {
            self.blocks.push(MdBlock::Paragraph {
                content,
                quote: self.quote,
            });
        }
    }
}

/// Parse Markdown (tables, strikethrough, task lists, inline styling) into blocks.
/// No image or link is ever fetched or executed.
pub(super) fn parse_markdown(src: &str) -> Vec<MdBlock> {
    use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
    let src = src.strip_prefix('\u{feff}').unwrap_or(src);
    let opts = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut st = MdState::default();
    for ev in Parser::new_ext(src, opts) {
        match ev {
            Event::Start(Tag::Heading { level, .. }) => {
                st.flush_text_block();
                st.heading = level as usize;
            }
            Event::End(TagEnd::Heading(_)) => {
                st.flush_text_block();
                st.heading = 0;
            }
            Event::Start(Tag::CodeBlock(_)) => {
                st.flush_text_block();
                st.code_block = true;
            }
            Event::End(TagEnd::CodeBlock) => {
                st.flush_text_block();
                st.code_block = false;
            }
            Event::Start(Tag::BlockQuote(_)) => {
                st.flush_text_block();
                st.quote += 1;
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                st.flush_text_block();
                st.quote = st.quote.saturating_sub(1);
            }
            Event::Start(Tag::List(first)) => {
                st.flush_text_block();
                st.lists.push(match first {
                    Some(n) => ListKind::Ordered(n),
                    None => ListKind::Bullet,
                });
            }
            Event::End(TagEnd::List(_)) => {
                st.flush_text_block();
                st.lists.pop();
            }
            Event::Start(Tag::Item) => {
                st.flush_text_block();
                st.item_needs_marker.push(true);
            }
            Event::End(TagEnd::Item) => {
                st.flush_text_block();
                st.item_needs_marker.pop();
            }
            Event::End(TagEnd::Paragraph) => {
                if st.table.is_none() {
                    st.flush_text_block();
                }
            }
            Event::Start(Tag::Strong) => st.strong += 1,
            Event::End(TagEnd::Strong) => st.strong = st.strong.saturating_sub(1),
            Event::Start(Tag::Emphasis) => st.emphasis += 1,
            Event::End(TagEnd::Emphasis) => st.emphasis = st.emphasis.saturating_sub(1),
            Event::Start(Tag::Strikethrough) => st.strike += 1,
            Event::End(TagEnd::Strikethrough) => st.strike = st.strike.saturating_sub(1),
            Event::Start(Tag::Link { .. }) => st.link += 1,
            Event::End(TagEnd::Link) => st.link = st.link.saturating_sub(1),
            Event::Start(Tag::Image { .. }) => st.image += 1,
            Event::End(TagEnd::Image) => st.image = st.image.saturating_sub(1),
            Event::Start(Tag::Table(alignments)) => {
                st.flush_text_block();
                st.table = Some(TableBuilder {
                    alignments,
                    headers: Vec::new(),
                    rows: Vec::new(),
                    cur_row: Vec::new(),
                });
            }
            Event::End(TagEnd::TableHead) => {
                if let Some(t) = st.table.as_mut() {
                    t.headers = std::mem::take(&mut t.cur_row);
                }
            }
            Event::End(TagEnd::TableRow) => {
                if let Some(t) = st.table.as_mut() {
                    let row = std::mem::take(&mut t.cur_row);
                    t.rows.push(row);
                }
            }
            Event::End(TagEnd::TableCell) => {
                let mut cell = std::mem::take(&mut st.cur);
                cell.trim_end_ws();
                if let Some(t) = st.table.as_mut() {
                    t.cur_row.push(cell);
                }
            }
            Event::End(TagEnd::Table) => {
                if let Some(t) = st.table.take() {
                    st.blocks.push(MdBlock::Table {
                        alignments: t.alignments,
                        headers: t.headers,
                        rows: t.rows,
                        quote: st.quote,
                    });
                }
            }
            Event::Rule => {
                st.flush_text_block();
                st.blocks.push(MdBlock::Rule { quote: st.quote });
            }
            Event::TaskListMarker(checked) => {
                let s = if checked { "☑ " } else { "☐ " };
                let style = st.inline_style(false);
                st.cur.push(s, style);
            }
            Event::Text(t) => {
                let style = st.inline_style(false);
                st.cur.push(&t, style);
            }
            Event::Code(t) => {
                let style = st.inline_style(true);
                st.cur.push(&t, style);
            }
            Event::SoftBreak => {
                let style = st.inline_style(false);
                st.cur.push(if st.code_block { "\n" } else { " " }, style);
            }
            Event::HardBreak => {
                let style = st.inline_style(false);
                st.cur.push("\n", style);
            }
            _ => {}
        }
    }
    st.flush_text_block();
    st.blocks
}

fn build_styled_text(content: &StyledRunText, p: &Palette) -> StyledText {
    let mut highlights = Vec::new();
    let mut font_overrides = Vec::new();
    for span in &content.spans {
        let s = span.style;
        let hl = HighlightStyle {
            color: if s.link {
                Some(p.accent)
            } else if s.image {
                Some(p.muted)
            } else {
                None
            },
            font_weight: s.bold.then_some(FontWeight::BOLD),
            font_style: s.italic.then_some(FontStyle::Italic),
            background_color: s.code.then_some(p.hover),
            underline: s.link.then_some(UnderlineStyle {
                thickness: px(1.0),
                color: Some(p.accent),
                wavy: false,
            }),
            strikethrough: s.strike.then_some(StrikethroughStyle {
                thickness: px(1.0),
                color: None,
            }),
            fade_out: None,
        };
        if hl != HighlightStyle::default() {
            highlights.push((span.range.clone(), hl));
        }
        if s.code {
            font_overrides.push((span.range.clone(), SharedString::from(MONO_FONT_FAMILY)));
        }
    }
    let mut st = StyledText::new(SharedString::from(content.text.clone()));
    if !highlights.is_empty() {
        st = st.with_highlights(highlights);
    }
    if !font_overrides.is_empty() {
        st = st.with_font_family_overrides(font_overrides);
    }
    st
}

fn wrap_quote(el: AnyElement, depth: usize, p: &Palette) -> AnyElement {
    if depth == 0 {
        return el;
    }
    div()
        .w_full()
        .border_l(px(3.0))
        .border_color(p.border)
        .pl(px(12.0))
        .text_color(p.muted)
        .child(el)
        .into_any_element()
}

/// Markdown as blocks of styled selectable text and tables: headings,
/// paragraphs, blockquotes, lists (bullet, ordered, task), code blocks,
/// horizontal rules, and GFM tables. No image or link is ever fetched or
/// automatically executed.
fn markdown_blocks(prefix: &str, src: &str, p: &Palette) -> Vec<AnyElement> {
    let blocks = parse_markdown(src);
    let mut out = Vec::with_capacity(blocks.len());
    let mut table_ix = 0usize;
    for (idx, block) in blocks.into_iter().enumerate() {
        let block_id = format!("{prefix}-md-{idx}");
        let el = match block {
            MdBlock::Heading {
                level,
                content,
                quote,
            } => {
                let size = match level {
                    1 => 20.0,
                    2 => 17.0,
                    3 => 15.0,
                    _ => 13.5,
                };
                let weight = if level == 1 {
                    FontWeight::BOLD
                } else {
                    FontWeight::SEMIBOLD
                };
                let styled = build_styled_text(&content, p);
                let inner = div()
                    .w_full()
                    .min_w(px(0.0))
                    .text_size(px(size))
                    .font_weight(weight)
                    .text_color(p.text)
                    .child(selectable_text_with_a11y(
                        block_id,
                        content.text,
                        styled,
                        p.selected,
                        Role::Heading,
                        Some(level),
                    ))
                    .into_any_element();
                wrap_quote(inner, quote, p)
            }
            MdBlock::Paragraph { content, quote } => {
                let styled = build_styled_text(&content, p);
                let inner = div()
                    .w_full()
                    .min_w(px(0.0))
                    .text_size(px(13.5))
                    .text_color(if quote > 0 { p.muted } else { p.text })
                    .child(selectable_text(block_id, content.text, styled, p.selected))
                    .into_any_element();
                wrap_quote(inner, quote, p)
            }
            MdBlock::ListItem {
                depth,
                marker,
                content,
                quote,
            } => {
                let styled = build_styled_text(&content, p);
                let indent = (depth.saturating_sub(1) as f32) * 16.0;
                let inner = div()
                    .w_full()
                    .min_w(px(0.0))
                    .pl(px(indent))
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(px(8.0))
                    .child(
                        div()
                            .min_w(px(14.0))
                            .flex_shrink_0()
                            .text_size(px(13.5))
                            .text_color(p.muted)
                            .child(marker),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .text_size(px(13.5))
                            .text_color(if quote > 0 { p.muted } else { p.text })
                            .child(selectable_text_with_a11y(
                                block_id,
                                content.text,
                                styled,
                                p.selected,
                                Role::ListItem,
                                None,
                            )),
                    )
                    .into_any_element();
                wrap_quote(inner, quote, p)
            }
            MdBlock::CodeBlock { text, quote } => {
                let styled = StyledText::new(SharedString::from(text.clone()));
                let inner = div()
                    .w_full()
                    .min_w(px(0.0))
                    .font(mono_font())
                    .text_size(px(12.5))
                    .text_color(p.text)
                    .bg(p.hover)
                    .border_1()
                    .border_color(p.border)
                    .p(px(10.0))
                    .rounded(px(6.0))
                    .child(selectable_text(block_id, text, styled, p.selected))
                    .into_any_element();
                wrap_quote(inner, quote, p)
            }
            MdBlock::Rule { quote } => wrap_quote(kit::rule(p).into_any_element(), quote, p),
            MdBlock::Table {
                alignments,
                headers,
                rows,
                quote,
            } => {
                let tid: SharedString = format!("{prefix}-md-table-{table_ix}").into();
                table_ix += 1;
                let tsel = tid.clone();
                let cols = headers
                    .len()
                    .max(rows.iter().map(Vec::len).max().unwrap_or(0))
                    .max(1);
                let align_of = |c: usize| {
                    alignments
                        .get(c)
                        .copied()
                        .unwrap_or(pulldown_cmark::Alignment::None)
                };
                let render_row = |row_ix: usize,
                                  cells: Vec<StyledRunText>,
                                  header: bool|
                 -> AnyElement {
                    let row_cells = (0..cols).map(|c| {
                        let cell = cells.get(c).cloned().unwrap_or_default();
                        let cid = format!("{tid}-r{row_ix}-c{c}");
                        let styled = build_styled_text(&cell, p);
                        let mut d = div()
                            .flex_1()
                            .min_w(px(0.0))
                            .px(px(8.0))
                            .py(px(6.0))
                            .text_size(px(12.5))
                            .text_color(p.text);
                        if header {
                            d = d.font_weight(FontWeight::SEMIBOLD);
                        }
                        d = match align_of(c) {
                            pulldown_cmark::Alignment::Right => d.text_align(TextAlign::Right),
                            pulldown_cmark::Alignment::Center => d.text_align(TextAlign::Center),
                            _ => d.text_align(TextAlign::Left),
                        };
                        d.child(selectable_text(cid, cell.text, styled, p.selected))
                    });
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_start()
                        .when(header, |d| {
                            d.bg(p.hover).border_b_1().border_color(p.border)
                        })
                        .when(!header && row_ix > 0, |d| {
                            d.border_t_1().border_color(p.border)
                        })
                        .children(row_cells)
                        .into_any_element()
                };
                let mut table_div = div()
                    .id(tid.clone())
                    .debug_selector(move || tsel.to_string())
                    .role(Role::Table)
                    .w_full()
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(p.border)
                    .overflow_hidden()
                    .flex()
                    .flex_col();
                if !headers.is_empty() {
                    table_div = table_div.child(render_row(0, headers, true));
                }
                for (ri, r) in rows.into_iter().enumerate() {
                    table_div = table_div.child(render_row(ri, r, false));
                }
                wrap_quote(table_div.into_any_element(), quote, p)
            }
        };
        out.push(el);
    }
    out
}

#[derive(Default)]
struct SelectableInner {
    anchor: Option<usize>,
    head: Option<usize>,
    dragging: bool,
    focus: Option<FocusHandle>,
    raw: SharedString,
}

impl SelectableInner {
    fn range(&self) -> Option<Range<usize>> {
        let (a, b) = (self.anchor?, self.head?);
        let (start, end) = if a <= b { (a, b) } else { (b, a) };
        let start = snap_char_boundary(&self.raw, start);
        let end = snap_char_boundary(&self.raw, end);
        (start < end).then_some(start..end)
    }
}

fn snap_char_boundary(s: &str, ix: usize) -> usize {
    let mut i = ix.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn word_bounds(s: &str, ix: usize) -> Range<usize> {
    let ix = snap_char_boundary(s, ix);
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut start = ix;
    for (i, ch) in s[..ix].char_indices().rev() {
        if is_word(ch) {
            start = i;
        } else {
            break;
        }
    }
    let mut end = ix;
    for (off, ch) in s[ix..].char_indices() {
        if is_word(ch) {
            end = ix + off + ch.len_utf8();
        } else {
            break;
        }
    }
    start..end
}

fn selectable_text(
    id: impl Into<SharedString>,
    raw: impl Into<SharedString>,
    styled: StyledText,
    selection_bg: Hsla,
) -> AnyElement {
    selectable_text_with_a11y(id, raw, styled, selection_bg, Role::Label, None)
}

fn selectable_text_with_a11y(
    id: impl Into<SharedString>,
    raw: impl Into<SharedString>,
    styled: StyledText,
    selection_bg: Hsla,
    role: Role,
    level: Option<usize>,
) -> AnyElement {
    let id: SharedString = id.into();
    let sel = id.clone();
    let raw: SharedString = raw.into();
    let inner_id: SharedString = format!("{id}-sel").into();
    div()
        .id(ElementId::Name(id))
        .debug_selector(move || sel.to_string())
        .w_full()
        .min_w(px(0.0))
        .child(SelectableText {
            id: ElementId::Name(inner_id),
            raw,
            styled,
            selection_bg,
            role,
            level,
        })
        .into_any_element()
}

struct SelectableText {
    id: ElementId,
    raw: SharedString,
    styled: StyledText,
    selection_bg: Hsla,
    role: Role,
    level: Option<usize>,
}

impl Element for SelectableText {
    type RequestLayoutState = ();
    type PrepaintState = (Hitbox, Rc<RefCell<SelectableInner>>);

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn a11y_role(&self) -> Option<gpui::accesskit::Role> {
        Some(self.role)
    }

    fn write_a11y_info(&self, node: &mut gpui::accesskit::Node) {
        node.set_label(self.raw.to_string());
        if let Some(level) = self.level {
            node.set_level(level);
        }
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.styled.request_layout(None, inspector_id, window, cx)
    }

    fn prepaint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.styled
            .prepaint(None, inspector_id, bounds, state, window, cx);
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let inner = window.with_element_state::<Rc<RefCell<SelectableInner>>, _>(
            global_id.unwrap(),
            |existing, window| {
                let rc = existing.unwrap_or_default();
                {
                    let mut st = rc.borrow_mut();
                    if st.raw != self.raw {
                        st.anchor = None;
                        st.head = None;
                        st.dragging = false;
                        st.raw = self.raw.clone();
                    }
                    let focus = st.focus.get_or_insert_with(|| cx.focus_handle()).clone();
                    window.set_focus_handle(&focus, cx);
                }
                (rc.clone(), rc)
            },
        );
        (hitbox, inner)
    }

    fn paint(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request: &mut Self::RequestLayoutState,
        (hitbox, inner): &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.set_cursor_style(CursorStyle::IBeam, hitbox);
        let text_layout = self.styled.layout().clone();
        let _ = text_layout.paint_background(window, cx);

        let focus = inner.borrow().focus.clone();
        let focused = focus.as_ref().is_some_and(|f| f.is_focused(window));
        if focused && let Some(sel) = inner.borrow().range() {
            let line_height = text_layout.line_height();
            let bounds = text_layout.bounds();
            let mut y = bounds.origin.y;
            let mut line_start = 0usize;
            for line in text_layout.line_layouts() {
                let line_len = line.len();
                let wb = line.wrap_boundaries();
                for row_ix in 0..=wb.len() {
                    let row_start = if row_ix == 0 {
                        0
                    } else {
                        let b = wb[row_ix - 1];
                        line.runs()[b.run_ix].glyphs[b.glyph_ix].index
                    };
                    let row_end = if row_ix < wb.len() {
                        let b = wb[row_ix];
                        line.runs()[b.run_ix].glyphs[b.glyph_ix].index
                    } else {
                        line_len
                    };
                    let abs_start = line_start + row_start;
                    let abs_end = line_start + row_end;
                    if sel.end > abs_start && sel.start < abs_end {
                        let a = sel.start.max(abs_start) - line_start;
                        let b = sel.end.min(abs_end) - line_start;
                        let row_x0 = line.unwrapped_layout.x_for_index(row_start);
                        let x1 = bounds.origin.x + line.unwrapped_layout.x_for_index(a) - row_x0;
                        let x2 = bounds.origin.x + line.unwrapped_layout.x_for_index(b) - row_x0;
                        if x2 > x1 {
                            window.paint_quad(fill(
                                Bounds::from_corners(point(x1, y), point(x2, y + line_height)),
                                self.selection_bg,
                            ));
                        }
                    } else if row_ix == wb.len()
                        && line_len == 0
                        && sel.start <= line_start
                        && sel.end > line_start
                    {
                        window.paint_quad(fill(
                            Bounds::from_corners(
                                point(bounds.origin.x, y),
                                point(bounds.origin.x + px(6.0), y + line_height),
                            ),
                            self.selection_bg,
                        ));
                    }
                    y += line_height;
                }
                line_start = line_start + line_len + 1;
            }
        }

        let _ = text_layout.paint_foreground(window, cx);

        {
            let hitbox = hitbox.clone();
            let layout = text_layout.clone();
            let inner = inner.clone();
            window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble
                    || ev.button != MouseButton::Left
                    || !hitbox.is_hovered(window)
                {
                    return;
                }
                let ix = match layout.index_for_position(ev.position) {
                    Ok(i) | Err(i) => i,
                };
                let focus = {
                    let mut st = inner.borrow_mut();
                    let ix = snap_char_boundary(&st.raw, ix);
                    if ev.click_count >= 3 {
                        st.anchor = Some(0);
                        st.head = Some(st.raw.len());
                        st.dragging = false;
                    } else if ev.click_count == 2 {
                        let r = word_bounds(&st.raw, ix);
                        st.anchor = Some(r.start);
                        st.head = Some(r.end);
                        st.dragging = false;
                    } else {
                        st.anchor = Some(ix);
                        st.head = Some(ix);
                        st.dragging = true;
                    }
                    st.focus.clone()
                };
                if let Some(f) = focus {
                    window.focus(&f, cx);
                }
                cx.stop_propagation();
                window.refresh();
            });
        }
        {
            let layout = text_layout.clone();
            let inner = inner.clone();
            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, _cx| {
                if phase != DispatchPhase::Bubble || !inner.borrow().dragging {
                    return;
                }
                let ix = match layout.index_for_position(ev.position) {
                    Ok(i) | Err(i) => i,
                };
                let mut st = inner.borrow_mut();
                let ix = snap_char_boundary(&st.raw, ix);
                if st.head != Some(ix) {
                    st.head = Some(ix);
                    window.refresh();
                }
            });
        }
        {
            let inner = inner.clone();
            window.on_mouse_event(move |ev: &MouseUpEvent, phase, window, _cx| {
                if phase != DispatchPhase::Bubble || ev.button != MouseButton::Left {
                    return;
                }
                let mut st = inner.borrow_mut();
                if st.dragging {
                    st.dragging = false;
                    window.refresh();
                }
            });
        }
        if let Some(focus) = focus {
            let inner = inner.clone();
            window.on_key_event(move |ev: &KeyDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble || !focus.is_focused(window) {
                    return;
                }
                let m = ev.keystroke.modifiers;
                if !(m.control || m.platform) || m.alt || m.shift {
                    return;
                }
                match ev.keystroke.key.as_str() {
                    "c" | "C" => {
                        let st = inner.borrow();
                        if let Some(r) = st.range() {
                            cx.write_to_clipboard(ClipboardItem::new_string(st.raw[r].to_string()));
                            cx.stop_propagation();
                        }
                    }
                    "a" | "A" => {
                        let mut st = inner.borrow_mut();
                        st.anchor = Some(0);
                        st.head = Some(st.raw.len());
                        cx.stop_propagation();
                        window.refresh();
                    }
                    _ => {}
                }
            });
        }
    }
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
    let body: AnyElement = if docs.is_empty() {
        let empty_text = empty.to_string();
        div()
            .id(SharedString::from(format!("{id}-empty")))
            .role(Role::Status)
            .aria_label(empty_text.clone())
            .text_size(px(13.0))
            .text_color(p.muted)
            .child(empty_text)
            .into_any_element()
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
                            .child({
                                let sub = model::card_sub(b, d);
                                div()
                                    .id(SharedString::from(format!("{id}-{i}-sub")))
                                    .role(Role::Note)
                                    .aria_label(sub.clone())
                                    .text_size(px(11.5))
                                    .text_color(p.muted)
                                    .child(sub)
                            })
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
        col.into_any_element()
    };
    kit::titled_card(id, &p, title.to_string(), count, body).into_any_element()
}
