//! One reconciliation: the account and statement it agrees with, the
//! balance, every line it found cleared (each opening its entry), and the
//! lines on the account through that date it did not clear. Shared with
//! the account page and "Needs attention": the prompt that asks the agent
//! to reconcile an account, and where a reconciliation stands.

use crate::books::Books;
use chrono::NaiveDate;
use ledger_core::{AccountId, EntryId, Side};
use ledger_store::Reconciliation;
use rust_decimal::Decimal;

/// The agent prompt that reconciles an account through a date.
///
/// ```text
/// GOAL: one paste gets the agent to do the monthly reconciliation the
///       way the books require it (docs/parties-and-attachments.md,
///       Reconciliations: a statement recorded and attached, the
///       difference exactly zero).
/// INVARIANTS:
///   1. Starts "In wanderbooks,"; names the account's code and name, the
///      date (YYYY-MM-DD), books.record_statement, books.mark_cleared,
///      and books.reconcile.
///   2. Says where it last stood: reconciled through a date, or never.
/// ```
pub fn reconcile_prompt(b: &Books, account: AccountId, through: NaiveDate) -> String {
    ledger_package::reconcile_prompt(
        &b.account_label(account),
        b.reconciled_through(account),
        through,
    )
}

/// Where a reconciliation stands among its account's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standing {
    /// The account's newest reconciliation not voided.
    Current,
    /// A later reconciliation not voided supersedes it.
    Superseded,
    /// Voided, with the reason.
    Voided(String),
}

/// A reconciliation's [`Standing`].
pub fn standing(b: &Books, r: &Reconciliation) -> Standing {
    match &r.voided {
        Some(why) => Standing::Voided(why.clone()),
        None if b.reconciled_through(r.account_id) == Some(r.statement_date) => Standing::Current,
        None => Standing::Superseded,
    }
}

/// A line's amount in the account's normal direction (a debit raises an
/// asset, a credit raises a liability).
fn signed(b: &Books, account: AccountId, side: Side, amount: Decimal) -> Decimal {
    let normal = b
        .ledger
        .chart()
        .get(account)
        .map_or(Side::Debit, |a| a.account_type.normal_side());
    ledger_core::money::on_side(normal, side, amount)
}

/// Every posted line on the reconciliation's account dated on or before
/// its statement date, as (entry, line index, date, description, signed
/// amount, cleared by it), by date then entry.
pub fn lines(
    b: &Books,
    r: &Reconciliation,
) -> Vec<(EntryId, usize, NaiveDate, String, Decimal, bool)> {
    let mut out = Vec::new();
    for e in b.ledger.posted_entries() {
        if e.date() > r.statement_date {
            continue;
        }
        for (i, l) in e.lines().iter().enumerate() {
            if l.account == r.account_id {
                out.push((
                    e.id(),
                    i,
                    e.date(),
                    e.description().to_string(),
                    signed(b, r.account_id, l.side, l.amount.amount),
                    r.cleared.contains(&(e.id(), i)),
                ));
            }
        }
    }
    out.sort_by(|a, b| a.2.cmp(&b.2).then(a.0.cmp(&b.0)).then(a.1.cmp(&b.1)));
    out
}

/// The cleared lines' total, in the account's normal direction.
pub fn cleared_total(cleared: &[&Line]) -> Decimal {
    ledger_core::kernel::total_of(cleared.iter(), |l| l.4)
        .expect("figures drawn from the books are in range, so their sum is")
}

/// The journal events about reconciliation `id` (completed, voided).
pub fn history(b: &Books, id: u64) -> Vec<&ledger_store::JournalLine> {
    b.journal
        .iter()
        .filter(|l| {
            matches!(
                l.line_type.as_str(),
                "reconciliation.completed" | "reconciliation.voided"
            ) && l.payload.get("id").and_then(|v| v.as_u64()) == Some(id)
        })
        .collect()
}

pub type Line = (EntryId, usize, NaiveDate, String, Decimal, bool);
