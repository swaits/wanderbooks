//! Where you are and how you got there: a browser-style history.

use ledger_core::{AccountId, AssetId, EntryId, PartyId};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReportKind {
    ProfitAndLoss,
    BalanceSheet,
    CashFlow,
    TrialBalance,
    GeneralLedger,
    MembersEquity,
    TaxSummary,
    ArAging,
    ApAging,
    Vendor1099,
    FixedAssetRegister,
}

impl ReportKind {
    pub const ALL: [ReportKind; 11] = [
        ReportKind::ProfitAndLoss,
        ReportKind::BalanceSheet,
        ReportKind::CashFlow,
        ReportKind::MembersEquity,
        ReportKind::TrialBalance,
        ReportKind::GeneralLedger,
        ReportKind::FixedAssetRegister,
        ReportKind::TaxSummary,
        ReportKind::Vendor1099,
        ReportKind::ArAging,
        ReportKind::ApAging,
    ];

    pub fn title(self) -> &'static str {
        match self {
            ReportKind::ProfitAndLoss => "Profit and loss",
            ReportKind::BalanceSheet => "Balance sheet",
            ReportKind::CashFlow => "Cash flow",
            ReportKind::TrialBalance => "Trial balance",
            ReportKind::GeneralLedger => "General ledger",
            ReportKind::MembersEquity => "Owners' equity",
            ReportKind::TaxSummary => "Tax summary",
            ReportKind::ArAging => "Receivables aging",
            ReportKind::ApAging => "Payables aging",
            ReportKind::Vendor1099 => "1099 worksheet",
            ReportKind::FixedAssetRegister => "Fixed asset register",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Route {
    Overview,
    Cash,
    Profit,
    Transactions,
    Entry(EntryId),
    Reports(ReportKind),
    Accounts,
    Account(AccountId),
    /// One reconciliation: its statement, balance, and the lines it
    /// cleared.
    Reconciliation(u64),
    /// The fixed asset register.
    Assets,
    /// One fixed asset.
    Asset(AssetId),
    /// The party directory.
    Parties,
    /// One party.
    Party(PartyId),
    /// The projects (classes with their facts).
    Projects,
    /// One project.
    Project(ledger_core::ClassId),
    /// Invoices: what customers owe the company (money in).
    Receivables,
    /// Bills: what the company owes vendors (money out).
    Payables,
    /// One invoice.
    Invoice(ledger_core::InvoiceId),
    /// One bill.
    Bill(ledger_core::BillId),
    Documents,
    Document(u64),
    Company,
    /// The company's assistants: who is connected, and how to connect one
    /// (connect.rs). Drawn by the company's view, which holds its state.
    Connect,
    Journal,
    JournalEvent(u64),
}

impl Route {
    /// The sidebar section this route belongs to.
    pub fn section(&self) -> Section {
        match self {
            Route::Overview => Section::Overview,
            Route::Cash => Section::Cash,
            Route::Profit => Section::Profit,
            Route::Transactions | Route::Entry(_) => Section::Transactions,
            Route::Reports(_) => Section::Reports,
            Route::Accounts | Route::Account(_) | Route::Reconciliation(_) => Section::Accounts,
            Route::Assets | Route::Asset(_) => Section::Assets,
            Route::Parties | Route::Party(_) => Section::Parties,
            Route::Projects | Route::Project(_) => Section::Projects,
            Route::Receivables | Route::Payables | Route::Invoice(_) | Route::Bill(_) => {
                Section::Invoices
            }
            Route::Documents | Route::Document(_) => Section::Documents,
            Route::Company | Route::Connect => Section::Company,
            Route::Journal | Route::JournalEvent(_) => Section::Journal,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Overview,
    Cash,
    Profit,
    Transactions,
    Reports,
    Accounts,
    Assets,
    Parties,
    Projects,
    Invoices,
    Documents,
    Company,
    Journal,
}

impl Section {
    pub const ALL: [Section; 13] = [
        Section::Overview,
        Section::Cash,
        Section::Profit,
        Section::Transactions,
        Section::Reports,
        Section::Accounts,
        Section::Assets,
        Section::Parties,
        Section::Projects,
        Section::Invoices,
        Section::Documents,
        Section::Company,
        Section::Journal,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Section::Overview => "Overview",
            Section::Cash => "Cash",
            Section::Profit => "Profit",
            Section::Transactions => "Transactions",
            Section::Reports => "Reports",
            Section::Accounts => "Accounts",
            Section::Assets => "Assets",
            Section::Parties => "Parties",
            Section::Projects => "Projects",
            Section::Invoices => "Invoices & Bills",
            Section::Documents => "Documents",
            Section::Company => "Company",
            Section::Journal => "Journal",
        }
    }

    pub fn icon(self) -> &'static str {
        use crate::icons as i;
        match self {
            Section::Overview => i::SQUARES_FOUR,
            Section::Cash => i::BANK,
            Section::Profit => i::TREND_UP,
            Section::Transactions => i::LIST_BULLETS,
            Section::Reports => i::FILE_TEXT,
            Section::Accounts => i::TREE_STRUCTURE,
            Section::Assets => i::PACKAGE,
            Section::Parties => i::ADDRESS_BOOK,
            Section::Projects => i::BRIEFCASE,
            Section::Invoices => i::RECEIPT,
            Section::Documents => i::FILES,
            Section::Company => i::BUILDINGS,
            Section::Journal => i::SCROLL,
        }
    }

    pub fn home(self) -> Route {
        match self {
            Section::Overview => Route::Overview,
            Section::Cash => Route::Cash,
            Section::Profit => Route::Profit,
            Section::Transactions => Route::Transactions,
            Section::Reports => Route::Reports(ReportKind::ProfitAndLoss),
            Section::Accounts => Route::Accounts,
            Section::Assets => Route::Assets,
            Section::Parties => Route::Parties,
            Section::Projects => Route::Projects,
            Section::Invoices => Route::Receivables,
            Section::Documents => Route::Documents,
            Section::Company => Route::Company,
            Section::Journal => Route::Journal,
        }
    }
}

/// ```text
/// GOAL: back and forward behave like a web browser's.
/// SOURCE: CONVENTION (browser session history: going somewhere new
///         drops the forward list).
/// INVARIANTS:
///   1. go(r) to a different route makes it current, pushes the old one
///      on back, and clears forward; go to the current route does nothing.
///   2. back() then forward() returns to the same route (and vice versa);
///      either does nothing when its list is empty.
///   3. can_back/can_forward say whether back/forward would move.
///   4. Each history entry remembers the vertical position at departure.
///      Two visits to the same page can have different positions.
/// ```
/// Back/forward history.
pub struct Nav {
    back: Vec<(Route, f32)>,
    forward: Vec<(Route, f32)>,
    pub current: Route,
}

impl Nav {
    pub fn new(start: Route) -> Self {
        Self {
            back: Vec::new(),
            forward: Vec::new(),
            current: start,
        }
    }

    pub fn go(&mut self, to: Route) {
        self.go_from(to, 0.);
    }

    pub(crate) fn go_from(&mut self, to: Route, y: f32) {
        if to != self.current {
            self.back
                .push((std::mem::replace(&mut self.current, to), y));
            self.forward.clear();
        }
    }

    pub fn can_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub fn can_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    pub fn back(&mut self) {
        self.back_from(0.);
    }

    pub(crate) fn back_from(&mut self, y: f32) -> f32 {
        let Some((r, at)) = self.back.pop() else {
            return y;
        };
        self.forward
            .push((std::mem::replace(&mut self.current, r), y));
        at
    }

    pub fn forward(&mut self) {
        self.forward_from(0.);
    }

    pub(crate) fn forward_from(&mut self, y: f32) -> f32 {
        let Some((r, at)) = self.forward.pop() else {
            return y;
        };
        self.back.push((std::mem::replace(&mut self.current, r), y));
        at
    }
}
