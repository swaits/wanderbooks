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

/// One line of an entry's "Reimbursement" section.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReimbursementNote {
    pub text: String,
    /// The first line of a row (what was paid, or to whom).
    pub head: bool,
    /// Needs a person's review (warning colour).
    pub warn: bool,
    /// The entry the line is about, to open.
    pub to: Option<ledger_core::EntryId>,
}

/// A payer that isn't known, in words (never guessed): who the books
/// leave open.
fn unsettled_payer(p: &ledger_core::PayerResolution) -> String {
    use ledger_core::PayerResolution;
    match p {
        PayerResolution::Ambiguous { candidates } => format!(
            "Payer unclear ({})",
            candidates
                .iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>()
                .join("; ")
        ),
        _ => "Payer not recorded".to_string(),
    }
}

fn account_text(code: &str, name: &str) -> String {
    format!("{code} {name}")
}

/// What the reimbursement report says about an entry, in words, for its
/// page: what a member paid, what was repaid and what is still owed, and
/// the payment(s) that covered it; or, for a payment, whom it repaid and
/// which expenses. Amounts are the report's, exactly; a legacy link
/// (amount never recorded) stays unknown; a payer is never guessed.
/// Read from the report built with the picture: nothing is computed here.
pub fn reimbursement_notes(b: &Books, id: ledger_core::EntryId) -> Vec<ReimbursementNote> {
    use ledger_core::{PayerResolution, ReimbursementStatus};
    let note = |text: String, head: bool, warn: bool, to| ReimbursementNote {
        text,
        head,
        warn,
        to,
    };
    let mut out = Vec::new();
    let report = match &b.reimbursements.report {
        Ok(report) => report,
        Err(why) => {
            if !b.ledger.entry_settles(id).is_empty() {
                out.push(note(
                    format!("Reimbursement figures can't be computed: {why}"),
                    true,
                    true,
                    None,
                ));
            }
            return out;
        }
    };
    for r in b.reimbursements.expenses_of(id) {
        let account = account_text(&r.account_code, &r.account_name);
        let head = match &r.payer {
            PayerResolution::Known { .. } if r.review_reason.is_some() => format!(
                "Unconfirmed credit · {} · {account}",
                fmt::dollars(r.expense_amount)
            ),
            PayerResolution::Known { name, .. } => {
                format!("{name} paid {} · {account}", fmt::dollars(r.expense_amount))
            }
            p => format!(
                "{} · {} · {account}",
                unsettled_payer(p),
                fmt::dollars(r.expense_amount)
            ),
        };
        out.push(note(
            head,
            true,
            r.review_reason.is_some() || r.status == ReimbursementStatus::Overpaid,
            None,
        ));
        if r.paid.is_none() && !r.known_paid.is_zero() {
            out.push(note(
                format!(
                    "At least {} allocated · remaining amount unknown",
                    fmt::dollars(r.known_paid)
                ),
                false,
                true,
                None,
            ));
        }
        let unmatched = report.accounts.iter().find(|a| {
            a.account_id == r.account_id
                && a.unallocated_payments > Decimal::ZERO
                && r.open.is_some_and(|o| o > Decimal::ZERO)
        });
        let status = match (r.status, r.paid, r.open, r.excess) {
            (_, Some(p), Some(o), _) if unmatched.is_some() => Some(format!(
                "{} matched · {} open before matching other payments",
                fmt::dollars(p),
                fmt::dollars(o)
            )),
            (ReimbursementStatus::LegacyLinked, ..) => Some(
                "Linked to a payment, but how much it covered was never recorded: \
                 paid and still owed are unknown"
                    .to_string(),
            ),
            (ReimbursementStatus::Unpaid, _, Some(o), _) => Some(format!(
                "Not reimbursed yet · {} still owed",
                fmt::dollars(o)
            )),
            (ReimbursementStatus::Partial, Some(p), Some(o), _) => Some(format!(
                "{} reimbursed · {} still owed",
                fmt::dollars(p),
                fmt::dollars(o)
            )),
            (ReimbursementStatus::Paid, Some(p), ..) => {
                Some(format!("Fully reimbursed · {}", fmt::dollars(p)))
            }
            (ReimbursementStatus::Overpaid, Some(p), _, Some(x)) => Some(format!(
                "Possible overpayment: {} reimbursed, {} more than the expense",
                fmt::dollars(p),
                fmt::dollars(x)
            )),
            _ => None,
        };
        if let Some(t) = status {
            out.push(note(
                t,
                false,
                r.status == ReimbursementStatus::Overpaid,
                None,
            ));
        }
        if let Some(a) = unmatched {
            out.push(note(format!(
                "{} unmatched on this account · {} account balance. Check payments before paying again.",
                fmt::dollars(a.unallocated_payments),fmt::dollars(a.ledger_balance)
            ),false,true,None));
        }
        if let Some(reason) = &r.review_reason {
            out.push(note(format!("Needs review · {reason}"), false, true, None));
        }
        for p in &r.payments {
            let amount = p
                .amount
                .map_or_else(|| "amount not recorded".to_string(), fmt::dollars);
            out.push(note(
                format!(
                    "Payment #{} {} · {} · {amount}",
                    p.payment_id,
                    p.description,
                    fmt::date(p.date)
                ),
                false,
                false,
                Some(p.payment_id),
            ));
        }
    }
    for r in b.reimbursements.payments_of(id) {
        let known = matches!(r.payer, PayerResolution::Known { .. });
        let head = match &r.payer {
            _ if r.allocations.is_empty() && !r.legacy => format!(
                "Payment on {} · {}",
                account_text(&r.account_code, &r.account_name),
                fmt::dollars(r.capacity)
            ),
            PayerResolution::Known { name, .. } => format!(
                "Payment to {name} · {} · {}",
                fmt::dollars(r.capacity),
                account_text(&r.account_code, &r.account_name)
            ),
            p => format!(
                "Payment · {} · {} · {}",
                unsettled_payer(p).to_lowercase(),
                fmt::dollars(r.capacity),
                account_text(&r.account_code, &r.account_name)
            ),
        };
        out.push(note(head, true, !known, None));
        let desc = |e: ledger_core::EntryId| {
            b.entry(e)
                .map(|x| format!("#{e} {}", x.description))
                .unwrap_or_else(|| format!("#{e}"))
        };
        for e in &r.legacy_expense_ids {
            out.push(note(
                format!(
                    "Linked to {}; how much it covered was never recorded",
                    desc(*e)
                ),
                false,
                false,
                Some(*e),
            ));
        }
        for a in &r.allocations {
            out.push(note(
                format!(
                    "{} of {}{}",
                    fmt::dollars(a.amount),
                    desc(a.expense_id),
                    if a.expense_stands {
                        ""
                    } else {
                        " (that expense no longer stands)"
                    }
                ),
                false,
                !a.expense_stands,
                Some(a.expense_id),
            ));
        }
        match r.unallocated {
            Some(u) if u > rust_decimal::Decimal::ZERO => out.push(note(
                format!("{} not yet assigned to an expense", fmt::dollars(u)),
                false,
                false,
                None,
            )),
            Some(u) if u < rust_decimal::Decimal::ZERO => out.push(note(
                format!("{} assigned beyond this payment", fmt::dollars(u.abs())),
                false,
                true,
                None,
            )),
            _ => {}
        }
        if !known {
            out.push(note(
                "Needs review: who was repaid isn't settled".into(),
                false,
                true,
                None,
            ));
        }
    }
    out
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
