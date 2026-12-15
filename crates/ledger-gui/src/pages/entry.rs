//! One entry, completely: what it is, every line, the receipt itself, and
//! every journal event that touched it.

use crate::books::{Books, EntryInfo};
use crate::fmt;
use ledger_core::Side;
use ledger_core::arap::DocumentLine;
use ledger_core::kernel::Amount;
use ledger_core::money::sub_in_range;
use ledger_store::Attachment;
use rust_decimal::Decimal;

/// The invoice or bill an entry records: its name and due date, and its
/// lines.
/// When an entry was recorded (its first event) and posted (its
/// entry.posted event, or in one step by whatever created it: a
/// schedule, a close, a bill), as timestamps.
pub fn recorded_and_posted(b: &Books, e: &EntryInfo) -> (Option<String>, Option<String>) {
    let created = e.events.first().map(|&i| fmt::timestamp(&b.journal[i].ts));
    let posted = e
        .events
        .iter()
        .find(|&&i| b.journal[i].line_type == "entry.posted")
        .or_else(|| e.events.first())
        .map(|&i| fmt::timestamp(&b.journal[i].ts));
    (created, posted)
}

/// An entry's debit and credit totals, through the kernel's exact sum.
/// None: past exact arithmetic (a draft line an earlier version
/// journaled, of any size: BS-entry-4).
pub fn line_totals(entry: &ledger_core::JournalEntry) -> (Option<Decimal>, Option<Decimal>) {
    let (mut dr, mut cr) = (Some(Decimal::ZERO), Some(Decimal::ZERO));
    for line in entry.lines() {
        let t = match line.side {
            Side::Debit => &mut dr,
            Side::Credit => &mut cr,
        };
        *t = t.and_then(|t| Amount::checked_add(t, line.amount.amount));
    }
    (dr, cr)
}

/// The receipts and documents of an entry: filed on it, linked to it, or
/// linked to the invoice, bill, or payroll run it records; a withdrawn
/// receipt filed on it stays.
pub fn attachments_of(b: &Books, entry: ledger_core::EntryId) -> Vec<&Attachment> {
    let subjects = b.entry_subjects(entry);
    b.attachments
        .iter()
        .filter(|a| {
            a.entry_id == Some(entry)
                || (a.withdrawn_at.is_none()
                    && b.links_of(a.id).iter().any(|s| subjects.contains(s)))
        })
        .collect()
}

/// What else an attachment of `entry` is linked to.
pub fn linked_elsewhere(
    b: &Books,
    a: &Attachment,
    entry: ledger_core::EntryId,
) -> Vec<ledger_store::Subject> {
    b.links_of(a.id)
        .iter()
        .copied()
        .filter(|s| *s != ledger_store::Subject::Entry(entry))
        .collect()
}

/// The section title over an entry's attachments.
pub fn attachments_title(n: usize) -> &'static str {
    if n == 1 {
        "Receipt"
    } else {
        "Receipts and documents"
    }
}

/// What the attachments section says when there are none.
pub fn no_attachments_text(b: &Books, e: &EntryInfo) -> String {
    if e.missing_receipt {
        format!("None attached, and {}.", b.receipt_rule())
    } else {
        "None attached.".to_string()
    }
}

/// An attachment's facts line: category, size, when filed.
pub fn attachment_facts(a: &Attachment) -> String {
    format!(
        "{} · {} · filed {}",
        fmt::label(&a.category),
        fmt::bytes(a.size_bytes),
        fmt::timestamp(&a.created_at)
    )
}

/// The project names by class id, for line tags.
pub fn class_names(b: &Books) -> std::collections::HashMap<u32, String> {
    b.ledger
        .list_classes()
        .into_iter()
        .map(|c| (c.id, c.name.clone()))
        .collect()
}

pub struct DocumentOf<'a> {
    /// "Invoice 3, due Oct 1, 2026".
    pub title: String,
    /// Its lines, as journaled.
    pub lines: &'a [DocumentLine],
}

/// The invoice or bill whose entry is `entry`, if it records one.
pub fn document_of(b: &Books, entry: ledger_core::EntryId) -> Option<DocumentOf<'_>> {
    let due = |what: &str, id: u64, due: chrono::NaiveDate| {
        format!("{what} {id}, due {}", fmt::date(due))
    };
    b.ledger
        .invoices()
        .into_iter()
        .find(|i| i.entry_id == entry)
        .map(|i| DocumentOf {
            title: due("Invoice", i.id, i.due_date),
            lines: &i.lines,
        })
        .or_else(|| {
            b.ledger
                .bills()
                .into_iter()
                .find(|x| x.entry_id == entry)
                .map(|x| DocumentOf {
                    title: due("Bill", x.id, x.due_date),
                    lines: &x.lines,
                })
        })
}

/// A party's part of an entry in words (BS-partner-3): which way it
/// went and how much ("paid $64.00", "received $740.00, in kind"), what of
/// it is still owed, the share it came from when the entry names several
/// ("(50%)", "(derived)"), and a reversal said as one ("paid $1,480.00
/// (reversal of #12)"), so a property contribution and its reversal never
/// read alike. A part that moved nothing with the party (a bill, a close)
/// says so. Empty for a sole party whose part doesn't resolve.
pub fn share_text(
    s: &crate::books::EntryParty,
    several: bool,
    reversal_of: Option<ledger_core::EntryId>,
) -> String {
    use ledger_core::shares::Direction;
    let how = if several {
        match s.share {
            ledger_core::Share::Amount(_) => None,
            ledger_core::Share::Percent(p) => Some(format!("{}%", p.normalize())),
            ledger_core::Share::Derived => Some("derived".to_string()),
        }
    } else {
        None
    };
    let mut t = match (s.resolved, s.direction) {
        (Some(v), Some(d)) => {
            let amount = fmt::dollars(v.abs());
            let mut t = match d {
                Direction::Paid => format!("paid {amount}"),
                Direction::Received => format!("received {amount}"),
                Direction::Neither => format!("{amount}, no money moved"),
            };
            let cash = s.cash.unwrap_or_default();
            let in_kind = s.in_kind.unwrap_or_default();
            if !in_kind.is_zero() {
                if in_kind == v {
                    t.push_str(", in kind");
                } else {
                    t.push_str(&format!(", {} in kind", fmt::dollars(in_kind.abs())));
                }
            }
            let owed = sub_in_range(sub_in_range(v, cash), in_kind);
            if d != Direction::Neither && !owed.is_zero() {
                t.push_str(&format!(", {} still owed", fmt::dollars(owed.abs())));
            }
            t
        }
        _ if several => match s.share {
            ledger_core::Share::Amount(a) => fmt::dollars(a),
            _ => String::new(),
        },
        _ => String::new(),
    };
    let mut notes: Vec<String> = how.into_iter().collect();
    if s.resolved.is_some()
        && let Some(o) = reversal_of
    {
        notes.push(format!("reversal of #{o}"));
    }
    if !notes.is_empty() {
        if t.is_empty() {
            t = notes.join(", ");
        } else {
            t.push_str(&format!(" ({})", notes.join(", ")));
        }
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{Build, d, old_books};

    /// An entry's totals: equal when its debits equal its credits, unequal
    /// when they don't, none for a side past exact arithmetic (a draft an
    /// earlier version journaled).
    #[test]
    fn an_entrys_totals_say_whether_it_balances() {
        let mut b = Build::new("entry-totals");
        let (cash, capital) = (b.cash, b.capital);
        let posted = b.post(d(2026, 1, 2), cash, capital, 100_000);
        let (_dir, books) = b.books();
        let totals = |books: &Books, id| line_totals(books.ledger.get_entry(id).unwrap());
        let c = |c: i64| Some(Decimal::new(c, 2));
        assert_eq!(totals(&books, posted), (c(100_000), c(100_000)));
        let mut b = Build::new("entry-unbalanced");
        let (cash, rent) = (b.cash, b.rent);
        let usd = |c: i64| ledger_core::Money::new(Decimal::new(c, 2), ledger_core::Currency::USD);
        let draft = b.s.create_entry(d(2026, 3, 1), "half").unwrap();
        b.s.add_line(draft, rent, Side::Debit, usd(1_000)).unwrap();
        b.s.add_line(draft, cash, Side::Credit, usd(500)).unwrap();
        let (_dir, books) = b.books();
        assert_eq!(totals(&books, draft), (c(1_000), c(500)));
        // Its debits past exact arithmetic, its credits $1.00.
        let (_dir, books) = old_books("x_draft_max_lines");
        assert_eq!(totals(&books, 1), (None, c(100)));
    }
}
