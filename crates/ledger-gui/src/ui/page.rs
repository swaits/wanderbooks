//! The page contract of the GPUI viewer: what every page gets
//! ([`PageCx`]), where its state lives ([`PageState`]), and the one match
//! from a route to its page ([`render`]).
//!
//! To port a page: add `ui/<page>.rs` with
//! `pub fn render(pc: &PageCx<'_>, cx: &mut Context<WbApp>) -> AnyElement`,
//! give it a field in [`PageState`] if it keeps state (read it from
//! `pc.state`, change it in a `cx.listener` closure
//! through `this.tab_mut()`), and replace its routes' arm in [`render`].
//! Links go through `this.go(route, cx)` (history, Back and Forward come
//! with it). Draw with ui/kit.rs.

use super::app::WbApp;
use super::theme::Palette;
use super::{
    accounts, assets, capital, cash, company, connect, documents, invoices, journal, overview,
    parties, profit, projects, reconciliation, reports, transactions,
};
use crate::books::Books;
use crate::nav::Route;
use gpui::{AnyElement, Context};
use std::sync::Arc;

/// What a page is drawn from.
pub struct PageCx<'a> {
    /// The front tab's books.
    pub books: &'a Arc<Books>,
    pub p: Palette,
    /// The page's content width (the window less the sidebar and margins).
    pub width: f32,
    /// A phone-width page (content under 560 px).
    pub narrow: bool,
    /// The route being drawn.
    pub route: &'a Route,
    /// The front tab's pages' state, to draw from (change it in a
    /// listener, through `this.tab_mut()`: never read the root view's
    /// entity while it draws).
    pub state: &'a PageState,
    /// What is known of the company's assistants (ui/connect.rs).
    pub status: &'a crate::connections::Status,
    /// Who does what the person asks (connect, revoke, allow).
    pub owner: Option<&'a Arc<dyn crate::owner::Owner>>,
    /// The company's books id, when its folder is in a data root.
    pub book: Option<&'a str>,
    /// Whether the front company's in-app assistant is running and ready for prompts.
    pub dock_active: bool,
    /// The company is a practice company (crate::practice INVARIANT 1).
    pub practice: bool,
}

impl PageCx<'_> {
    /// The same unabridged name and short name that identify the tab.
    pub(super) fn book_label(&self) -> String {
        crate::company::book_label(self.books.company_name(), self.book)
    }
}

/// Every page's state, one per tab.
#[derive(Default)]
pub struct PageState {
    pub overview: overview::State,
    /// The report range the reports page opens with: the Overview's month
    /// bars set it to that month (egui: PageState.reports.range).
    pub report_range: crate::pages::reports::Range,
    /// The reports' split, comparison, menus, custom dates and exports.
    pub reports: reports::State,
    /// The dates an account's register opens on: a report's drill-down
    /// sets them (egui: PageState.accounts.range).
    pub account_range: crate::pages::accounts::RegisterRange,
    /// The chart's and the register's toggles, copies and copy menu.
    pub accounts: accounts::State,
    /// The party page's capital card.
    pub capital: capital::State,
    /// The Connect page's memory (ui/connect.rs).
    pub connect: connect::State,
    /// The party directory's filters and search, and the party page's
    /// copies.
    pub parties: parties::State,
    /// The projects list's status filter and a project's snapshot span.
    pub projects: crate::pages::projects::State,
    /// The Transactions page's search, filter, paging and copy menu (its
    /// account filter is `accounts.find_account`).
    pub transactions: transactions::State,
    /// The Journal's search, step toggle and paging.
    pub journal: journal::State,
    /// The documents list's filters and search, and a document's "Save
    /// a copy" outcome.
    pub documents: documents::State,
    /// The Company page's copy state.
    pub company: company::State,
    /// This tab's renders of receipts and documents.
    pub receipts: super::receipts::Receipts,
    /// The invoices list's filter and the PDF saves (ui/invoices.rs).
    pub invoices: invoices::State,
    /// The asset register's date, its copy menus (ui/assets.rs).
    pub assets: assets::State,
}

/// Each route has a native page. Keep this match exhaustive.
pub fn render(pc: &PageCx<'_>, cx: &mut Context<WbApp>) -> AnyElement {
    match pc.route {
        Route::Overview => overview::render(pc, cx),
        Route::Reports(k) => reports::render(pc, *k, cx),
        Route::Cash => cash::render(pc, cx),
        Route::Profit => profit::render(pc, cx),
        Route::Accounts => accounts::render_chart(pc, cx),
        Route::Account(id) => accounts::render_account(pc, *id, cx),
        Route::Reconciliation(id) => reconciliation::render(pc, *id, cx),
        Route::Connect => connect::render(pc, cx),
        Route::Parties => parties::render_list(pc, cx),
        Route::Party(id) => parties::render_party(pc, *id, cx),
        Route::Projects => projects::render_list(pc, cx),
        Route::Project(id) => projects::render_project(pc, *id, cx),
        Route::Transactions => transactions::render(pc, None, cx),
        Route::Entry(id) => transactions::render(pc, Some(*id), cx),
        Route::Journal => journal::render(pc, None, cx),
        Route::JournalEvent(seq) => journal::render(pc, Some(*seq), cx),
        Route::Documents => documents::render(pc, None, cx),
        Route::Document(id) => documents::render(pc, Some(*id), cx),
        Route::Assets => assets::render_register(pc, cx),
        Route::Asset(id) => assets::render_asset(pc, *id, cx),
        Route::Receivables => invoices::render_list(pc, false, cx),
        Route::Payables => invoices::render_list(pc, true, cx),
        Route::Invoice(id) => invoices::render_doc(pc, ledger_core::DocRef::Invoice(*id), cx),
        Route::Bill(id) => invoices::render_doc(pc, ledger_core::DocRef::Bill(*id), cx),
        Route::Company => company::render(pc, cx),
    }
}

/// A route’s title for the top bar.
pub fn title(r: &Route, b: Option<&Books>) -> String {
    use Route as R;
    match r {
        R::Reports(k) => k.title().to_string(),
        R::Entry(id) => format!("Entry #{id}"),
        R::Account(a) => b.map_or_else(|| "Account".into(), |b| b.account_label(*a)),
        R::Asset(a) => b.map_or_else(|| "Asset".into(), |b| b.asset_label(*a)),
        R::Party(id) => b.map_or_else(|| "Party".into(), |b| b.party_label(*id)),
        R::Project(id) => b.map_or_else(|| "Project".into(), |b| b.project_label(*id)),
        R::Reconciliation(id) => format!("Reconciliation #{id}"),
        R::Invoice(id) => format!("Invoice #{id}"),
        R::Bill(id) => format!("Bill #{id}"),
        R::Document(id) => format!("Document #{id}"),
        R::JournalEvent(seq) => format!("Journal line {seq}"),
        R::Receivables => "Invoices".into(),
        R::Payables => "Bills".into(),
        R::Connect => "Connect an assistant".into(),
        other => other.section().title().to_string(),
    }
}
