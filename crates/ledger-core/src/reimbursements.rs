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
//!      over-allocation on any recorded date, one matching member creditor,
//!      no new payment beside an unknown link, and no implicit removal
//!      of an existing allocation, nor of a legacy link on any account its
//!      payment and expense share. Old links can be confirmed one at a time.
//!   3. For every confirmed standing expense row, paid + open == expense_amount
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
    /// Recipients derived at the time of this event, including during replay.
    pub(crate) recipients: BTreeMap<AccountId, PartyId>,
}

impl EntrySettlement {
    pub(crate) fn legacy(ids: Vec<EntryId>) -> Self {
        Self {
            ids,
            allocations: None,
            recipients: BTreeMap::new(),
        }
    }

    pub(crate) fn explicit(
        ledger: &Ledger,
        payment: EntryId,
        allocations: Vec<ReimbursementAllocation>,
    ) -> Self {
        let mut recipients = BTreeMap::new();
        let mut ids = Vec::new();
        for a in &allocations {
            if let Some(id) = entry_payer(ledger, payment, a.account_id).known_party_id() {
                recipients.insert(a.account_id, id);
            }
            if !ids.contains(&a.expense_id) {
                ids.push(a.expense_id);
            }
        }
        Self {
            ids,
            allocations: Some(allocations),
            recipients,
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
    /// Explicitly allow dropping or altering existing recorded allocations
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
    /// The payer or the purchase amount cannot be established.
    NeedsReview,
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
            ReimbursementStatus::NeedsReview => "needs_review",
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
    /// The known part remains visible even while other links have no amount.
    pub known_paid: Decimal,
    /// Why this credit cannot be treated as a confirmed reimbursement.
    pub review_reason: Option<String>,
    /// Exact standing paid amount, or `None` while any amount is uncertain.
    pub paid: Option<Decimal>,
    /// Exact `expense_amount - paid` (negative when overpaid, never clamped),
    /// or `None` if the amount cannot be determined.
    pub open: Option<Decimal>,
    /// Exact excess `paid - expense_amount` when overpaid, `0` otherwise,
    /// or `None` if the amount cannot be determined.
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
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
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
    /// Exact sum of confirmed expense credits, including those with unknown repayment.
    pub total_expenses: Decimal,
    /// Sum of known explicit amounts, even for rows with other unknown payments.
    pub known_paid: Decimal,
    /// Exact sum of `open` across non-legacy rows (unclamped).
    pub known_open: Decimal,
    /// Gross positive open amounts before matching any unallocated payments.
    pub outstanding: Decimal,
    /// Positive unmatched owner debits. Never subtract one by guessing a match.
    pub unallocated_payments: Decimal,
    /// Unresolved credits, excluded from expense and outstanding totals.
    pub review_credits: Decimal,
    /// Number of rows requiring confirmation of the payer or expense.
    pub review_count: usize,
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
    /// Grand total of confirmed expense credits.
    pub total_expenses: Decimal,
    /// Grand total of known explicit paid amounts.
    pub known_paid: Decimal,
    /// Grand total of known unclamped open amounts.
    pub known_open: Decimal,
    /// Gross positive open amounts before matching any unallocated payments.
    pub outstanding: Decimal,
    /// Positive unmatched owner debits. Never subtract one by guessing a match.
    pub unallocated_payments: Decimal,
    /// Unresolved credits, excluded from expense and outstanding totals.
    pub review_credits: Decimal,
    /// Number of rows requiring confirmation of the payer or expense.
    pub review_count: usize,
    /// Grand total of known excess amounts.
    pub known_excess: Decimal,
    /// Grand total of expense credits with one or more unquantified links.
    pub unknown_legacy_expense_total: Decimal,
}

/// Review candidates only. An account name never establishes a creditor.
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
    let n = a.name.trim().to_lowercase();
    n.starts_with("due to ")
        || n.starts_with("owed to ")
        || matches!(
            n.as_str(),
            "member payable" | "members payable" | "owner payable" | "owners payable"
        )
        || ledger
            .creditors_of(account)
            .iter()
            .any(|&id| is_member(ledger, id))
}

fn is_member(ledger: &Ledger, id: PartyId) -> bool {
    ledger
        .get_party(id)
        .is_some_and(|p| p.roles.contains(&Role::Member))
}

/// The net credit to an account from all lines of an entry.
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

/// Directory evidence at the first relevant edit after posting. On an
/// initially empty account keep all subsequent candidates. For each tag
/// remember whether it was compatible with the creditors when applied.
/// Rebuilt on replay. Explicitly correcting the tag resets only that tag.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct PayerHistory {
    pub(crate) at_post: Vec<PartyId>,
    pub(crate) later: BTreeSet<PartyId>,
    pub(crate) had_member_creditor: bool,
    pub(crate) named_members: Option<BTreeMap<PartyId, bool>>,
}

fn inferred_creditor(creditors: &[PartyId], history: Option<&PayerHistory>) -> Option<PartyId> {
    match history.map_or(creditors, |h| h.at_post.as_slice()) {
        [id] if creditors.contains(id) => Some(*id),
        [] => match creditors {
            [id] if history.is_none_or(|h| h.later.iter().all(|other| other == id)) => Some(*id),
            _ => None,
        },
        _ => None,
    }
}

/// A share describes a party's part of the entry, not necessarily all of
/// the liability. Resolve the parties' own-account movements, with no
/// unrelated asset assumed to be cash. Each share must match one whole
/// account on the correct side. Two people sharing one balance still
/// require review even if one of them leaves the business.
fn exact_share(ledger: &Ledger, entry: EntryId, account: AccountId) -> Option<PartyId> {
    let e = ledger.get_entry(entry)?;
    let tags = ledger.entry_parties(entry);
    let split = crate::shares::resolve(ledger, entry, tags, &Default::default(), &[]).ok()?;
    let accounts: BTreeSet<_> = e.lines().iter().map(|l| l.account).collect();
    let mut matched = BTreeSet::new();
    let mut result = None;
    for id in accounts {
        let creditors = ledger.creditors_of(id);
        if !tags.iter().any(|p| creditors.contains(&p.party)) {
            continue;
        }
        let debit = entry_net_debit(e, id).ok()?;
        if debit.is_zero() {
            continue;
        }
        let owner = if let [tag] = tags {
            tag.party
        } else {
            inferred_creditor(&creditors, ledger.payer_history(entry, id))?
        };
        if !is_member(ledger, owner) || split.part(owner)?.amount != debit || !matched.insert(owner)
        {
            return None;
        }
        if id == account {
            result = Some(owner);
        }
    }
    result.filter(|_| matched.len() == tags.len())
}

/// Identify the current member creditor without reinterpreting older
/// tags when a role changes. A vendor alongside the sole member on a
/// dedicated account is not a second member.
fn entry_payer(ledger: &Ledger, entry: EntryId, account: AccountId) -> PayerResolution {
    let creditors = ledger.creditors_of(account);
    let eligible = |id| creditors.contains(&id) && is_member(ledger, id);
    if !creditors.iter().copied().any(eligible) {
        return PayerResolution::Unknown;
    }
    let history = ledger.payer_history(entry, account);
    let previous = history.and_then(|h| h.named_members.as_ref());
    let recipient = ledger.recorded_recipient(entry, account);
    let parties = ledger.entry_parties(entry);
    let mut candidates = BTreeSet::from_iter(creditors.iter().copied());
    if let Some(h) = history {
        candidates.extend(&h.at_post);
        candidates.extend(&h.later);
    }
    // A purchase can name a merchant. A payment naming someone else
    // cannot settle this member's claim, even on a dedicated account.
    // Removing a role does not turn a former member into a merchant.
    let purchase = !parties.is_empty()
        && ledger
            .get_entry(entry)
            .and_then(|e| entry_net_credit(e, account).ok())
            .is_some_and(|credit| credit > Decimal::ZERO);
    let named: Vec<_> = parties
        .iter()
        .filter(|p| {
            !purchase
                || is_member(ledger, p.party)
                || candidates.contains(&p.party)
                || ledger.had_payer_role(p.party, account)
        })
        .collect();
    let inferred = inferred_creditor(&creditors, history);
    let payer = match named.as_slice() {
        [] => inferred,
        [p] if p.share == crate::Share::Derived
            && (parties.len() == 1 || inferred == Some(p.party)) =>
        {
            Some(p.party)
        }
        [p, ..] if p.share != crate::Share::Derived => exact_share(ledger, entry, account),
        _ => None,
    };
    if let Some(party_id) = payer
        && eligible(party_id)
        && (inferred == Some(party_id)
            || previous.is_none_or(|ids| ids.get(&party_id) == Some(&true)))
        && recipient.is_none_or(|id| id == party_id)
        && let Some(p) = ledger.get_party(party_id)
    {
        return PayerResolution::Known {
            party_id,
            name: p.label().to_owned(),
        };
    }
    candidates.extend(named.into_iter().map(|p| p.party));
    candidates.extend(recipient);
    ambiguous(ledger, candidates)
}

fn ambiguous(ledger: &Ledger, ids: BTreeSet<PartyId>) -> PayerResolution {
    PayerResolution::Ambiguous {
        candidates: ids
            .into_iter()
            .filter_map(|party_id| {
                Some(PayerCandidate {
                    party_id,
                    name: ledger.get_party(party_id)?.label().to_owned(),
                })
            })
            .collect(),
    }
}

/// The recipient on an explicit payment is evidence about the payer of
/// its purchase, even before the payment date or after a return. Only the
/// standing amounts count toward the financial totals.
fn purchase_payer(
    ledger: &Ledger,
    entry: EntryId,
    account: AccountId,
    payments: impl IntoIterator<Item = EntryId>,
) -> (PayerResolution, bool) {
    let payer = entry_payer(ledger, entry, account);
    let mut conflicts = BTreeSet::new();
    for id in payments {
        let paid_to = entry_payer(ledger, id, account);
        if paid_to == payer && payer.known_party_id().is_some() {
            continue;
        }
        conflicts.extend(ledger.recorded_recipient(id, account));
        for side in [&payer, &paid_to] {
            conflicts.extend(side.known_party_id());
            if let PayerResolution::Ambiguous { candidates } = side {
                conflicts.extend(candidates.iter().map(|p| p.party_id));
            }
        }
    }
    if conflicts.is_empty() {
        (payer, false)
    } else {
        (ambiguous(ledger, conflicts), true)
    }
}

/// A purchase and each recorded repayment must agree about the member.
/// Explicit changes to the links or a correction of a mistaken tag can
/// resolve a conflict. Reversing the money alone cannot.
pub fn resolve_payer(ledger: &Ledger, entry: EntryId, account: AccountId) -> PayerResolution {
    let payments = ledger.reimbursement_links().filter_map(|(payment, a)| {
        (a.expense_id == entry && a.account_id == account).then_some(payment)
    });
    purchase_payer(ledger, entry, account, payments).0
}

/// The absence of a bank designation is not proof of an asset purchase.
/// The asset register is independent evidence of what the entry bought.
struct PurchaseAccounts {
    cash: HashSet<AccountId>,
    cards: HashSet<AccountId>,
    acquisitions: HashSet<(EntryId, AccountId)>,
}

impl PurchaseAccounts {
    fn new(ledger: &Ledger, cash_codes: &[String]) -> Self {
        let cash = ledger
            .chart()
            .all()
            .filter(|a| {
                if cash_codes.is_empty() {
                    ledger.account_is_cash(a.id)
                } else {
                    cash_codes.contains(&a.code)
                }
            })
            .map(|a| a.id)
            .collect();
        Self {
            cash,
            // A name is enough to ask about a possible card bill, never
            // enough to classify it as an actual payment method.
            cards: ledger
                .card_accounts()
                .into_iter()
                .chain(crate::parties::possible_cards(ledger))
                .collect(),
            acquisitions: ledger
                .registered_assets()
                .filter_map(|a| Some((a.acquired_by?, a.cost_account)))
                .collect(),
        }
    }
}

/// A distribution, transfer or loan is not a purchase. If both kinds of
/// debit are present we cannot attribute the owner credit to one of them.
/// Net a repeated account first so offsetting lines cannot create a purchase.
#[derive(PartialEq, Eq)]
enum Purchase {
    None,
    Clear,
    Mixed,
    UnconfirmedAsset,
    CardPayment,
}

fn purchase(
    ledger: &Ledger,
    entry: &JournalEntry,
    accounts: &PurchaseAccounts,
) -> Result<Purchase, LedgerError> {
    let mut bought = false;
    let mut other = false;
    let debits: BTreeSet<_> = entry
        .lines()
        .iter()
        .filter(|l| l.side == Side::Debit)
        .map(|l| l.account)
        .collect();
    for id in debits {
        if entry_net_debit(entry, id)? <= Decimal::ZERO {
            continue;
        }
        let account = ledger
            .chart()
            .get(id)
            .ok_or(LedgerError::UnknownAccount(id))?;
        match account.account_type {
            AccountType::Expense => bought = true,
            AccountType::Asset if ledger.control_role_of(id).is_none() => {
                if accounts.acquisitions.contains(&(entry.id(), id)) {
                    bought = true;
                } else if accounts.cash.contains(&id) {
                    other = true;
                } else {
                    return Ok(Purchase::UnconfirmedAsset);
                }
            }
            AccountType::Liability
                if accounts.cards.contains(&id) && !is_owner_liability_account(ledger, id) =>
            {
                return Ok(Purchase::CardPayment);
            }
            _ => other = true,
        }
    }
    Ok(match (bought, other) {
        (false, _) => Purchase::None,
        (true, false) => Purchase::Clear,
        (true, true) => Purchase::Mixed,
    })
}

/// A link takes effect on every date both entries stand, not just the date
/// of the request. Standing changes only at original or reversal dates. This
/// finite set also covers future payments and earlier periods since reversed.
fn most_already_paid(
    ledger: &Ledger,
    payment: EntryId,
    a: &ReimbursementAllocation,
    as_of: NaiveDate,
) -> Result<(Decimal, NaiveDate), LedgerError> {
    let mut dates = BTreeSet::from([as_of]);
    let mut add_dates = |id| {
        for link in ledger.reversal_chain(id) {
            if let Some(e) = ledger.get_entry(link) {
                dates.insert(e.date());
            }
        }
    };
    add_dates(payment);
    add_dates(a.expense_id);
    let upgrading = ledger.entry_has_legacy_settles(payment)
        && ledger.entry_settles(payment).contains(&a.expense_id);
    let mut related = Vec::new();
    for e in ledger.posted_entries() {
        if e.id() == payment
            || e.reversal_of().is_some()
            || !ledger.entry_settles(e.id()).contains(&a.expense_id)
        {
            continue;
        }
        let amount = if let Some(links) = ledger.entry_reimbursement_allocations(e.id()) {
            let Some(link) = links
                .iter()
                .find(|link| link.expense_id == a.expense_id && link.account_id == a.account_id)
            else {
                continue;
            };
            Some(link.amount)
        } else {
            // Two old payments of the same expense can be confirmed one at a
            // time. Their amounts remain unknown until each is confirmed.
            if upgrading || entry_net_debit(e, a.account_id)? <= Decimal::ZERO {
                continue;
            }
            None
        };
        add_dates(e.id());
        related.push((e.id(), amount));
    }
    let mut peak = (Decimal::ZERO, as_of);
    for day in dates {
        if !ledger.stands_on(payment, day) || !ledger.stands_on(a.expense_id, day) {
            continue;
        }
        let mut paid = Decimal::ZERO;
        for &(id, amount) in &related {
            if ledger.stands_on(id, day) {
                let amount = amount.ok_or_else(|| LedgerError::InvalidEvidence(format!(
                    "expense {} has a legacy ID-only link on payment {id} on {day}. Confirm that payment's amount before adding another payment",
                    a.expense_id)))?;
                paid = add_exact(paid, amount, "known reimbursement allocations")?;
            }
        }
        if paid > peak.0 {
            peak = (paid, day);
        }
    }
    Ok(peak)
}

/// Check one complete replacement against current stored facts and all dated events.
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
    check_replace_guard(ledger, payment, allocations, options)?;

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
    let mut available_by_account = BTreeMap::new();
    let purchase_accounts = PurchaseAccounts::new(ledger, &[]);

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
        if purchase(ledger, exp_entry, &purchase_accounts)? != Purchase::Clear {
            return Err(LedgerError::InvalidEvidence(format!(
                "entry {} must identify a purchase separately from cash loans, transfers and distributions",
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

        let exp_payer = resolve_payer(ledger, a.expense_id, a.account_id);
        let pay_payer = entry_payer(ledger, payment, a.account_id);
        if exp_payer.known_party_id().is_none() || exp_payer != pay_payer {
            return Err(LedgerError::InvalidEvidence(format!(
                "expense {} payer ({}) and payment {payment} recipient ({}) must identify the same member. Confirm the account creditor and name the member on both entries when shared",
                a.expense_id,
                exp_payer.display(),
                pay_payer.display()
            )));
        }

        // Each (expense, account) occurs once on this payment. The other
        // payments determine its open amount. All earlier links on this
        // payment, across expenses, consume the same account capacity.
        let (peak, day) = most_already_paid(ledger, payment, a, as_of)?;
        let open = sub_exact(exp_credit, peak, "expense remaining balance")?;
        let available = available_by_account
            .entry(a.account_id)
            .or_insert(pay_debit);
        let Some((_, remaining)) =
            crate::kernel::reimbursement_allocation(open, *available, a.amount)
        else {
            return Err(LedgerError::InvalidEvidence(format!(
                "allocation of {} must fit both expense {} open balance {open} on {day} and payment {payment} remaining capacity {available} on account {}",
                a.amount, a.expense_id, a.account_id
            )));
        };
        *available = remaining;
    }
    Ok(())
}

fn check_replace_guard(
    ledger: &Ledger,
    payment: EntryId,
    new_allocations: &[ReimbursementAllocation],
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

    // Without expected_allocations or replace=true, all recorded links
    // on this payment may not be silently dropped or altered.
    if let Some(existing) = cur_allocs {
        for old in existing {
            if !new_allocations.contains(old) {
                return Err(LedgerError::InvalidEvidence(format!(
                    "stale link replacement: payment {payment} already allocates {} to expense {} on account {}; retain existing allocations, pass expected_allocations, or set replace=true",
                    old.amount, old.expense_id, old.account_id
                )));
            }
        }
    } else {
        check_legacy_links_kept(ledger, payment, |expense, account| {
            new_allocations
                .iter()
                .any(|a| a.expense_id == expense && account.is_none_or(|id| a.account_id == id))
        })?;
    }
    Ok(())
}

/// Refuse an update that would drop part of `payment`'s legacy ID-only
/// links. Such a link stands for every account the payment debits and the
/// expense credits, net, so `keeps` is asked about each of those pairs,
/// standing or reversed; about the expense alone (`None`) when they share no
/// account. A draft discarded since can't be named again and holds nothing.
pub(crate) fn check_legacy_links_kept(
    ledger: &Ledger,
    payment: EntryId,
    keeps: impl Fn(EntryId, Option<AccountId>) -> bool,
) -> Result<(), LedgerError> {
    if !ledger.entry_has_legacy_settles(payment) {
        return Ok(());
    }
    let pay_entry = ledger
        .get_entry(payment)
        .ok_or(LedgerError::UnknownEntry(payment))?;
    let paid: BTreeSet<AccountId> = pay_entry.lines().iter().map(|l| l.account).collect();
    for &expense in ledger.entry_settles(payment) {
        let Some(exp_entry) = ledger.get_entry(expense) else {
            continue;
        };
        let mut shared = Vec::new();
        for &account in &paid {
            if entry_net_debit(pay_entry, account)? > Decimal::ZERO
                && entry_net_credit(exp_entry, account)? > Decimal::ZERO
            {
                shared.push(Some(account));
            }
        }
        if shared.is_empty() {
            shared.push(None);
        }
        if let Some(&lost) = shared.iter().find(|&&account| !keeps(expense, account)) {
            let on = lost
                .and_then(|id| ledger.chart().get(id))
                .map(|a| format!(" on account {} {}", a.code, a.name))
                .unwrap_or_default();
            return Err(LedgerError::InvalidEvidence(format!(
                "stale link replacement: payment {payment} already has a legacy link to expense {expense}{on}; include it, or drop it on purpose by sending allocations (empty to clear) with replace=true"
            )));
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
    let recorded: HashSet<_> = ledger.recorded_member_accounts().collect();
    let owner_accounts: Vec<AccountId> = ledger
        .chart()
        .all()
        .filter(|a| recorded.contains(&a.id) || is_owner_liability_account(ledger, a.id))
        .map(|a| a.id)
        .collect();
    let owner_set: HashSet<AccountId> = owner_accounts.iter().copied().collect();
    let purchase_accounts = PurchaseAccounts::new(ledger, cash_codes);
    let closings = ledger.closing_entry_ids();

    // Identity evidence survives a reversal. Index it once for the full report.
    let mut recipients = BTreeMap::<_, Vec<_>>::new();
    for (payment, a) in ledger.reimbursement_links() {
        recipients
            .entry((a.expense_id, a.account_id))
            .or_default()
            .push(payment);
    }

    // Index standing explicit allocations by (expense_id, account_id) and
    // standing legacy ID-only links by expense_id.
    let mut payments_by_exp: BTreeMap<(EntryId, AccountId), Vec<ReimbursementExpensePayment>> =
        BTreeMap::new();

    for e in ledger.posted_entries() {
        if e.reversal_of().is_some()
            || closings.contains(&e.id())
            || !ledger.stands_on(e.id(), as_of)
        {
            continue;
        }
        if let Some(allocs) = ledger.entry_reimbursement_allocations(e.id()) {
            for a in allocs {
                payments_by_exp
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
            let accounts: BTreeSet<_> = e
                .lines()
                .iter()
                .filter(|l| owner_set.contains(&l.account))
                .map(|l| l.account)
                .collect();
            for id in accounts {
                if entry_net_debit(e, id)? <= Decimal::ZERO {
                    continue;
                }
                for &exp_id in ledger.entry_settles(e.id()) {
                    payments_by_exp.entry((exp_id, id)).or_default().push(
                        ReimbursementExpensePayment {
                            payment_id: e.id(),
                            date: e.date(),
                            description: e.description().to_string(),
                            amount: None,
                            legacy: true,
                        },
                    );
                }
            }
        }
    }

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

        let purchase = purchase(ledger, e, &purchase_accounts)?;

        for account_id in touched_owner_accounts {
            let acct = ledger.chart().get(account_id).expect("account exists");
            let net_cr = entry_net_credit(e, account_id)?;
            let has_allocation = payments_by_exp
                .get(&(e.id(), account_id))
                .is_some_and(|links| links.iter().any(|p| !p.legacy));
            if net_cr > Decimal::ZERO && (purchase != Purchase::None || has_allocation) {
                let mut linked_payments = payments_by_exp
                    .remove(&(e.id(), account_id))
                    .unwrap_or_default();
                linked_payments.sort_by_key(|p| (p.date, p.payment_id));
                let has_legacy = linked_payments.iter().any(|p| p.legacy);
                let (payer, conflict) = purchase_payer(
                    ledger,
                    e.id(),
                    account_id,
                    recipients.remove(&(e.id(), account_id)).unwrap_or_default(),
                );
                let review_reason = if conflict {
                    Some("The payment recipient and the payer no longer agree. Check both entries.")
                } else if purchase == Purchase::UnconfirmedAsset {
                    Some("Check whether the member bought an asset or advanced cash. Verify the asset register and the company's cash accounts.")
                } else if purchase == Purchase::CardPayment {
                    Some("Check who paid the company card bill and whether the member was already repaid for the purchases.")
                } else if purchase != Purchase::Clear {
                    Some("Separate the purchase from the loan, transfer or distribution before allocating a payment.")
                } else if payer.known_party_id().is_none() {
                    Some("Confirm the member creditor and identify the payer on a shared account.")
                } else {
                    None
                }.map(str::to_owned);
                let known_paid = sum_exact_of(
                    linked_payments.iter().filter_map(|p| p.amount),
                    |a| a,
                    "known reimbursement payments",
                )?;
                let diff = sub_exact(net_cr, known_paid, "open reimbursement balance")?;
                let excess_amount = neg(diff).max(Decimal::ZERO);
                let (paid, open, excess, status) = if has_legacy || review_reason.is_some() {
                    // Preserve a known minimum. No inferred repayment or amount owed.
                    (
                        None,
                        None,
                        (excess_amount > Decimal::ZERO).then_some(excess_amount),
                        if has_legacy {
                            ReimbursementStatus::LegacyLinked
                        } else {
                            ReimbursementStatus::NeedsReview
                        },
                    )
                } else {
                    let status = if known_paid.is_zero() {
                        ReimbursementStatus::Unpaid
                    } else if diff.is_zero() {
                        ReimbursementStatus::Paid
                    } else if diff > Decimal::ZERO {
                        ReimbursementStatus::Partial
                    } else {
                        ReimbursementStatus::Overpaid
                    };
                    (Some(known_paid), Some(diff), Some(excess_amount), status)
                };
                expenses.push(ReimbursementExpenseRow {
                    expense_id: e.id(),
                    date: e.date(),
                    description: e.description().to_string(),
                    account_id,
                    account_code: acct.code.clone(),
                    account_name: acct.name.clone(),
                    payer,
                    expense_amount: net_cr,
                    known_paid,
                    review_reason,
                    paid,
                    open,
                    excess,
                    status,
                    payments: linked_payments,
                });
            }

            let net_dr = entry_net_debit(e, account_id)?;
            if net_dr > Decimal::ZERO {
                let mut legacy_expense_ids = Vec::new();
                if ledger.entry_has_legacy_settles(e.id()) {
                    for &id in ledger.entry_settles(e.id()) {
                        if let Some(exp) = ledger.get_entry(id)
                            && entry_net_credit(exp, account_id)? > Decimal::ZERO
                        {
                            legacy_expense_ids.push(id);
                        }
                    }
                }
                let is_legacy = !legacy_expense_ids.is_empty();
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
                    payer: entry_payer(ledger, e.id(), account_id),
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

    for account_id in owner_accounts {
        let acct = ledger.chart().get(account_id).expect("account exists");
        let ledger_balance = balances.get(&account_id).copied().unwrap_or(Decimal::ZERO);
        if ledger_balance.is_zero()
            && !expenses.iter().any(|e| e.account_id == account_id)
            && !payments.iter().any(|p| p.account_id == account_id)
        {
            continue;
        }
        accounts.push(ReimbursementAccountSummary {
            account_id,
            account_code: acct.code.clone(),
            account_name: acct.name.clone(),
            ledger_balance,
            ..Default::default()
        });
    }
    accounts.sort_by(|a, b| a.account_code.cmp(&b.account_code));
    let mut report = ReimbursementReport {
        as_of,
        currency: ledger.base_currency(),
        accounts,
        expenses,
        payments,
        total_expenses: Decimal::ZERO,
        known_paid: Decimal::ZERO,
        known_open: Decimal::ZERO,
        known_excess: Decimal::ZERO,
        outstanding: Decimal::ZERO,
        unallocated_payments: Decimal::ZERO,
        review_count: 0,
        review_credits: Decimal::ZERO,
        unknown_legacy_expense_total: Decimal::ZERO,
    };
    report.refresh_totals()?;
    Ok(report)
}

impl ReimbursementReport {
    /// Summarize precisely the visible rows after a filter. The account ledger
    /// balance remains the actual, whole-account balance, never a payer estimate.
    pub fn refresh_totals(&mut self) -> Result<(), LedgerError> {
        for a in &mut self.accounts {
            *a = ReimbursementAccountSummary {
                account_id: a.account_id,
                account_code: std::mem::take(&mut a.account_code),
                account_name: std::mem::take(&mut a.account_name),
                ledger_balance: a.ledger_balance,
                ..Default::default()
            };
            a.unallocated_payments = sum_exact_of(
                self.payments
                    .iter()
                    .filter(|p| p.account_id == a.account_id)
                    .filter_map(|p| p.unallocated),
                |v| v.max(Decimal::ZERO),
                "unmatched owner debits",
            )?;
            for row in self
                .expenses
                .iter()
                .filter(|r| r.account_id == a.account_id)
            {
                a.expense_count += 1;
                if row.review_reason.is_some() {
                    a.review_count += 1;
                    a.review_credits = add_exact(
                        a.review_credits,
                        row.expense_amount,
                        "unconfirmed owner credits",
                    )?;
                } else {
                    a.total_expenses =
                        add_exact(a.total_expenses, row.expense_amount, "confirmed expenses")?;
                }
                match row.status {
                    ReimbursementStatus::Unpaid => a.unpaid_count += 1,
                    ReimbursementStatus::Partial => a.partial_count += 1,
                    ReimbursementStatus::Paid => a.paid_count += 1,
                    ReimbursementStatus::LegacyLinked => {
                        a.legacy_linked_count += 1;
                        a.unknown_legacy_expense_total = add_exact(
                            a.unknown_legacy_expense_total,
                            row.expense_amount,
                            "legacy expense credits",
                        )?;
                    }
                    ReimbursementStatus::NeedsReview | ReimbursementStatus::Overpaid => {}
                }
                a.known_paid = add_exact(a.known_paid, row.known_paid, "known allocated amounts")?;
                if let Some(open) = row.open {
                    a.known_open = add_exact(a.known_open, open, "net open amount")?;
                    a.outstanding =
                        add_exact(a.outstanding, open.max(Decimal::ZERO), "amount owed")?;
                }
                if let Some(excess) = row.excess
                    && excess > Decimal::ZERO
                {
                    a.overpaid_count += 1;
                    a.known_excess = add_exact(a.known_excess, excess, "known overpayments")?;
                }
            }
        }
        self.total_expenses = sum_exact_of(&self.accounts, |a| a.total_expenses, "total expenses")?;
        self.known_paid =
            sum_exact_of(&self.accounts, |a| a.known_paid, "total confirmed payments")?;
        self.known_open = sum_exact_of(&self.accounts, |a| a.known_open, "net open amount")?;
        self.known_excess = sum_exact_of(&self.accounts, |a| a.known_excess, "total overpayments")?;
        self.outstanding = sum_exact_of(&self.accounts, |a| a.outstanding, "gross open amount")?;
        self.unallocated_payments = sum_exact_of(
            &self.accounts,
            |a| a.unallocated_payments,
            "total unmatched owner debits",
        )?;
        self.unknown_legacy_expense_total = sum_exact_of(
            &self.accounts,
            |a| a.unknown_legacy_expense_total,
            "legacy expense credits",
        )?;
        self.review_credits = sum_exact_of(
            &self.accounts,
            |a| a.review_credits,
            "unconfirmed owner credits",
        )?;
        self.review_count = self
            .expenses
            .iter()
            .filter(|r| r.review_reason.is_some())
            .count();
        Ok(())
    }
}

/// Entries to check for a missing or incomplete allocation, grouped by owner account.
pub fn unlinked_or_partial_member_expenses(
    ledger: &Ledger,
    as_of: NaiveDate,
    cash_codes: &[String],
) -> Result<BTreeMap<AccountId, Vec<EntryId>>, LedgerError> {
    Ok(reimbursements_report(ledger, as_of, cash_codes)?.unlinked_or_partial())
}

impl ReimbursementReport {
    /// Entries still needing review, independent of a separate account balance.
    pub fn unlinked_or_partial(&self) -> BTreeMap<AccountId, Vec<EntryId>> {
        let mut grouped: BTreeMap<AccountId, BTreeSet<EntryId>> = BTreeMap::new();
        for row in &self.expenses {
            if matches!(
                row.status,
                ReimbursementStatus::Unpaid
                    | ReimbursementStatus::Partial
                    | ReimbursementStatus::NeedsReview
            ) {
                grouped
                    .entry(row.account_id)
                    .or_default()
                    .insert(row.expense_id);
            }
        }
        grouped
            .into_iter()
            .map(|(acct, ids)| (acct, ids.into_iter().collect()))
            .collect()
    }
}
