//! Invoices and bills: what customers owe the company (money in) and what
//! it owes vendors (money out), each figure derived from the document's
//! ledger lines that stand (BS-arap-2), the list tied to the
//! receivables or payables account (BS-ledger-8); and one document's page, with
//! its lines and its timeline. Read only (D-28): the agent issues, pays
//! and voids them.

use crate::books::Books;
use crate::fmt;
use crate::nav::Route;
use chrono::NaiveDate;
use ledger_core::money::add_in_range;
use ledger_core::{DocRef, DocState, DocStatus, DocumentLine};
use rust_decimal::Decimal;

/// Which documents the list shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    /// Anything still owed (partly paid and overdue included).
    #[default]
    Open,
    Overdue,
    Paid,
    Void,
    All,
}

impl Filter {
    pub fn keeps(self, st: &DocState) -> bool {
        match self {
            Filter::Open => !st.outstanding.is_zero() && st.status != DocStatus::Void,
            Filter::Overdue => st.overdue_days > 0,
            Filter::Paid => st.status == DocStatus::Paid,
            Filter::Void => st.status == DocStatus::Void,
            Filter::All => true,
        }
    }
}

/// One document as the list shows it.
pub struct Item {
    pub doc: DocRef,
    pub name: String,
    pub party: String,
    pub date: NaiveDate,
    pub due: NaiveDate,
    pub terms: Option<ledger_core::Terms>,
    pub state: Result<Option<DocState>, ledger_core::LedgerError>,
}

impl Filter {
    /// Every filter, with its label, in the order the page offers them.
    pub const ALL: [(Filter, &'static str); 5] = [
        (Filter::Open, "Open"),
        (Filter::Overdue, "Overdue"),
        (Filter::Paid, "Paid"),
        (Filter::Void, "Void"),
        (Filter::All, "All"),
    ];
}

/// The tiles' figures: what the open documents owe now, whatever the
/// filter, and how much of it is overdue.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Totals {
    pub owed: Decimal,
    pub late: Decimal,
    pub late_n: usize,
    pub open_n: usize,
    /// A document's figures can't be computed.
    pub unknown: bool,
}

/// The tiles' figures of `all`.
pub fn totals(all: &[Item]) -> Totals {
    let mut t = Totals::default();
    for it in all {
        match &it.state {
            Ok(Some(st)) if Filter::Open.keeps(st) => {
                t.owed = add_in_range(t.owed, st.outstanding);
                t.open_n += 1;
                if st.overdue_days > 0 {
                    t.late = add_in_range(t.late, st.outstanding);
                    t.late_n += 1;
                }
            }
            Ok(_) => {}
            Err(_) => t.unknown = true,
        }
    }
    t
}

/// The documents `filter` keeps, soonest due first (one whose figures
/// can't be computed is always shown).
pub fn visible(all: &[Item], filter: Filter) -> Vec<&Item> {
    let mut rows: Vec<&Item> = all
        .iter()
        .filter(|it| match &it.state {
            Ok(Some(s)) => filter.keeps(s),
            Ok(None) => filter == Filter::All,
            Err(_) => true,
        })
        .collect();
    rows.sort_by_key(|it| (it.due, it.date, it.name.clone()));
    rows
}

/// A bill's early-payment discount: the last day for it, whether it can
/// still be taken, and whether that day is within three days; and whether
/// the bill falls due within a week (warning colors).
pub fn bill_flags(it: &Item, today: NaiveDate) -> (Option<NaiveDate>, bool, bool, bool) {
    let discount_by = it.terms.as_ref().and_then(|t| t.discount_by(it.date));
    let open = discount_by.is_some_and(|d| d >= today);
    let soon = open && discount_by.is_some_and(|d| d <= today + chrono::Days::new(3));
    let due_soon = matches!(&it.state, Ok(Some(s))
            if !s.outstanding.is_zero() && s.status != DocStatus::Void)
        && it.due <= today + chrono::Days::new(7);
    (discount_by, open, soon, due_soon)
}

/// What a line of a document's timeline is, for people: "Payment",
/// "Voided", "Payment (reversed later)".
pub fn timeline_what(
    l: &ledger_core::Ledger,
    t: &ledger_core::DocLine,
    today: NaiveDate,
) -> String {
    let what = match (t.movement, t.reversal) {
        (ledger_core::Movement::Origin, false) => "Issued",
        (ledger_core::Movement::Origin, true) => "Voided",
        (ledger_core::Movement::Payment, false) => "Payment",
        (ledger_core::Movement::Payment, true) => "Payment reversed",
        (ledger_core::Movement::Discount, _) => "Discount",
        (ledger_core::Movement::WriteOff, _) => "Written off",
        (ledger_core::Movement::Adopted, _) => "Adopted",
        (ledger_core::Movement::RoleMove, _) => "Moved with its account",
    };
    // A payment later reversed reads as such.
    if !t.reversal && !l.stands_on(t.entry, today) {
        format!("{what} (reversed later)")
    } else {
        what.to_string()
    }
}

/// A document's heading facts: its name, its party, its dates, the entry
/// that recorded it and its lines; None when the books don't have it.
#[allow(clippy::type_complexity)]
pub fn head(
    l: &ledger_core::Ledger,
    doc: DocRef,
) -> Option<(String, String, NaiveDate, NaiveDate, u64, Vec<DocumentLine>)> {
    match doc {
        DocRef::Invoice(id) => l.get_invoice(id).map(|d| {
            (
                invoice_name(d),
                l.get_customer(d.customer_id)
                    .map(|c| c.name.clone())
                    .unwrap_or_default(),
                d.date,
                d.due_date,
                d.entry_id,
                d.lines.clone(),
            )
        }),
        DocRef::Bill(id) => l.get_bill(id).map(|d| {
            (
                format!("Bill {id}"),
                l.get_vendor(d.vendor_id)
                    .map(|v| v.name.clone())
                    .unwrap_or_default(),
                d.date,
                d.due_date,
                d.entry_id,
                d.lines.clone(),
            )
        }),
    }
}

/// What an invoice is called: its number, else "Invoice {id}" (a document
/// made before numbers has none, A-2).
fn invoice_name(d: &ledger_core::Invoice) -> String {
    d.number
        .clone()
        .unwrap_or_else(|| format!("Invoice {}", d.id))
}

/// A document's facts beyond its figures, as label and value, in the
/// order the page shows them (plan P4b S4.5): an invoice's number, terms,
/// bill-to (the snapshot at issue), ship-to, the customer's PO and memo; a
/// bill's vendor number, received day, terms and memo. Only what the
/// document has.
pub fn details(l: &ledger_core::Ledger, doc: DocRef) -> Vec<(&'static str, String)> {
    let one_line = |s: &str| {
        s.lines()
            .map(str::trim)
            .filter(|x| !x.is_empty())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut out: Vec<(&'static str, String)> = Vec::new();
    match doc {
        DocRef::Invoice(id) => {
            let Some(inv) = l.get_invoice(id) else {
                return out;
            };
            if let Some(n) = &inv.number {
                out.push(("Number", n.clone()));
            }
            if let Some(t) = &inv.terms {
                out.push(("Terms", t.describe()));
            }
            if let Some(b) = &inv.bill_to {
                let mut parts = vec![b.name.clone()];
                for x in [&b.contact, &b.address, &b.phone, &b.email]
                    .into_iter()
                    .flatten()
                {
                    let x = one_line(x);
                    if !x.is_empty() {
                        parts.push(x);
                    }
                }
                out.push(("Bill to", parts.join(", ")));
                if let Some(ship) = &b.shipping_address {
                    out.push(("Ship to", one_line(ship)));
                }
            }
            if let Some(r) = &inv.customer_ref {
                out.push(("PO", r.clone()));
            }
            if let Some(m) = &inv.memo {
                out.push(("Memo", m.clone()));
            }
        }
        DocRef::Bill(id) => {
            let Some(b) = l.get_bill(id) else {
                return out;
            };
            if let Some(n) = &b.vendor_ref {
                out.push(("Vendor's number", n.clone()));
            }
            if let Some(d) = b.received_on {
                out.push(("Received", fmt::date(d)));
            }
            if let Some(t) = &b.terms {
                out.push(("Terms", t.describe()));
            }
            if let Some(m) = &b.memo {
                out.push(("Memo", m.clone()));
            }
        }
    }
    out
}

/// The copy of invoice `id` that was issued, when one is filed: found
/// through its link to the invoice (a PDF described "Issued invoice"),
/// never by guessing at names. The earliest, should there be several.
pub fn issued_copy(b: &Books, id: ledger_core::InvoiceId) -> Option<&ledger_store::Attachment> {
    b.documents_for(&[ledger_store::Subject::Invoice(id)])
        .into_iter()
        .find(|a| {
            a.mime_type == "application/pdf" && a.description.as_deref() == Some("Issued invoice")
        })
}

/// Every invoice (or bill) in the books, read as of today (one dated
/// ahead, as of its own date: Books::doc_today).
pub fn items(b: &Books, bills: bool) -> Vec<Item> {
    let l = &b.ledger;
    if bills {
        l.bills()
            .into_iter()
            .map(|d| Item {
                doc: DocRef::Bill(d.id),
                name: format!("Bill {}", d.id),
                party: l
                    .get_vendor(d.vendor_id)
                    .map(|v| v.name.clone())
                    .unwrap_or_default(),
                date: d.date,
                due: d.due_date,
                terms: d.terms.clone(),
                state: b.doc_today(DocRef::Bill(d.id)),
            })
            .collect()
    } else {
        l.invoices()
            .into_iter()
            .map(|d| Item {
                doc: DocRef::Invoice(d.id),
                name: invoice_name(d),
                party: l
                    .get_customer(d.customer_id)
                    .map(|c| c.name.clone())
                    .unwrap_or_default(),
                date: d.date,
                due: d.due_date,
                terms: d.terms.clone(),
                state: b.doc_today(DocRef::Invoice(d.id)),
            })
            .collect()
    }
}

/// The overview's figure for invoices (or bills): what the open ones
/// still owe, how many are overdue, and how many fall due within a week;
/// None when the books have none.
pub fn summary(b: &Books, bills: bool) -> Option<(Decimal, usize, usize)> {
    let all = items(b, bills);
    if all.is_empty() {
        return None;
    }
    let week = b.today + chrono::Duration::days(7);
    let (mut owed, mut late, mut soon) = (Decimal::ZERO, 0, 0);
    for it in &all {
        if let Ok(Some(st)) = &it.state
            && Filter::Open.keeps(st)
        {
            owed = add_in_range(owed, st.outstanding);
            if st.overdue_days > 0 {
                late += 1;
            } else if it.due <= week {
                soon += 1;
            }
        }
    }
    Some((owed, late, soon))
}

pub fn route_of(doc: DocRef) -> Route {
    match doc {
        DocRef::Invoice(id) => Route::Invoice(id),
        DocRef::Bill(id) => Route::Bill(id),
    }
}

/// A status for people: "12 days late" while overdue, else its label;
/// "Dated ahead" for one dated after today.
pub fn status_text(st: &DocState, date: NaiveDate, today: NaiveDate) -> String {
    if date > today {
        "Dated ahead".into()
    } else if st.overdue_days > 0 {
        format!(
            "{} late",
            fmt::count(st.overdue_days as usize, "day", "days")
        )
    } else {
        st.status.label().into()
    }
}

/// The tie-out of receivables (or payables) as of today: its value, a
/// line under it, and whether it agrees.
pub fn tie_out(b: &Books, bills: bool) -> (String, String, bool) {
    let role = if bills { "payables" } else { "receivables" };
    match b.ledger.control_check(b.today) {
        Err(e) => ("Can't compute".into(), e.to_string(), false),
        Ok(checks) => {
            let mine: Vec<_> = checks.iter().filter(|c| c.role == role).collect();
            if mine.is_empty() {
                return ("Agrees".into(), "No account holds them yet".into(), true);
            }
            let names: Vec<String> = mine.iter().map(|c| b.account_label(c.account)).collect();
            let loose: usize = mine.iter().fold(0_usize, |n, c| n + c.unattached.len());
            let odd: usize = mine.iter().fold(0_usize, |n, c| n + c.attention.len());
            let off = mine.iter().any(|c| !c.difference.is_zero());
            if off {
                ("Differs".into(), "An engine error: report it".into(), false)
            } else if loose > 0 || odd > 0 {
                let mut why = Vec::new();
                if loose > 0 {
                    why.push(fmt::count(
                        loose,
                        "line no document's",
                        "lines no document's",
                    ));
                }
                if odd > 0 {
                    why.push(fmt::count(
                        odd,
                        "document to look at",
                        "documents to look at",
                    ));
                }
                ("Look at".into(), why.join(", "), false)
            } else {
                ("Agrees".into(), format!("with {}", names.join(", ")), true)
            }
        }
    }
}

/// Invoice `id` as of `today`, re-created from the books (the same data
/// the server prints), typeset as a PDF. Writes nothing to the books.
pub fn invoice_pdf(b: &Books, id: ledger_core::InvoiceId) -> Result<Vec<u8>, String> {
    ledger_package::invoice_document(&b.ledger, &b.settings.company, id, b.today)
        .and_then(|doc| ledger_import::invoice_pdf::invoice_pdf(&doc).map_err(|e| e.to_string()))
}
