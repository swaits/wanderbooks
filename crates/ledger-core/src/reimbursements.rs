//! Exact reimbursement accounting over `entry.settles` (WB-ledger-15).
//!
//! ```text
//! GOAL: track exact member-paid expense reimbursements with explicit
//!       (payment, expense, owner liability account, amount) allocations,
//!       derive paid/open/excess/status as of any date respecting reversals,
//!       and preserve legacy ID-only links as unknown paid amounts without
//!       ever inventing a full payment or guessing a payer.
//! SOURCE: WB-ledger-15; BS-ledger-5; BS-ledger-6; BS-entry-3; BS-entry-4;
//!         BS-ledger-1; BS-partner-3.
//! INVARIANTS:
//!   1. All money arithmetic uses proven `crate::kernel` / `crate::money`
//!      operations: exact or `TooLargeToCompute`, never rounded or clamped.
//!   2. Explicit allocations require posted standing originals on `as_of`,
//!      the same owner liability account (expense net credit > 0, payment
//!      net debit > 0), positive exact minor units, no duplicate
//!      (expense, account) per payment, no payment capacity or expense
//!      over-allocation, no conflicting known payer, no cross-payment
//!      mixing with standing legacy ID-only links, and no stale link
//!      replacement.
//!   3. For every non-legacy standing expense row, paid + open == expense_amount
//!      (exact conservation, no clamping when a reinstated payment creates
//!      excess). Legacy ID-only rows report unknown paid/open (None).
//!   4. Payer resolution reads only existing party/creditor accounting
//!      (`Party::creditor_of` and `entry_parties` with `Role::Member`),
//!      never guessing in ambiguity or parsing account names.
//!   5. Allocations are metadata (`record` step): they never alter balances.
//! ```

use std::collections::{BTreeMap, BTreeSet, HashSet};

use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::money::{add_exact, neg, on_side, sub_exact, sum_exact_of};
use crate::{
    AccountId, AccountType, Currency, EntryId, EntryStatus, JournalEntry, Ledger, LedgerError,
    Money, PartyId, Role, Side,
};

/// One explicit reimbursement allocation linking a payment entry to a
/// member-paid expense entry on a specific owner liability account.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ReimbursementAllocation {
    /// The posted original expense entry being reimbursed.
    pub expense_id: EntryId,
    /// The owner liability account linking the expense and payment.
    pub account_id: AccountId,
    /// Exact positive amount allocated in base currency minor units.
    pub amount: Decimal,
}

/// Internal per-payment settlement state on [`Ledger`].
///
/// Storing legacy ID-only links and explicit allocations in one record makes
/// it impossible for a payment to hold both or leave stale links behind on
/// replacement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EntrySettlement {
    /// Distinct expense entry IDs settled by this payment (in order).
    /// Always derived from `allocations` when `allocations.is_some()`.
    pub(crate) ids: Vec<EntryId>,
    /// `None` for legacy ID-only links; `Some(allocs)` for explicit allocations.
    pub(crate) allocations: Option<Vec<ReimbursementAllocation>>,
}

impl EntrySettlement {
    pub(crate) fn legacy(ids: Vec<EntryId>) -> Self {
        Self {
            ids,
            allocations: None,
        }
    }

    pub(crate) fn explicit(allocations: Vec<ReimbursementAllocation>) -> Self {
        let mut ids = Vec::new();
        for a in &allocations {
            if !ids.contains(&a.expense_id) {
                ids.push(a.expense_id);
            }
        }
        Self {
            ids,
            allocations: Some(allocations),
        }
    }

    pub(crate) fn is_legacy(&self) -> bool {
        self.allocations.is_none() && !self.ids.is_empty()
    }
}

/// Guard options preventing accidental stale link replacement when updating
/// a payment's reimbursement allocations.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AllocationReplaceOptions {
    /// When `Some`, the payment's current explicit allocations must match this
    /// exact set (ignoring order), and it must not hold legacy ID-only links,
    /// or the update is refused as stale.
    pub expected_allocations: Option<Vec<ReimbursementAllocation>>,
    /// Explicitly allow dropping or altering existing standing allocations
    /// without supplying `expected_allocations`.
    pub replace: bool,
}

/// One candidate party when payer resolution is ambiguous.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PayerCandidate {
    /// Party id.
    pub party_id: PartyId,
    /// Party label (display name, else name).
    pub name: String,
}

/// Who paid an expense (or received a reimbursement), derived solely from
/// existing party/creditor accounting (`creditor_of` + `entry_parties`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum PayerResolution {
    /// Unambiguously identified member party.
    Known {
        /// Party id.
        party_id: PartyId,
        /// Party label.
        name: String,
    },
    /// Multiple candidates or conflicting party/creditor records; never guessed.
    Ambiguous {
        /// Candidate member parties.
        candidates: Vec<PayerCandidate>,
    },
    /// No party/creditor accounting identifies the payer; never guessed from names.
    Unknown,
}

impl PayerResolution {
    /// Known party id, if unambiguous.
    pub fn known_party_id(&self) -> Option<PartyId> {
        match self {
            PayerResolution::Known { party_id, .. } => Some(*party_id),
            _ => None,
        }
    }

    /// Short status word (`"known"`, `"ambiguous"`, or `"unknown"`).
    pub fn status_str(&self) -> &'static str {
        match self {
            PayerResolution::Known { .. } => "known",
            PayerResolution::Ambiguous { .. } => "ambiguous",
            PayerResolution::Unknown => "unknown",
        }
    }

    /// Human-readable label for CSV/table output without guessing.
    pub fn display(&self) -> String {
        match self {
            PayerResolution::Known { name, .. } => name.clone(),
            PayerResolution::Ambiguous { candidates } => {
                let names: Vec<&str> = candidates.iter().map(|c| c.name.as_str()).collect();
                format!("ambiguous ({})", names.join("; "))
            }
            PayerResolution::Unknown => "unknown".to_string(),
        }
    }
}

/// Derived reimbursement status of a standing member-paid expense row as of a day.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReimbursementStatus {
    /// No standing explicit allocations and no standing legacy links.
    Unpaid,
    /// Positive explicit allocations strictly less than the expense net credit.
    Partial,
    /// Explicit allocations equal the expense net credit exactly.
    Paid,
    /// Standing explicit allocations exceed the expense net credit (e.g. a
    /// reversed payment was later reinstated).
    Overpaid,
    /// Linked by one or more standing legacy ID-only `entry.settles` links;
    /// paid amount is unknown and never invented.
    LegacyLinked,
}

impl ReimbursementStatus {
    /// Lowercase wire/CSV name.
    pub fn as_str(&self) -> &'static str {
        match self {
            ReimbursementStatus::Unpaid => "unpaid",
            ReimbursementStatus::Partial => "partial",
            ReimbursementStatus::Paid => "paid",
            ReimbursementStatus::Overpaid => "overpaid",
            ReimbursementStatus::LegacyLinked => "legacy_linked",
        }
    }
}

/// One standing payment linked to an expense in [`ReimbursementExpenseRow`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReimbursementExpensePayment {
    /// The standing payment entry id.
    pub payment_id: EntryId,
    /// The payment's posting date.
    pub date: NaiveDate,
    /// The payment's description.
    pub description: String,
    /// Exact allocated amount, or `None` when linked via legacy ID-only link.
    pub amount: Option<Decimal>,
    /// True for a legacy ID-only link (unknown paid amount).
    pub legacy: bool,
}

/// One standing member-paid expense row on an owner liability account as of `as_of`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReimbursementExpenseRow {
    /// The standing original expense entry id.
    pub expense_id: EntryId,
    /// Expense date.
    pub date: NaiveDate,
    /// Expense description.
    pub description: String,
    /// Owner liability account id.
    pub account_id: AccountId,
    /// Owner liability account code.
    pub account_code: String,
    /// Owner liability account name.
    pub account_name: String,
    /// Payer resolved strictly from party/creditor accounting.
    pub payer: PayerResolution,
    /// Exact net credit on `account_id` in this expense entry (> 0).
    pub expense_amount: Decimal,
    /// Exact standing paid amount, or `None` for legacy ID-only links.
    pub paid: Option<Decimal>,
    /// Exact `expense_amount - paid` (negative when overpaid, never clamped),
    /// or `None` for legacy ID-only links.
    pub open: Option<Decimal>,
    /// Exact excess `paid - expense_amount` when overpaid, `0` otherwise,
    /// or `None` for legacy ID-only links.
    pub excess: Option<Decimal>,
    /// Derived status as of `as_of`.
    pub status: ReimbursementStatus,
    /// Standing payments linked to this expense row.
    pub payments: Vec<ReimbursementExpensePayment>,
}

/// One allocation entry inside [`ReimbursementPaymentRow`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReimbursementPaymentAllocation {
    /// The expense entry named by this allocation.
    pub expense_id: EntryId,
    /// Exact amount allocated.
    pub amount: Decimal,
    /// Whether `expense_id` stands on `as_of` (false if reversed or future-dated).
    pub expense_stands: bool,
}

/// One standing payment entry on an owner liability account as of `as_of`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReimbursementPaymentRow {
    /// The standing original payment entry id.
    pub payment_id: EntryId,
    /// Payment date.
    pub date: NaiveDate,
    /// Payment description.
    pub description: String,
    /// Owner liability account id.
    pub account_id: AccountId,
    /// Owner liability account code.
    pub account_code: String,
    /// Owner liability account name.
    pub account_name: String,
    /// Recipient resolved strictly from party/creditor accounting.
    pub payer: PayerResolution,
    /// Exact net debit on `account_id` in this payment entry (> 0).
    pub capacity: Decimal,
    /// Sum of explicit allocations to standing expenses; `None` if legacy ID-only.
    pub allocated: Option<Decimal>,
    /// Exact `capacity - allocated` (never clamped); `None` if legacy ID-only.
    pub unallocated: Option<Decimal>,
    /// Sum of explicit allocations pointing to non-standing expenses on `as_of`.
    pub non_standing_allocated: Decimal,
    /// True when this payment carries a legacy ID-only `entry.settles` link.
    pub legacy: bool,
    /// Expense IDs named by a legacy ID-only link (empty for explicit allocations).
    pub legacy_expense_ids: Vec<EntryId>,
    /// Explicit allocations for this payment on `account_id`.
    pub allocations: Vec<ReimbursementPaymentAllocation>,
}

/// Summary totals for one owner liability account as of `as_of`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReimbursementAccountSummary {
    /// Owner liability account id.
    pub account_id: AccountId,
    /// Account code.
    pub account_code: String,
    /// Account name.
    pub account_name: String,
    /// Actual ledger balance of the account on `as_of` (unchanged by allocations).
    pub ledger_balance: Decimal,
    /// Total standing member-paid expense rows on this account.
    pub expense_count: usize,
    /// Count of `unpaid` expense rows.
    pub unpaid_count: usize,
    /// Count of `partial` expense rows.
    pub partial_count: usize,
    /// Count of `paid` expense rows.
    pub paid_count: usize,
    /// Count of `overpaid` expense rows.
    pub overpaid_count: usize,
    /// Count of `legacy_linked` expense rows (unknown paid amount).
    pub legacy_linked_count: usize,
    /// Exact sum of `expense_amount` across all standing expense rows.
    pub total_expenses: Decimal,
    /// Exact sum of `paid` across non-legacy rows.
    pub known_paid: Decimal,
    /// Exact sum of `open` across non-legacy rows (unclamped).
    pub known_open: Decimal,
    /// Exact sum of `excess` across overpaid rows.
    pub known_excess: Decimal,
    /// Exact sum of `expense_amount` across `legacy_linked` rows.
    pub unknown_legacy_expense_total: Decimal,
}

/// Complete reimbursement report as of `as_of`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReimbursementReport {
    /// Valuation / standing date.
    pub as_of: NaiveDate,
    /// Ledger base currency.
    pub currency: Currency,
    /// Per owner liability account summaries.
    pub accounts: Vec<ReimbursementAccountSummary>,
    /// Standing member-paid expense rows.
    pub expenses: Vec<ReimbursementExpenseRow>,
    /// Standing reimbursement payment rows.
    pub payments: Vec<ReimbursementPaymentRow>,
    /// Grand total of all standing expense amounts.
    pub total_expenses: Decimal,
    /// Grand total of known explicit paid amounts.
    pub known_paid: Decimal,
    /// Grand total of known unclamped open amounts.
    pub known_open: Decimal,
    /// Grand total of known excess amounts.
    pub known_excess: Decimal,
    /// Grand total of expense amounts linked only by legacy ID-only records.
    pub unknown_legacy_expense_total: Decimal,
}

/// Whether `account` is an owner liability account: a postable liability
/// (never AP or payroll withholding control) where either a `Role::Member`
/// party is a `creditor_of` it, or (when no creditor is configured on the
/// account) its name contains `"due to"` or `"owed to"`.
pub(crate) fn is_owner_liability_account(ledger: &Ledger, account: AccountId) -> bool {
    let Some(a) = ledger.chart().get(account) else {
        return false;
    };
    if a.account_type != AccountType::Liability || a.placeholder {
        return false;
    }
    if ledger.is_active_ap_or_payroll_withholding(account) {
        return false;
    }
    let creditors = ledger.creditors_of(account);
    if !creditors.is_empty() {
        return creditors.iter().any(|&pid| {
            ledger
                .get_party(pid)
                .is_some_and(|p| p.roles.contains(&Role::Member))
        });
    }
    let n = a.name.to_lowercase();
    n.contains("due to") || n.contains("owed to")
}

/// Exact net credit (`credits - debits`) on `account_id` in `entry`.
pub(crate) fn entry_net_credit(
    entry: &JournalEntry,
    account_id: AccountId,
) -> Result<Decimal, LedgerError> {
    sum_exact_of(
        entry.lines().iter().filter(|l| l.account == account_id),
        |l| on_side(Side::Credit, l.side, l.amount.amount),
        &format!("entry {} net credit on account {account_id}", entry.id()),
    )
}

/// Exact net debit (`debits - credits`) on `account_id` in `entry`.
pub(crate) fn entry_net_debit(
    entry: &JournalEntry,
    account_id: AccountId,
) -> Result<Decimal, LedgerError> {
    sum_exact_of(
        entry.lines().iter().filter(|l| l.account == account_id),
        |l| on_side(Side::Debit, l.side, l.amount.amount),
        &format!("entry {} net debit on account {account_id}", entry.id()),
    )
}

/// Resolve the member payer/recipient for `(entry_id, account_id)` strictly
/// from existing party/creditor accounting (`creditor_of` and `entry_parties`).
/// Never guesses when multiple candidates or conflicts exist, and never parses
/// account names.
pub fn resolve_payer(ledger: &Ledger, entry_id: EntryId, account_id: AccountId) -> PayerResolution {
    let candidate = |pid: PartyId| -> Option<PayerCandidate> {
        let p = ledger.get_party(pid)?;
        Some(PayerCandidate {
            party_id: pid,
            name: p.label().to_string(),
        })
    };

    let account_member_creditors: Vec<PartyId> = ledger
        .creditors_of(account_id)
        .into_iter()
        .filter(|&pid| {
            ledger
                .get_party(pid)
                .is_some_and(|p| p.roles.contains(&Role::Member))
        })
        .collect();

    let entry_members: Vec<PartyId> = ledger
        .entry_parties(entry_id)
        .iter()
        .map(|ps| ps.party)
        .filter(|&pid| {
            ledger
                .get_party(pid)
                .is_some_and(|p| p.roles.contains(&Role::Member))
        })
        .collect();

    if account_member_creditors.len() == 1 {
        let sole = account_member_creditors[0];
        // If the entry also explicitly tags a different member, do not guess.
        if entry_members.iter().any(|&m| m != sole) {
            let mut ids: BTreeSet<PartyId> = BTreeSet::new();
            ids.insert(sole);
            ids.extend(entry_members);
            return PayerResolution::Ambiguous {
                candidates: ids.into_iter().filter_map(candidate).collect(),
            };
        }
        return match candidate(sole) {
            Some(c) => PayerResolution::Known {
                party_id: c.party_id,
                name: c.name,
            },
            None => PayerResolution::Unknown,
        };
    }

    if account_member_creditors.len() > 1 {
        let matching: Vec<PartyId> = entry_members
            .iter()
            .copied()
            .filter(|m| account_member_creditors.contains(m))
            .collect();
        if matching.len() == 1 && entry_members.len() == 1 {
            return match candidate(matching[0]) {
                Some(c) => PayerResolution::Known {
                    party_id: c.party_id,
                    name: c.name,
                },
                None => PayerResolution::Unknown,
            };
        }
        let mut ids: BTreeSet<PartyId> = account_member_creditors.into_iter().collect();
        ids.extend(entry_members);
        return PayerResolution::Ambiguous {
            candidates: ids.into_iter().filter_map(candidate).collect(),
        };
    }

    // No member creditors configured on the account: check entry's member parties only.
    if entry_members.len() == 1 {
        return match candidate(entry_members[0]) {
            Some(c) => PayerResolution::Known {
                party_id: c.party_id,
                name: c.name,
            },
            None => PayerResolution::Unknown,
        };
    }
    if entry_members.len() > 1 {
        let ids: BTreeSet<PartyId> = entry_members.into_iter().collect();
        return PayerResolution::Ambiguous {
            candidates: ids.into_iter().filter_map(candidate).collect(),
        };
    }
    PayerResolution::Unknown
}

fn cash_account_set(ledger: &Ledger, cash_codes: &[String]) -> HashSet<AccountId> {
    let configured: HashSet<AccountId> = cash_codes
        .iter()
        .filter_map(|c| ledger.chart().find_by_code(c).map(|a| a.id))
        .collect();
    if !configured.is_empty() {
        return configured;
    }
    let from_settings: HashSet<AccountId> = ledger
        .settings()
        .cash_accounts()
        .iter()
        .filter_map(|c| ledger.chart().find_by_code(c).map(|a| a.id))
        .collect();
    if !from_settings.is_empty() {
        return from_settings;
    }
    crate::parties::money_accounts(ledger, &[], &[]).cash
}

fn has_non_cash_debit_in(entry: &JournalEntry, cash: &HashSet<AccountId>) -> bool {
    entry
        .lines()
        .iter()
        .any(|l| l.side == Side::Debit && !cash.contains(&l.account))
}

fn has_non_cash_debit_ledger(ledger: &Ledger, entry: &JournalEntry) -> bool {
    entry
        .lines()
        .iter()
        .any(|l| l.side == Side::Debit && !ledger.account_is_cash(l.account))
}

/// Validate a live explicit reimbursement allocation update before mutating state.
pub(crate) fn check_set_allocations(
    ledger: &Ledger,
    payment: EntryId,
    allocations: &[ReimbursementAllocation],
    as_of: NaiveDate,
    options: &AllocationReplaceOptions,
) -> Result<(), LedgerError> {
    let pay_entry = ledger
        .get_entry(payment)
        .ok_or(LedgerError::UnknownEntry(payment))?;

    // Guard against stale link replacement before doing anything else.
    check_replace_guard(ledger, payment, allocations, as_of, options)?;

    // Clearing to empty is permitted for any existing entry once the replace guard passes.
    if allocations.is_empty() {
        return Ok(());
    }

    if pay_entry.status() != EntryStatus::Posted {
        return Err(LedgerError::InvalidEvidence(format!(
            "payment entry {payment} is a draft; only posted entries can carry reimbursement allocations"
        )));
    }
    if pay_entry.reversal_of().is_some() {
        return Err(LedgerError::InvalidEvidence(format!(
            "payment entry {payment} is a reversal; allocate only on posted original payments"
        )));
    }
    if !ledger.stands_on(payment, as_of) {
        return Err(LedgerError::InvalidEvidence(format!(
            "payment entry {payment} does not stand as of {as_of}"
        )));
    }
    if ledger.closing_entry_ids().contains(&payment) {
        return Err(LedgerError::InvalidEvidence(format!(
            "entry {payment} is a closing entry and cannot allocate reimbursements"
        )));
    }

    let closings = ledger.closing_entry_ids();
    let mut seen_pairs: BTreeSet<(EntryId, AccountId)> = BTreeSet::new();
    let mut payment_by_account: BTreeMap<AccountId, Decimal> = BTreeMap::new();

    for a in allocations {
        if a.expense_id == payment {
            return Err(LedgerError::InvalidEvidence(
                "an entry doesn't settle itself".into(),
            ));
        }
        if a.amount <= Decimal::ZERO {
            return Err(LedgerError::InvalidEvidence(format!(
                "allocation amount {} for expense {} must be strictly positive",
                a.amount, a.expense_id
            )));
        }
        crate::ledger::check_minor_units(Money::new(a.amount, ledger.base_currency()))?;
        if a.amount > crate::kernel::MAX_LINE_AMOUNT {
            return Err(LedgerError::AmountOutOfRange);
        }
        if !seen_pairs.insert((a.expense_id, a.account_id)) {
            return Err(LedgerError::InvalidEvidence(format!(
                "expense {} on account {} is allocated twice by payment {}",
                a.expense_id, a.account_id, payment
            )));
        }
        let exp_entry = ledger
            .get_entry(a.expense_id)
            .ok_or(LedgerError::UnknownEntry(a.expense_id))?;
        if exp_entry.status() != EntryStatus::Posted {
            return Err(LedgerError::InvalidEvidence(format!(
                "expense entry {} is a draft; only posted entries can be reimbursed",
                a.expense_id
            )));
        }
        if exp_entry.reversal_of().is_some() {
            return Err(LedgerError::InvalidEvidence(format!(
                "expense entry {} is a reversal; allocate only to posted original expenses",
                a.expense_id
            )));
        }
        if !ledger.stands_on(a.expense_id, as_of) {
            return Err(LedgerError::InvalidEvidence(format!(
                "expense entry {} does not stand as of {as_of}",
                a.expense_id
            )));
        }
        if closings.contains(&a.expense_id) {
            return Err(LedgerError::InvalidEvidence(format!(
                "entry {} is a closing entry and cannot be reimbursed",
                a.expense_id
            )));
        }
        if ledger.chart().get(a.account_id).is_none() {
            return Err(LedgerError::UnknownAccount(a.account_id));
        }
        if !is_owner_liability_account(ledger, a.account_id) {
            let label = ledger
                .chart()
                .get(a.account_id)
                .map(|ac| format!("{} {}", ac.code, ac.name))
                .unwrap_or_else(|| format!("account {}", a.account_id));
            return Err(LedgerError::InvalidEvidence(format!(
                "account {label} is not an owner liability account"
            )));
        }
        if !has_non_cash_debit_ledger(ledger, exp_entry) {
            return Err(LedgerError::InvalidEvidence(format!(
                "entry {} has no non-cash debit line (cash loans are not member-paid expenses)",
                a.expense_id
            )));
        }
        let exp_credit = entry_net_credit(exp_entry, a.account_id)?;
        if exp_credit <= Decimal::ZERO {
            return Err(LedgerError::InvalidEvidence(format!(
                "expense entry {} has no positive net credit on owner liability account {} (net credit {exp_credit})",
                a.expense_id, a.account_id
            )));
        }
        let pay_debit = entry_net_debit(pay_entry, a.account_id)?;
        if pay_debit <= Decimal::ZERO {
            return Err(LedgerError::InvalidEvidence(format!(
                "payment entry {payment} has no positive net debit capacity on owner liability account {} (net debit {pay_debit})",
                a.account_id
            )));
        }

        // Known payers must agree when both sides resolve cleanly.
        let exp_payer = resolve_payer(ledger, a.expense_id, a.account_id);
        let pay_payer = resolve_payer(ledger, payment, a.account_id);
        if let (
            PayerResolution::Known {
                party_id: ep,
                name: ename,
            },
            PayerResolution::Known {
                party_id: pp,
                name: pname,
            },
        ) = (&exp_payer, &pay_payer)
            && ep != pp
        {
            return Err(LedgerError::InvalidEvidence(format!(
                "expense {} payer ({ename}) does not match payment {payment} recipient ({pname})",
                a.expense_id
            )));
        }

        // Accumulate payment capacity usage per account.
        let acc_used = payment_by_account
            .get(&a.account_id)
            .copied()
            .unwrap_or(Decimal::ZERO);
        let next_used = add_exact(
            acc_used,
            a.amount,
            &format!("payment {payment} allocations on account {}", a.account_id),
        )?;
        payment_by_account.insert(a.account_id, next_used);

        // Check cross-payment legacy links and expense over-allocation on as_of.
        let mut already_paid = Decimal::ZERO;
        for other in ledger.posted_entries() {
            if other.id() == payment || other.reversal_of().is_some() {
                continue;
            }
            if !ledger.stands_on(other.id(), as_of) {
                continue;
            }
            if ledger.entry_has_legacy_settles(other.id())
                && ledger.entry_settles(other.id()).contains(&a.expense_id)
            {
                return Err(LedgerError::InvalidEvidence(format!(
                    "expense {} is already settled by legacy ID-only payment {} (unknown amount); replace payment {}'s legacy link with explicit allocations first",
                    a.expense_id,
                    other.id(),
                    other.id()
                )));
            }
            if let Some(other_allocs) = ledger.entry_reimbursement_allocations(other.id()) {
                for oa in other_allocs {
                    if oa.expense_id == a.expense_id && oa.account_id == a.account_id {
                        already_paid = add_exact(
                            already_paid,
                            oa.amount,
                            &format!(
                                "expense {} allocations on account {}",
                                a.expense_id, a.account_id
                            ),
                        )?;
                    }
                }
            }
        }
        let proposed_total = add_exact(
            already_paid,
            a.amount,
            &format!(
                "expense {} allocations on account {}",
                a.expense_id, a.account_id
            ),
        )?;
        if proposed_total > exp_credit {
            let remaining = sub_exact(
                exp_credit,
                already_paid,
                &format!("expense {} remaining balance", a.expense_id),
            )?;
            return Err(LedgerError::InvalidEvidence(format!(
                "allocation of {} to expense {} on account {} exceeds open balance {} (expense {}, already allocated {})",
                a.amount, a.expense_id, a.account_id, remaining, exp_credit, already_paid
            )));
        }
    }

    // Verify total payment capacity per owner liability account.
    for (account_id, used) in payment_by_account {
        let capacity = entry_net_debit(pay_entry, account_id)?;
        if used > capacity {
            return Err(LedgerError::InvalidEvidence(format!(
                "payment {payment} allocates {used} on account {account_id}, exceeding payment capacity {capacity}"
            )));
        }
    }

    Ok(())
}

fn check_replace_guard(
    ledger: &Ledger,
    payment: EntryId,
    new_allocations: &[ReimbursementAllocation],
    as_of: NaiveDate,
    options: &AllocationReplaceOptions,
) -> Result<(), LedgerError> {
    let cur_allocs = ledger.entry_reimbursement_allocations(payment);
    let cur_legacy = ledger.entry_has_legacy_settles(payment);

    if let Some(expected) = &options.expected_allocations {
        if cur_legacy {
            return Err(LedgerError::InvalidEvidence(format!(
                "stale link replacement: payment {payment} currently has legacy ID-only links, not explicit allocations"
            )));
        }
        let mut actual_sorted: Vec<ReimbursementAllocation> =
            cur_allocs.map_or_else(Vec::new, |s| s.to_vec());
        let mut expected_sorted = expected.clone();
        actual_sorted.sort();
        expected_sorted.sort();
        if actual_sorted != expected_sorted {
            return Err(LedgerError::InvalidEvidence(format!(
                "stale link replacement: payment {payment}'s current allocations do not match expected_allocations"
            )));
        }
        return Ok(());
    }

    if options.replace {
        return Ok(());
    }

    // Without expected_allocations or replace=true, existing standing links
    // on this payment may not be silently dropped or altered.
    if let Some(existing) = cur_allocs {
        for old in existing {
            if !ledger.stands_on(old.expense_id, as_of) {
                continue;
            }
            if !new_allocations.contains(old) {
                return Err(LedgerError::InvalidEvidence(format!(
                    "stale link replacement: payment {payment} already allocates {} to standing expense {} on account {}; retain existing allocations, pass expected_allocations, or set replace=true",
                    old.amount, old.expense_id, old.account_id
                )));
            }
        }
    } else if cur_legacy {
        for &old_id in ledger.entry_settles(payment) {
            if !ledger.stands_on(old_id, as_of) {
                continue;
            }
            if !new_allocations.iter().any(|a| a.expense_id == old_id) {
                return Err(LedgerError::InvalidEvidence(format!(
                    "stale link replacement: payment {payment} already has a standing legacy link to expense {old_id}; include it or set replace=true"
                )));
            }
        }
    }
    Ok(())
}

/// Replay-safe shape validation for explicit allocations read from the journal
/// (BS-entry-4: never depends on wall-clock date or later reversals).
pub(crate) fn check_replay_allocations(
    ledger: &Ledger,
    payment: EntryId,
    allocations: &[ReimbursementAllocation],
) -> Result<(), LedgerError> {
    if ledger.get_entry(payment).is_none() {
        return Err(LedgerError::UnknownEntry(payment));
    }
    let mut seen_pairs: BTreeSet<(EntryId, AccountId)> = BTreeSet::new();
    for a in allocations {
        if a.expense_id == payment {
            return Err(LedgerError::InvalidEvidence(
                "an entry doesn't settle itself".into(),
            ));
        }
        if ledger.get_entry(a.expense_id).is_none() {
            return Err(LedgerError::UnknownEntry(a.expense_id));
        }
        if ledger.chart().get(a.account_id).is_none() {
            return Err(LedgerError::UnknownAccount(a.account_id));
        }
        if a.amount <= Decimal::ZERO {
            return Err(LedgerError::InvalidEvidence(format!(
                "replayed allocation amount {} for expense {} must be positive",
                a.amount, a.expense_id
            )));
        }
        if !seen_pairs.insert((a.expense_id, a.account_id)) {
            return Err(LedgerError::InvalidEvidence(format!(
                "expense {} on account {} is allocated twice by payment {}",
                a.expense_id, a.account_id, payment
            )));
        }
    }
    Ok(())
}

/// Build the full reimbursement report as of `as_of`.
pub fn reimbursements_report(
    ledger: &Ledger,
    as_of: NaiveDate,
    cash_codes: &[String],
) -> Result<ReimbursementReport, LedgerError> {
    let owner_accounts: Vec<AccountId> = ledger
        .chart()
        .all()
        .filter(|a| is_owner_liability_account(ledger, a.id))
        .map(|a| a.id)
        .collect();
    let owner_set: HashSet<AccountId> = owner_accounts.iter().copied().collect();
    let cash = cash_account_set(ledger, cash_codes);
    let closings = ledger.closing_entry_ids();

    // Index standing explicit allocations by (expense_id, account_id) and
    // standing legacy ID-only links by expense_id.
    let mut explicit_by_exp: BTreeMap<(EntryId, AccountId), Vec<ReimbursementExpensePayment>> =
        BTreeMap::new();
    let mut legacy_by_exp: BTreeMap<EntryId, Vec<ReimbursementExpensePayment>> = BTreeMap::new();

    for e in ledger.posted_entries() {
        if e.reversal_of().is_some()
            || closings.contains(&e.id())
            || !ledger.stands_on(e.id(), as_of)
        {
            continue;
        }
        if let Some(allocs) = ledger.entry_reimbursement_allocations(e.id()) {
            for a in allocs {
                explicit_by_exp
                    .entry((a.expense_id, a.account_id))
                    .or_default()
                    .push(ReimbursementExpensePayment {
                        payment_id: e.id(),
                        date: e.date(),
                        description: e.description().to_string(),
                        amount: Some(a.amount),
                        legacy: false,
                    });
            }
        } else if ledger.entry_has_legacy_settles(e.id()) {
            for &exp_id in ledger.entry_settles(e.id()) {
                legacy_by_exp
                    .entry(exp_id)
                    .or_default()
                    .push(ReimbursementExpensePayment {
                        payment_id: e.id(),
                        date: e.date(),
                        description: e.description().to_string(),
                        amount: None,
                        legacy: true,
                    });
            }
        }
    }

    // Build standing member-paid expense rows and standing payment rows.
    let mut expenses: Vec<ReimbursementExpenseRow> = Vec::new();
    let mut payments: Vec<ReimbursementPaymentRow> = Vec::new();

    for e in ledger.posted_entries() {
        if e.reversal_of().is_some()
            || closings.contains(&e.id())
            || !ledger.stands_on(e.id(), as_of)
        {
            continue;
        }
        let touched_owner_accounts: BTreeSet<AccountId> = e
            .lines()
            .iter()
            .map(|l| l.account)
            .filter(|a| owner_set.contains(a))
            .collect();
        if touched_owner_accounts.is_empty() {
            continue;
        }

        let is_non_cash = has_non_cash_debit_in(e, &cash);

        for account_id in touched_owner_accounts {
            let acct = ledger.chart().get(account_id).expect("account exists");
            let net_cr = entry_net_credit(e, account_id)?;
            if is_non_cash && net_cr > Decimal::ZERO {
                let mut linked_payments = Vec::new();
                let legacy_links = legacy_by_exp.get(&e.id());
                let explicit_links = explicit_by_exp.get(&(e.id(), account_id));

                if let Some(leg) = legacy_links {
                    linked_payments.extend(leg.iter().cloned());
                }
                if let Some(exp_l) = explicit_links {
                    linked_payments.extend(exp_l.iter().cloned());
                }
                linked_payments.sort_by_key(|p| (p.date, p.payment_id));

                let has_legacy = legacy_links.is_some_and(|v| !v.is_empty());
                let (paid, open, excess, status) = if has_legacy {
                    // Legacy ID-only link: NEVER invent a full payment.
                    (None, None, None, ReimbursementStatus::LegacyLinked)
                } else {
                    let sum_paid = sum_exact_of(
                        linked_payments.iter().filter_map(|p| p.amount),
                        |a| a,
                        &format!("expense {} paid total", e.id()),
                    )?;
                    let diff_open = sub_exact(
                        net_cr,
                        sum_paid,
                        &format!("expense {} open balance", e.id()),
                    )?;
                    let (excess_amt, st) = if sum_paid.is_zero() {
                        (Decimal::ZERO, ReimbursementStatus::Unpaid)
                    } else if sum_paid < net_cr {
                        (Decimal::ZERO, ReimbursementStatus::Partial)
                    } else if sum_paid == net_cr {
                        (Decimal::ZERO, ReimbursementStatus::Paid)
                    } else {
                        (neg(diff_open), ReimbursementStatus::Overpaid)
                    };
                    (Some(sum_paid), Some(diff_open), Some(excess_amt), st)
                };

                expenses.push(ReimbursementExpenseRow {
                    expense_id: e.id(),
                    date: e.date(),
                    description: e.description().to_string(),
                    account_id,
                    account_code: acct.code.clone(),
                    account_name: acct.name.clone(),
                    payer: resolve_payer(ledger, e.id(), account_id),
                    expense_amount: net_cr,
                    paid,
                    open,
                    excess,
                    status,
                    payments: linked_payments,
                });
            }

            let net_dr = entry_net_debit(e, account_id)?;
            if net_dr > Decimal::ZERO {
                let is_legacy = ledger.entry_has_legacy_settles(e.id());
                let legacy_expense_ids = if is_legacy {
                    ledger.entry_settles(e.id()).to_vec()
                } else {
                    Vec::new()
                };
                let mut alloc_rows = Vec::new();
                let mut standing_sum = Decimal::ZERO;
                let mut non_standing_sum = Decimal::ZERO;
                if let Some(allocs) = ledger.entry_reimbursement_allocations(e.id()) {
                    for a in allocs.iter().filter(|a| a.account_id == account_id) {
                        let stands = ledger.stands_on(a.expense_id, as_of);
                        if stands {
                            standing_sum = add_exact(
                                standing_sum,
                                a.amount,
                                &format!("payment {} standing allocations", e.id()),
                            )?;
                        } else {
                            non_standing_sum = add_exact(
                                non_standing_sum,
                                a.amount,
                                &format!("payment {} non-standing allocations", e.id()),
                            )?;
                        }
                        alloc_rows.push(ReimbursementPaymentAllocation {
                            expense_id: a.expense_id,
                            amount: a.amount,
                            expense_stands: stands,
                        });
                    }
                }
                let (allocated, unallocated) = if is_legacy {
                    (None, None)
                } else {
                    let unalloc = sub_exact(
                        net_dr,
                        standing_sum,
                        &format!("payment {} unallocated capacity", e.id()),
                    )?;
                    (Some(standing_sum), Some(unalloc))
                };
                payments.push(ReimbursementPaymentRow {
                    payment_id: e.id(),
                    date: e.date(),
                    description: e.description().to_string(),
                    account_id,
                    account_code: acct.code.clone(),
                    account_name: acct.name.clone(),
                    payer: resolve_payer(ledger, e.id(), account_id),
                    capacity: net_dr,
                    allocated,
                    unallocated,
                    non_standing_allocated: non_standing_sum,
                    legacy: is_legacy,
                    legacy_expense_ids,
                    allocations: alloc_rows,
                });
            }
        }
    }

    expenses.sort_by(|a, b| {
        (&a.account_code, a.date, a.expense_id).cmp(&(&b.account_code, b.date, b.expense_id))
    });
    payments.sort_by(|a, b| {
        (&a.account_code, a.date, a.payment_id).cmp(&(&b.account_code, b.date, b.payment_id))
    });

    // Build per-account summaries and grand totals.
    let mut accounts = Vec::new();
    let mut grand_expenses = Decimal::ZERO;
    let mut grand_paid = Decimal::ZERO;
    let mut grand_open = Decimal::ZERO;
    let mut grand_excess = Decimal::ZERO;
    let mut grand_legacy = Decimal::ZERO;

    let mut sorted_owner_accounts = owner_accounts;
    sorted_owner_accounts.sort_by(|a, b| {
        let ca = ledger
            .chart()
            .get(*a)
            .map(|x| x.code.as_str())
            .unwrap_or("");
        let cb = ledger
            .chart()
            .get(*b)
            .map(|x| x.code.as_str())
            .unwrap_or("");
        (ca, a).cmp(&(cb, b))
    });

    let mut balances: BTreeMap<AccountId, Decimal> = BTreeMap::new();
    for e in ledger.posted_entries() {
        if e.date() > as_of {
            continue;
        }
        for l in e.lines() {
            if !owner_set.contains(&l.account) {
                continue;
            }
            let cur = balances.get(&l.account).copied().unwrap_or(Decimal::ZERO);
            let delta = on_side(Side::Credit, l.side, l.amount.amount);
            let next = add_exact(cur, delta, &format!("account {} balance", l.account))?;
            balances.insert(l.account, next);
        }
    }

    for account_id in sorted_owner_accounts {
        let acct = ledger.chart().get(account_id).expect("account exists");
        let ledger_balance = balances.get(&account_id).copied().unwrap_or(Decimal::ZERO);
        let mut expense_count = 0usize;
        let mut unpaid_count = 0usize;
        let mut partial_count = 0usize;
        let mut paid_count = 0usize;
        let mut overpaid_count = 0usize;
        let mut legacy_linked_count = 0usize;
        let mut total_expenses = Decimal::ZERO;
        let mut known_paid = Decimal::ZERO;
        let mut known_open = Decimal::ZERO;
        let mut known_excess = Decimal::ZERO;
        let mut unknown_legacy = Decimal::ZERO;

        for row in expenses.iter().filter(|r| r.account_id == account_id) {
            expense_count += 1;
            total_expenses =
                add_exact(total_expenses, row.expense_amount, "account total expenses")?;
            match row.status {
                ReimbursementStatus::Unpaid => unpaid_count += 1,
                ReimbursementStatus::Partial => partial_count += 1,
                ReimbursementStatus::Paid => paid_count += 1,
                ReimbursementStatus::Overpaid => overpaid_count += 1,
                ReimbursementStatus::LegacyLinked => legacy_linked_count += 1,
            }
            if let (Some(p), Some(o), Some(x)) = (row.paid, row.open, row.excess) {
                known_paid = add_exact(known_paid, p, "account known paid")?;
                known_open = add_exact(known_open, o, "account known open")?;
                known_excess = add_exact(known_excess, x, "account known excess")?;
            } else {
                unknown_legacy = add_exact(
                    unknown_legacy,
                    row.expense_amount,
                    "account unknown legacy expense total",
                )?;
            }
        }

        let has_payments = payments.iter().any(|p| p.account_id == account_id);
        if expense_count == 0 && !has_payments && ledger_balance.is_zero() {
            continue;
        }

        grand_expenses = add_exact(grand_expenses, total_expenses, "grand total expenses")?;
        grand_paid = add_exact(grand_paid, known_paid, "grand known paid")?;
        grand_open = add_exact(grand_open, known_open, "grand known open")?;
        grand_excess = add_exact(grand_excess, known_excess, "grand known excess")?;
        grand_legacy = add_exact(
            grand_legacy,
            unknown_legacy,
            "grand unknown legacy expense total",
        )?;

        accounts.push(ReimbursementAccountSummary {
            account_id,
            account_code: acct.code.clone(),
            account_name: acct.name.clone(),
            ledger_balance,
            expense_count,
            unpaid_count,
            partial_count,
            paid_count,
            overpaid_count,
            legacy_linked_count,
            total_expenses,
            known_paid,
            known_open,
            known_excess,
            unknown_legacy_expense_total: unknown_legacy,
        });
    }

    Ok(ReimbursementReport {
        as_of,
        currency: ledger.base_currency(),
        accounts,
        expenses,
        payments,
        total_expenses: grand_expenses,
        known_paid: grand_paid,
        known_open: grand_open,
        known_excess: grand_excess,
        unknown_legacy_expense_total: grand_legacy,
    })
}

/// Standing member-paid expenses needing review on `as_of`: either unlinked
/// (`Unpaid`) or partially repaid (`Partial`), grouped by owner liability
/// account in ascending `EntryId` order.
pub fn unlinked_or_partial_member_expenses(
    ledger: &Ledger,
    as_of: NaiveDate,
    cash_codes: &[String],
) -> Result<BTreeMap<AccountId, Vec<EntryId>>, LedgerError> {
    let report = reimbursements_report(ledger, as_of, cash_codes)?;
    let mut grouped: BTreeMap<AccountId, BTreeSet<EntryId>> = BTreeMap::new();
    for row in report.expenses {
        if matches!(
            row.status,
            ReimbursementStatus::Unpaid | ReimbursementStatus::Partial
        ) {
            grouped
                .entry(row.account_id)
                .or_default()
                .insert(row.expense_id);
        }
    }
    Ok(grouped
        .into_iter()
        .map(|(acct, ids)| (acct, ids.into_iter().collect()))
        .collect())
}
