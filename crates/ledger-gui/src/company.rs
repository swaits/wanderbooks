//! Neutral per-company identity, preference-serialization and integrity-check
//! helpers shared by the viewer and its tests.
//!
//! ```text
//! GOAL: identify each company's books stably across runs, serialize its
//!       remembered view state cleanly, and summarize integrity checks.
//! SOURCE: plan/p15-app-and-relay.md 3.2; D-78; WB-app-2.
//! INVARIANTS:
//!   1. What a company keeps for next time is filed under the data root
//!      and the books' id (`kept_scope_of`), with the books' identity (the
//!      SHA-256 of the journal's first line, which no other books share)
//!      once they load; a stored state whose identity is not the loaded
//!      books' is another set of books' and is discarded.
//!   2. Integrity checks report the journal chain, the SQLite projection
//!      against the journal, and every stored attachment hash.
//! ```

use crate::books::Books;
use crate::nav::{Route, Section};

/// Window widths below this get the icon rail instead of the sidebar.
pub const COMPACT_BELOW: f32 = 1000.0;

/// Display identity only. Keep the short name separate so a long company
/// name can shrink without hiding which book an action will affect.
pub(crate) fn book_names<'a>(company: &'a str, id: Option<&'a str>) -> (&'a str, Option<&'a str>) {
    let Some(id) = id else { return (company, None) };
    let name = company.trim();
    if name.is_empty() || name == ledger_core::settings::DEFAULT_NAME || name == id {
        (id, None)
    } else {
        (name, Some(id))
    }
}

pub(crate) fn book_label(company: &str, id: Option<&str>) -> String {
    match book_names(company, id) {
        (name, Some(id)) => format!("{name} · {id}"),
        (name, None) => name.to_owned(),
    }
}

/// A short, stable name for a place on disk: FNV-1a (64 bits) of its
/// canonical path's bytes, in twelve hex digits. Stable across runs and
/// versions (it is a key in a file); not a secret.
pub fn path_hash(path: &std::path::Path) -> String {
    let real = ledger_store::root::canonical(path).unwrap_or_else(|_| path.to_path_buf());
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in real.as_os_str().as_encoded_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{:012x}", h & 0xffff_ffff_ffff)
}

/// What a company's kept things are filed under: for books in a data
/// root, the root (a hash of its canonical path) and the books' id,
/// `<root hash>.<id>`; for books in a folder outside any root, that
/// folder (`dir.<hash of its canonical path>`). Two roots' companies of
/// one id are two companies.
pub fn kept_scope_of(data_dir: &std::path::Path) -> String {
    match (
        ledger_store::root::root_of_book_dir(data_dir),
        data_dir.file_name().and_then(|n| n.to_str()),
    ) {
        (Some(root), Some(id)) => format!("{}.{id}", path_hash(root)),
        _ => format!("dir.{}", path_hash(data_dir)),
    }
}

/// What identifies a set of books, from the books themselves: the SHA-256
/// of the journal's first line (its canonical bytes: the very value the
/// second line's `prev` repeats). Every set of books has its own first
/// line (its timestamp, its first event); books made again under an old
/// id, or restored over it from another set, do not share it. None until
/// the journal has a line.
pub fn identity_of(books: &Books) -> Option<String> {
    books
        .journal
        .first()
        .map(|l| ledger_store::journal::sha256_hex(l.to_canonical().as_bytes()))
}

/// What a person expects to come back to: the page and the report's period,
/// columns and comparison, and the books' identity. (A detail page comes
/// back as its list: the entry or the party may not be there any more.)
pub(crate) fn write_kept(
    page: &Route,
    range: crate::pages::reports::Range,
    columns: crate::pages::reports::Columns,
    compare: crate::pages::reports::Compare,
    identity: Option<&str>,
    set: &mut dyn FnMut(&str, String),
) {
    use crate::pages::reports::{Columns, Compare, Range};
    set("page", route_key(page));
    set(
        "range",
        match range {
            Range::ThisMonth => "this-month".to_string(),
            Range::LastMonth => "last-month".to_string(),
            Range::ThisQuarter => "this-quarter".to_string(),
            Range::YearToDate => "year-to-date".to_string(),
            Range::LastYear => "last-year".to_string(),
            Range::Last12Months => "last-12-months".to_string(),
            Range::AllTime => "all-time".to_string(),
            Range::Custom(s, e) => format!("custom:{s}..{e}"),
        },
    );
    set(
        "columns",
        match columns {
            Columns::Total => "total",
            Columns::Month => "month",
            Columns::Quarter => "quarter",
            Columns::Year => "year",
        }
        .to_string(),
    );
    set(
        "compare",
        match compare {
            Compare::None => "none",
            Compare::PriorPeriod => "prior-period",
            Compare::PriorYear => "prior-year",
        }
        .to_string(),
    );
    if let Some(identity) = identity {
        set("identity", identity.to_string());
    }
}

/// What `write_kept` wrote: each thing that is there and understood.
#[derive(Default)]
pub(crate) struct KeptView {
    pub(crate) page: Option<Route>,
    pub(crate) range: Option<crate::pages::reports::Range>,
    pub(crate) columns: Option<crate::pages::reports::Columns>,
    pub(crate) compare: Option<crate::pages::reports::Compare>,
    pub(crate) identity: Option<String>,
}

pub(crate) fn read_kept(get: &dyn Fn(&str) -> Option<String>) -> KeptView {
    use crate::pages::reports::{Columns, Compare, Range};
    let range = get("range").and_then(|v| match v.as_str() {
        "this-month" => Some(Range::ThisMonth),
        "last-month" => Some(Range::LastMonth),
        "this-quarter" => Some(Range::ThisQuarter),
        "year-to-date" => Some(Range::YearToDate),
        "last-year" => Some(Range::LastYear),
        "last-12-months" => Some(Range::Last12Months),
        "all-time" => Some(Range::AllTime),
        other => other.strip_prefix("custom:").and_then(|d| {
            let (s, e) = d.split_once("..")?;
            let (s, e) = (s.parse().ok()?, e.parse().ok()?);
            // A start after the end is never kept (BS-period-3).
            (s <= e).then_some(Range::Custom(s, e))
        }),
    });
    let columns = match get("columns").as_deref() {
        Some("total") => Some(Columns::Total),
        Some("month") => Some(Columns::Month),
        Some("quarter") => Some(Columns::Quarter),
        Some("year") => Some(Columns::Year),
        _ => None,
    };
    let compare = match get("compare").as_deref() {
        Some("none") => Some(Compare::None),
        Some("prior-period") => Some(Compare::PriorPeriod),
        Some("prior-year") => Some(Compare::PriorYear),
        _ => None,
    };
    KeptView {
        page: get("page").and_then(|k| route_from_key(&k)),
        range,
        columns,
        compare,
        identity: get("identity"),
    }
}

/// The page, as kept: a list page by name, a report by its kind; a page
/// of one thing (an entry, a party) by the list it is in.
fn route_key(r: &Route) -> String {
    match r {
        Route::Reports(k) => format!("reports:{}", report_key(*k)),
        other => section_key(other.section()).to_string(),
    }
}

fn route_from_key(key: &str) -> Option<Route> {
    if let Some(kind) = key.strip_prefix("reports:") {
        return crate::nav::ReportKind::ALL
            .into_iter()
            .find(|k| report_key(*k) == kind)
            .map(Route::Reports);
    }
    Section::ALL
        .into_iter()
        .find(|s| section_key(*s) == key)
        .map(Section::home)
}

fn section_key(s: Section) -> &'static str {
    match s {
        Section::Overview => "overview",
        Section::Cash => "cash",
        Section::Profit => "profit",
        Section::Transactions => "transactions",
        Section::Reports => "reports",
        Section::Accounts => "accounts",
        Section::Assets => "assets",
        Section::Parties => "parties",
        Section::Projects => "projects",
        Section::Invoices => "invoices",
        Section::Documents => "documents",
        Section::Company => "company",
        Section::Journal => "journal",
    }
}

fn report_key(k: crate::nav::ReportKind) -> &'static str {
    use crate::nav::ReportKind as K;
    match k {
        K::ProfitAndLoss => "profit-and-loss",
        K::BalanceSheet => "balance-sheet",
        K::CashFlow => "cash-flow",
        K::TrialBalance => "trial-balance",
        K::GeneralLedger => "general-ledger",
        K::MembersEquity => "members-equity",
        K::TaxSummary => "tax-summary",
        K::ArAging => "ar-aging",
        K::ApAging => "ap-aging",
        K::Vendor1099 => "vendor-1099",
        K::FixedAssetRegister => "fixed-asset-register",
    }
}

/// The integrity checks the sidebar shows: (ok, label, explanation).
pub(crate) fn checks(b: &Books) -> Vec<(bool, String, String)> {
    use ledger_store::DiskCheck;
    let mut out = vec![(
        true,
        "Journal chain verified".to_string(),
        format!(
            "Every journal event's hash chains to the one before it.\nHead: {}\nData: {}",
            b.head,
            b.data_dir.display()
        ),
    )];
    out.push(match &b.integrity.disk {
        DiskCheck::Matches => (
            true,
            "Database matches journal".to_string(),
            "The server's SQLite database matches a fresh projection of the journal, every table, row for row.".to_string(),
        ),
        DiskCheck::Behind { applied, journal } => (
            true,
            "Database catching up".to_string(),
            format!(
                "The database has applied {applied} of {journal} journal events; the server applies the rest right after writing them."
            ),
        ),
        DiskCheck::Ahead { .. } => (
            true,
            "Viewer catching up".to_string(),
            "The server has written journal events this view hasn't read yet; it reads them on its next refresh.".to_string(),
        ),
        DiskCheck::Missing => (
            true,
            "Read-only copy".to_string(),
            "No server database here: a copy of the books (a CPA's, say), or the server hasn't run yet. The journal and every file are verified either way.".to_string(),
        ),
        DiskCheck::Differs(why) => (
            false,
            "Database differs".to_string(),
            format!("{why}. The server rebuilds it from the journal (books.verify, or on its next start)."),
        ),
        DiskCheck::Unreadable(why) => (false, "Database unreadable".to_string(), why.clone()),
    });
    let bad = b.integrity.file_failures.len();
    out.push((
        bad == 0,
        if bad == 0 {
            format!("{} files verified", b.integrity.files_ok)
        } else {
            format!("{bad} files damaged")
        },
        "Every stored receipt and document re-hashed against its recorded SHA-256.".into(),
    ));
    out
}
