//! What the GPUI viewer keeps of each company between runs, and how often
//! the preferences are written. The keys and their words are the egui
//! viewer's (crate::app INVARIANT 4; crate::company `write_kept`), in the
//! same file (ui/lifecycle.rs): either viewer reads what the other kept.
//!
//! ```text
//! GOAL: a company comes back as it was left, and only that company: its
//!       page, its report's period, columns and comparison, and its name
//!       before its books load.
//! SOURCE: WB-app-2 (docs/spec/claims/); crate::app INVARIANT 4 and
//!         crate::company INVARIANT 5 (the egui viewer's rules).
//! INVARIANTS:
//!   1. Kept under the data root and the books' id (crate::app
//!      `company_key`): another root's company of the same id is another.
//!   2. Kept state is of the books whose identity it names: books loaded
//!      with another identity start on Overview with the default report,
//!      under their own name.
//!   3. Books that do not load, and values not understood, lose nothing:
//!      what was kept is written back, what can't be read is left alone.
//!   4. Written every SAVE_EVERY (eframe's auto-save interval), as well as
//!      at the closes.
//! ```

use super::app::WbApp;
use super::lifecycle::Kept;
use super::page::PageState;
use crate::books::Books;
use crate::company::{identity_of, read_kept, write_kept};
use crate::nav::{Nav, Route};
use gpui::{Context, Pixels, Size, px, size};
use std::path::Path;
use std::time::Duration;

/// How often what is kept is written: eframe's `auto_save_interval`.
pub const SAVE_EVERY: Duration = Duration::from_secs(30);

/// Kept window size for GPUI (separate from eframe's `"window"` key so
/// neither renderer clobbers the other's format).
pub const GPUI_WINDOW_KEY: &str = "gpui_window";

/// Restore the last windowed size from `kept`, falling back to eframe's
/// `"window"` entry (`inner_size_points:Some((x:...,y:...))`) read-only.
pub fn restored_window_size(kept: &Kept) -> Option<Size<Pixels>> {
    if let Some(raw) = kept.get(GPUI_WINDOW_KEY)
        && let Some(sz) = parse_size_pair(&raw)
    {
        return Some(sz);
    }
    if let Some(raw) = kept.get("window")
        && let Some(sz) = parse_eframe_window_size(&raw)
    {
        return Some(sz);
    }
    None
}

/// Keep `size` under [`GPUI_WINDOW_KEY`], leaving eframe's `"window"` alone.
pub fn keep_window_size(sz: Size<Pixels>, kept: &mut Kept) {
    let w = f32::from(sz.width).round();
    let h = f32::from(sz.height).round();
    if valid_window_dim(w) && valid_window_dim(h) {
        kept.set(GPUI_WINDOW_KEY, format!("{w:.0}x{h:.0}"));
    }
}

fn valid_window_dim(v: f32) -> bool {
    v.is_finite() && v <= 16384.0
}

fn checked_window_size(w: f32, h: f32) -> Option<Size<Pixels>> {
    (valid_window_dim(w) && valid_window_dim(h) && w >= 360.0 && h >= 400.0)
        .then(|| size(px(w), px(h)))
}

fn parse_size_pair(raw: &str) -> Option<Size<Pixels>> {
    let (w, h) = raw.split_once(['x', ','])?;
    let w = w.trim().parse::<f32>().ok()?;
    let h = h.trim().parse::<f32>().ok()?;
    checked_window_size(w, h)
}

fn parse_eframe_window_size(raw: &str) -> Option<Size<Pixels>> {
    let marker = "inner_size_points:Some((";
    let start = raw.find(marker)? + marker.len();
    let end = raw[start..].find("))")?;
    let inner = &raw[start..start + end];
    let mut x = None;
    let mut y = None;
    for part in inner.split(',') {
        let part = part.trim();
        if let Some(v) = part.strip_prefix("x:") {
            x = v.trim().parse::<f32>().ok();
        } else if let Some(v) = part.strip_prefix("y:") {
            y = v.trim().parse::<f32>().ok();
        }
    }
    checked_window_size(x?, y?)
}

/// What a tab keeps of its company.
#[derive(Default)]
pub struct Company {
    /// `company.<scope>.`, taken when the tab opens: the folder may move or
    /// go while it is open.
    prefix: String,
    /// In a data root: only such a company's name is kept.
    pub(super) in_root: bool,
    /// The books' identity, as kept until they load, then as loaded.
    identity: Option<String>,
    /// The company's name as last known.
    name: Option<String>,
}

impl Company {
    fn at(data_dir: &Path) -> Company {
        Company {
            prefix: crate::app::company_key(data_dir, ""),
            in_root: ledger_store::root::root_of_book_dir(data_dir).is_some(),
            identity: None,
            name: None,
        }
    }

    /// The company of books already loaded (tests, screenshots).
    pub fn of_books(books: &Books) -> Company {
        Company {
            identity: identity_of(books),
            name: Some(books.company_name().to_string()),
            ..Company::at(&books.data_dir)
        }
    }

    /// The company in `data_dir`, its tab's `nav` and `pages` set to what
    /// was kept.
    pub fn restore(data_dir: &Path, kept: &Kept, nav: &mut Nav, pages: &mut PageState) -> Company {
        let mut company = Company::at(data_dir);
        let get = |thing: &str| kept.get(&format!("{}{thing}", company.prefix));
        let was = read_kept(&get);
        let name = company.in_root.then(|| get("name")).flatten();
        if let Some(page) = was.page {
            *nav = Nav::new(page);
        }
        pages.report_range = was.range.unwrap_or(pages.report_range);
        pages.reports.columns = was.columns.unwrap_or(pages.reports.columns);
        pages.reports.compare = was.compare.unwrap_or(pages.reports.compare);
        company.identity = was.identity;
        company.name = name;
        company
    }

    /// The books loaded (INVARIANT 2). Whether they are another company's.
    pub fn loaded(&mut self, books: &Books, nav: &mut Nav, pages: &mut PageState) -> bool {
        let mut changed = false;
        if let Some(now) = identity_of(books) {
            if self.identity.as_ref().is_some_and(|was| *was != now) {
                changed = true;
                *nav = Nav::new(Route::Overview);
                pages.reports = Default::default();
                pages.report_range = Default::default();
            }
            self.identity = Some(now);
        }
        self.name = Some(books.company_name().to_string());
        changed
    }

    /// The name last known.
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// Remember a known company name before its books finish loading.
    pub fn set_fallback_name(&mut self, name: String) {
        if self.name.is_none() {
            self.name = Some(name);
        }
    }

    /// Put the company's state into `kept`, as it is now.
    pub fn keep(&self, nav: &Nav, pages: &PageState, kept: &mut Kept) {
        let mut set = |thing: &str, v: String| kept.set(&format!("{}{thing}", self.prefix), v);
        write_kept(
            &nav.current,
            pages.report_range,
            pages.reports.columns,
            pages.reports.compare,
            self.identity.as_deref(),
            &mut set,
        );
        if self.in_root
            && let Some(name) = &self.name
        {
            set("name", name.clone());
        }
    }
}

/// Write what is kept every [`SAVE_EVERY`] while the window lives
/// (INVARIANT 4).
pub fn autosave(cx: &mut Context<WbApp>) -> gpui::Task<()> {
    let timer = cx.background_executor().clone();
    cx.spawn(async move |this, cx| {
        loop {
            timer.timer(SAVE_EVERY).await;
            if this.update(cx, |app, cx| app.save(cx)).is_err() {
                break;
            }
        }
    })
}
