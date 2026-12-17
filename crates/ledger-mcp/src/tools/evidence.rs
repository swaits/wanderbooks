//! Evidence beyond a file's bytes: finding it, annotating it, and
//! consolidating duplicates (plan/served.md P6 steps 4 and 5).
//!
//! ```text
//! GOAL: a receipt found by what it is or says, the facts a human read off
//!       it kept on the record, and identical files held once, linked
//!       wherever they are evidence.
//! SOURCE: plan/served.md P6 step 4 (defect 4) and step 5 (defect 10);
//!         IZ-18 (no FIFO guess: `entry.settles` only); Rev. Proc. 98-25
//!         (an audit trail); WB-ledger-15.
//! ```

use super::*;

/// A date as the tool takes it.
fn date_of(text: &str) -> Result<NaiveDate, String> {
    NaiveDate::parse_from_str(text.trim(), "%Y-%m-%d")
        .map_err(|_| format!("{text:?} isn't a date: give YYYY-MM-DD"))
}

fn parse_alloc_params(
    params: &[ReimbursementAllocationParam],
) -> Result<Vec<ledger_core::ReimbursementAllocation>, String> {
    let mut out = Vec::with_capacity(params.len());
    for a in params {
        let amount = parse_amount(a.amount.trim())?;
        out.push(ledger_core::ReimbursementAllocation {
            expense_id: a.expense_id,
            account_id: a.account_id,
            amount,
        });
    }
    Ok(out)
}

pub(super) fn entry_allocations_out(
    ledger: &ledger_core::Ledger,
    entry_id: u64,
) -> Vec<ReimbursementAllocationOut> {
    ledger
        .entry_reimbursement_allocations(entry_id)
        .unwrap_or(&[])
        .iter()
        .map(|a| {
            let (account_code, account_name) = match ledger.chart().get(a.account_id) {
                Some(ac) => (ac.code.clone(), ac.name.clone()),
                None => (String::new(), format!("(no account {})", a.account_id)),
            };
            ReimbursementAllocationOut {
                expense_id: a.expense_id,
                account_id: a.account_id,
                account_code,
                account_name,
                amount: money(a.amount),
            }
        })
        .collect()
}

pub(super) fn settlement_kind_out(ledger: &ledger_core::Ledger, entry_id: u64) -> Option<String> {
    if ledger.entry_reimbursement_allocations(entry_id).is_some() {
        Some("explicit".to_string())
    } else if ledger.entry_has_legacy_settles(entry_id) {
        Some("legacy".to_string())
    } else {
        None
    }
}

fn payer_out(p: &ledger_core::PayerResolution) -> ReimbursementPayerOut {
    match p {
        ledger_core::PayerResolution::Known { party_id, name } => ReimbursementPayerOut {
            status: "known".into(),
            party_id: Some(*party_id),
            name: Some(name.clone()),
            candidates: Vec::new(),
        },
        ledger_core::PayerResolution::Ambiguous { candidates } => ReimbursementPayerOut {
            status: "ambiguous".into(),
            party_id: None,
            name: None,
            candidates: candidates
                .iter()
                .map(|c| ReimbursementPayerCandidateOut {
                    party_id: c.party_id,
                    name: c.name.clone(),
                })
                .collect(),
        },
        ledger_core::PayerResolution::Unknown => ReimbursementPayerOut {
            status: "unknown".into(),
            party_id: None,
            name: None,
            candidates: Vec::new(),
        },
    }
}

const PAYMENT_REVIEW: &str = "Outstanding sums confirmed open amounts before matching payments. A zero can leave money owed. Check unresolved credits, payments and the whole account balance before paying anyone.";

pub(super) fn reimbursements_out_from(
    report: &ledger_core::ReimbursementReport,
) -> ReimbursementsOut {
    ReimbursementsOut {
        excluded_unresolved_accounts: Vec::new(),
        excluded_unresolved_count: 0,
        excluded_unresolved_credits: money(Decimal::ZERO),
        excluded_unresolved_payment_count: 0,
        excluded_unresolved_debits: money(Decimal::ZERO),
        payment_review: (report.review_count > 0
            || report.unallocated_payments > Decimal::ZERO
            || report.payments.iter().any(|p| p.legacy))
        .then(|| PAYMENT_REVIEW.into()),
        as_of: report.as_of.to_string(),
        currency: report.currency.code().to_string(),
        accounts: report
            .accounts
            .iter()
            .map(|a| ReimbursementAccountSummaryOut {
                account_id: a.account_id,
                account_code: a.account_code.clone(),
                account_name: a.account_name.clone(),
                ledger_balance: money(a.ledger_balance),
                expense_count: a.expense_count,
                unpaid_count: a.unpaid_count,
                partial_count: a.partial_count,
                paid_count: a.paid_count,
                overpaid_count: a.overpaid_count,
                legacy_linked_count: a.legacy_linked_count,
                total_expenses: money(a.total_expenses),
                known_paid: money(a.known_paid),
                known_open: money(a.known_open),
                outstanding: money(a.outstanding),
                unallocated_payments: money(a.unallocated_payments),
                review_credits: money(a.review_credits),
                review_count: a.review_count,
                known_excess: money(a.known_excess),
                unknown_legacy_expense_total: money(a.unknown_legacy_expense_total),
            })
            .collect(),
        expenses: report
            .expenses
            .iter()
            .map(|e| ReimbursementExpenseRowOut {
                expense_id: e.expense_id,
                date: e.date.to_string(),
                description: e.description.clone(),
                account_id: e.account_id,
                account_code: e.account_code.clone(),
                account_name: e.account_name.clone(),
                payer: payer_out(&e.payer),
                expense_amount: money(e.expense_amount),
                known_paid: money(e.known_paid),
                review_reason: e.review_reason.clone(),
                paid: e.paid.map(money),
                open: e.open.map(money),
                excess: e.excess.map(money),
                status: e.status.as_str().to_string(),
                payments: e
                    .payments
                    .iter()
                    .map(|p| ReimbursementExpensePaymentOut {
                        payment_id: p.payment_id,
                        date: p.date.to_string(),
                        description: p.description.clone(),
                        amount: p.amount.map(money),
                        legacy: p.legacy,
                    })
                    .collect(),
            })
            .collect(),
        payments: report
            .payments
            .iter()
            .map(|p| ReimbursementPaymentRowOut {
                payment_id: p.payment_id,
                date: p.date.to_string(),
                description: p.description.clone(),
                account_id: p.account_id,
                account_code: p.account_code.clone(),
                account_name: p.account_name.clone(),
                payer: payer_out(&p.payer),
                capacity: money(p.capacity),
                allocated: p.allocated.map(money),
                unallocated: p.unallocated.map(money),
                non_standing_allocated: money(p.non_standing_allocated),
                legacy: p.legacy,
                legacy_expense_ids: p.legacy_expense_ids.clone(),
                allocations: p
                    .allocations
                    .iter()
                    .map(|a| ReimbursementPaymentAllocOut {
                        expense_id: a.expense_id,
                        amount: money(a.amount),
                        expense_stands: a.expense_stands,
                    })
                    .collect(),
            })
            .collect(),
        total_expenses: money(report.total_expenses),
        known_paid: money(report.known_paid),
        known_open: money(report.known_open),
        outstanding: money(report.outstanding),
        unallocated_payments: money(report.unallocated_payments),
        review_credits: money(report.review_credits),
        review_count: report.review_count,
        known_excess: money(report.known_excess),
        unknown_legacy_expense_total: money(report.unknown_legacy_expense_total),
    }
}

#[tool_router(router = evidence_router, vis = "pub(super)")]
impl BooksServer {
    /// ```text
    /// GOAL: find a filed file by its exact bytes, its receipt number, or
    ///       what its text says.
    /// SOURCE: plan/served.md P6 step 4; WB-ledger-15.
    /// INVARIANTS:
    ///   1. EXACTLY one of sha256, receipt_number and text is given.
    ///   2. Withdrawn files are listed too, marked (a duplicate is found
    ///      before it is consolidated).
    ///   3. A text search is case-insensitive over the extracted text.
    /// SCENARIOS:
    ///   1. IF none or more than one is given: SHOULD refuse.
    ///   2. IF sha256 is not 64 hex digits: SHOULD refuse.
    ///   3. IF nothing matches: SHOULD answer with an empty list.
    /// ```
    #[tool(
        name = "books.find_attachment",
        title = "Find a filed file",
        description = "Find receipts and documents by exactly one of: sha256 (the file's exact hash), receipt_number (what books.annotate_attachment recorded), or text (words its extracted text says, case-insensitively). Withdrawn files are listed too, marked, so a duplicate is found before books.consolidate_duplicates. Each comes with all its links.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn find_attachment(
        &self,
        params: Parameters<FindAttachmentParams>,
    ) -> Result<Json<FindAttachmentOut>, String> {
        let p = params.0;
        let given = [
            p.sha256.is_some(),
            p.receipt_number.is_some(),
            p.text.is_some(),
        ]
        .into_iter()
        .filter(|g| *g)
        .count();
        if given != 1 {
            return Err(
                "give exactly one of sha256, receipt_number or text: they find a file three ways"
                    .into(),
            );
        }
        let store = self.lock()?;
        let mut found = if let Some(sha) = p.sha256 {
            let sha = sha.trim().to_lowercase();
            if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err("sha256 is 64 hexadecimal digits".into());
            }
            store
                .list_attachments(None)
                .map_err(|e| e.to_string())?
                .into_iter()
                .filter(|a| a.blob_sha.eq_ignore_ascii_case(&sha))
                .collect()
        } else if let Some(n) = p.receipt_number {
            store
                .attachments_with_receipt_number(n)
                .map_err(|e| e.to_string())?
        } else {
            let text = p.text.unwrap_or_default();
            let text = text.trim();
            if text.chars().count() < 2 {
                return Err("text is at least two characters".into());
            }
            store
                .attachments_holding_text(text)
                .map_err(|e| e.to_string())?
        };
        found.sort_by_key(|a| a.id);
        let attachments = found
            .into_iter()
            .map(|a| receipt_out(&store, a))
            .collect::<Result<_, _>>()?;
        Ok(Json(FindAttachmentOut { attachments }))
    }

    /// ```text
    /// GOAL: record what a human read off a file, without touching the file
    ///       or the ledger's amounts.
    /// SOURCE: plan/served.md P6 step 5 (defect 10); WB-ledger-15.
    /// INVARIANTS:
    ///   1. Journaled as `attachment.annotated`; a refusal journals nothing.
    ///   2. The fields are the closed list of `AnnotationFieldsParam`; at
    ///      least one field or the note is given.
    ///   3. A new annotation replaces the file's earlier one; the file
    ///      stays filed and its bytes unchanged.
    ///   4. The answer names the next receipt number (one past the highest
    ///      annotated).
    /// SCENARIOS:
    ///   1. IF the attachment is unknown or withdrawn: SHOULD refuse.
    ///   2. IF nothing is given, an amount is negative or malformed, or a
    ///      date is outside the calendar: SHOULD refuse.
    /// ```
    #[tool(
        name = "books.annotate_attachment",
        title = "Annotate a filed file",
        description = "Record what a human read off a receipt or document: receipt_number, payee, amount (decimal string), date (YYYY-MM-DD), instrument, category, source, reimbursable_to, and a note. It changes no amount and no file; a later annotation replaces this one. The answer gives next_receipt_number (one past the highest annotated), so receipt numbers run without reuse. Amounts are exact decimal strings.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn annotate_attachment(
        &self,
        params: Parameters<AnnotateAttachmentParams>,
    ) -> Result<Json<AnnotateAttachmentOut>, String> {
        let p = params.0;
        let currency = self.currency();
        let amount = match p.fields.amount.as_deref() {
            None => None,
            Some(a) => Some(parse_amount(a.trim()).map_err(|_| {
                format!("{a:?} isn't an amount: give a decimal string like \"12.34\"")
            })?),
        };
        let date = match p.fields.date.as_deref() {
            None => None,
            Some(d) => Some(date_of(d)?),
        };
        let annotation = ledger_core::Annotation {
            attachment_id: p.attachment_id,
            fields: ledger_core::AnnotationFields {
                receipt_number: p.fields.receipt_number,
                payee: p.fields.payee,
                amount,
                date,
                instrument: p.fields.instrument,
                category: p.fields.category,
                source: p.fields.source,
                reimbursable_to: p.fields.reimbursable_to,
            },
            note: p.note,
        };
        let _ = currency;
        let mut store = self.lock()?;
        let stored = store
            .annotate_attachment(annotation)
            .map_err(|e| e.to_string())?;
        let next = store.ledger().next_receipt_number();
        Ok(Json(AnnotateAttachmentOut {
            attachment_id: stored.attachment_id,
            fields: annotation_out(&stored),
            next_receipt_number: next,
        }))
    }

    /// ```text
    /// GOAL: record which entries a payment settles, so "the member was
    ///       paid back" is read from the books and never guessed.
    /// SOURCE: plan/served.md P6 step 5 (IZ-18: no FIFO guess).
    /// INVARIANTS:
    ///   1. Journaled as `entry.settles`; a refusal journals nothing.
    ///   2. Every named entry exists, none is the paying entry itself, none
    ///      is named twice.
    ///   3. A recorded link is dropped only on purpose: allocations (empty
    ///      to clear) with replace=true. A shorter settles list is refused.
    /// SCENARIOS:
    ///   1. IF the paying entry or a settled entry is unknown, or the list
    ///      names the paying entry or one twice: SHOULD refuse.
    /// ```
    #[tool(
        name = "books.set_entry_settles",
        title = "Record what a payment settles",
        description = "Record what a posted payment reimburses with allocations [{expense_id, account_id, amount}]. Read books.get_entry first. Return every existing match and pass expected_allocations for explicit amounts. To confirm old ID-only links, include each expense on every account the payment debits and the expense credits. Legacy settles can add links only. Clear old links deliberately with allocations=[] and replace=true. Changes no balances. Partial purchases stay in Needs attention.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn set_entry_settles(
        &self,
        params: Parameters<SetEntrySettlesParams>,
    ) -> Result<Json<SetEntrySettlesOut>, String> {
        let p = params.0;
        match (&p.settles, &p.allocations) {
            (Some(_), Some(_)) => {
                return Err("give either settles or allocations, not both".into());
            }
            (None, None) => {
                return Err("give either allocations (recommended) or settles".into());
            }
            (Some(settles), None) => {
                if p.expected_allocations.is_some() || p.replace.is_some() || p.as_of.is_some() {
                    return Err(
                        "expected_allocations, replace and as_of apply to allocations, not legacy settles"
                            .into(),
                    );
                }
                let mut store = self.lock()?;
                store
                    .set_entry_settles(p.entry_id, settles)
                    .map_err(|e| e.to_string())?;
                let ledger = store.ledger();
                Ok(Json(SetEntrySettlesOut {
                    ok: true,
                    entry_id: p.entry_id,
                    settles: ledger.entry_settles(p.entry_id).to_vec(),
                    allocations: entry_allocations_out(ledger, p.entry_id),
                    settlement_kind: settlement_kind_out(ledger, p.entry_id),
                }))
            }
            (None, Some(alloc_params)) => {
                let allocs = parse_alloc_params(alloc_params)?;
                let expected_allocations = match &p.expected_allocations {
                    Some(exp) => Some(parse_alloc_params(exp)?),
                    None => None,
                };
                let as_of = self.as_of(p.as_of.as_deref())?;
                let options = ledger_core::AllocationReplaceOptions {
                    expected_allocations,
                    replace: p.replace.unwrap_or(false),
                };
                let mut store = self.lock()?;
                store
                    .set_entry_reimbursement_allocations(p.entry_id, &allocs, as_of, &options)
                    .map_err(|e| e.to_string())?;
                let ledger = store.ledger();
                Ok(Json(SetEntrySettlesOut {
                    ok: true,
                    entry_id: p.entry_id,
                    settles: ledger.entry_settles(p.entry_id).to_vec(),
                    allocations: entry_allocations_out(ledger, p.entry_id),
                    settlement_kind: settlement_kind_out(ledger, p.entry_id),
                }))
            }
        }
    }

    #[tool(
        name = "books.reimbursements",
        title = "Member reimbursement report",
        description = described(
            "See who paid and what was repaid. Outstanding sums positive open balances before matching payments. Check payment_review, unallocated_payments, ledger_balance, needs_review and legacy_linked before paying anyone. Known_excess shows overpayments, known_open the signed net. Payer and status filters disclose excluded unresolved credits, debits and account balances. Filter by account_id, payer or status (all, open, unpaid, partial, paid, overpaid, needs_review, legacy_linked). Use books.export with report reimbursements for CSV, XLSX, PDF or JSON.",
            ledger_core::calendar::PeriodKind::AsOf
        ),
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn reimbursements(
        &self,
        params: Parameters<ReimbursementsParams>,
    ) -> Result<Json<ReimbursementsOut>, String> {
        let p = params.0;
        let as_of = self.as_of(p.as_of.as_deref())?;
        let status_filter = p.status.as_deref().unwrap_or("all").trim().to_lowercase();
        if ![
            "all",
            "open",
            "unpaid",
            "partial",
            "paid",
            "overpaid",
            "legacy_linked",
            "needs_review",
        ]
        .contains(&status_filter.as_str())
        {
            return Err(format!(
                "bad status {:?}: expected all, open, unpaid, partial, paid, overpaid, needs_review or legacy_linked",
                p.status.unwrap_or_default()
            ));
        }
        let store = self.lock()?;
        let payer_id = match p.payer.as_deref() {
            Some(who) => Some(resolve_party(&store, who)?),
            None => None,
        };
        let mut report = store
            .ledger()
            .reimbursements_report(as_of, &self.settings().roles.cash)
            .map_err(|e| e.to_string())?;

        if let Some(acct_id) = p.account_id {
            report.accounts.retain(|a| a.account_id == acct_id);
            report.expenses.retain(|e| e.account_id == acct_id);
            report.payments.retain(|pay| pay.account_id == acct_id);
        }
        // Apply both filters together. A shared claim can fail both, but
        // belongs in the disclosure only once. Never include known amounts
        // belonging to a different member or an unrequested account.
        let mut credits = Vec::new();
        let mut debits = Vec::new();
        let mut hidden = std::collections::HashSet::new();
        let mut balances = Vec::new();
        if payer_id.is_some() || status_filter != "all" {
            report.expenses.retain(|e| {
                let owner = e.payer.known_party_id();
                if payer_id.is_some() && owner.is_some() && owner != payer_id {
                    return false;
                }
                let keep = (payer_id.is_none() || owner == payer_id)
                    && match status_filter.as_str() {
                        "all" => true,
                        "open" => e.open.is_some_and(|o| o > Decimal::ZERO),
                        "overpaid" => e.excess.is_some_and(|x| x > Decimal::ZERO),
                        "needs_review" => e.review_reason.is_some(),
                        other => e.status.as_str() == other,
                    };
                if !keep && (owner.is_none() || e.open.is_none()) {
                    hidden.insert(e.account_id);
                    credits.push(e.expense_amount);
                }
                keep
            });
            // An unlinked payment is precisely the evidence a reader of
            // open purchases needs. Never assign it to a particular row.
            let open_accounts: std::collections::HashSet<_> = report
                .expenses
                .iter()
                .filter(|e| e.open.is_some_and(|v| v > Decimal::ZERO))
                .map(|e| e.account_id)
                .collect();
            let links: std::collections::HashSet<_> = report
                .expenses
                .iter()
                .flat_map(|e| {
                    e.payments
                        .iter()
                        .map(|link| (e.account_id, link.payment_id))
                })
                .collect();
            report.payments.retain(|p| {
                let owner = p.payer.known_party_id();
                if payer_id.is_some() && owner.is_some() && owner != payer_id {
                    return false;
                }
                let unmatched = p.legacy || p.unallocated.is_some_and(|u| u > Decimal::ZERO);
                let keep = (payer_id.is_none() || owner == payer_id)
                    && (status_filter == "all"
                        || links.contains(&(p.account_id, p.payment_id))
                        || (unmatched
                            && (status_filter == "needs_review"
                                || open_accounts.contains(&p.account_id))));
                if !keep && (owner.is_none() || unmatched) {
                    hidden.insert(p.account_id);
                    debits.push(p.capacity);
                }
                keep
            });
            report.accounts.retain(|a| {
                if hidden.contains(&a.account_id) {
                    balances.push(ExcludedReimbursementAccountOut {
                        account_id: a.account_id,
                        account_code: a.account_code.clone(),
                        ledger_balance: money(a.ledger_balance),
                    });
                }
                report.expenses.iter().any(|e| e.account_id == a.account_id)
                    || report.payments.iter().any(|p| p.account_id == a.account_id)
            });
        }
        if p.account_id.is_some() || payer_id.is_some() || status_filter != "all" {
            report.refresh_totals().map_err(|e| e.to_string())?;
        }
        let mut out = reimbursements_out_from(&report);
        if !balances.is_empty() {
            out.excluded_unresolved_accounts = balances;
            out.excluded_unresolved_count = credits.len();
            out.excluded_unresolved_payment_count = debits.len();
            out.excluded_unresolved_credits = money(
                ledger_core::money::sum_exact(credits, "excluded unresolved credits")
                    .map_err(|e| e.to_string())?,
            );
            out.excluded_unresolved_debits = money(
                ledger_core::money::sum_exact(debits, "excluded unresolved debits")
                    .map_err(|e| e.to_string())?,
            );
            out.payment_review = Some("Filters hid unresolved rows. Even with zero outstanding, an account can still have a balance. Check excluded_unresolved_accounts and run books.reimbursements without payer or status before paying anyone.".into());
        }
        Ok(Json(out))
    }

    /// ```text
    /// GOAL: hold identical files once, linked wherever they were evidence,
    ///       without ever leaving an entry the receipt policy covers with
    ///       none.
    /// SOURCE: plan/served.md P6 step 4 (defect 4); WB-ledger-15.
    /// INVARIANTS:
    ///   1. Records sharing one blob SHA are one set; the oldest is kept
    ///      and linked to every subject the others had.
    ///   2. Every other record is unlinked, then withdrawn as a duplicate
    ///      (`duplicate_of`), journaled; nothing is deleted.
    ///   3. Every touched entry's evidence is re-checked before the first
    ///      journal append: an entry that would be left with none and
    ///      needs one refuses the whole call, journaling nothing.
    ///   4. Without `confirmed`, a preview that changes nothing.
    /// SCENARIOS:
    ///   1. IF the kept record is withdrawn and cannot stand in for a
    ///      duplicate that is a posted entry's only evidence: SHOULD
    ///      refuse (receipt_required).
    ///   2. IF no two records share bytes: SHOULD answer with no groups.
    /// ```
    #[tool(
        name = "books.consolidate_duplicates",
        title = "Consolidate duplicate files",
        description = "Find receipts and documents filed more than once with the same bytes. For each set it keeps the oldest, links it to every subject the others had, unlinks the others, and withdraws them as duplicates of it (nothing is deleted). Refused whole when it would leave a posted entry the receipt policy covers with no evidence. Without confirmed, a preview that changes nothing.",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn consolidate_duplicates(
        &self,
        params: Parameters<ConsolidateDuplicatesParams>,
    ) -> Result<Json<ConsolidateDuplicatesOut>, String> {
        use std::collections::{BTreeMap, BTreeSet};
        let confirmed = params.0.confirmed.unwrap_or(false);
        let mut store = self.lock()?;
        let all = store.list_attachments(None).map_err(|e| e.to_string())?;
        let mut by_sha: BTreeMap<String, Vec<ledger_store::Attachment>> = BTreeMap::new();
        for a in all {
            by_sha.entry(a.blob_sha.clone()).or_default().push(a);
        }
        // One plan per set of two or more records.
        struct Group {
            sha: String,
            keep: ledger_store::Attachment,
            dups: Vec<ledger_store::Attachment>,
            link: BTreeSet<ledger_store::Subject>,
            unlink: Vec<(u64, ledger_store::Subject)>,
        }
        let mut groups: Vec<Group> = Vec::new();
        for (sha, mut records) in by_sha {
            if records.len() < 2 {
                continue;
            }
            records.sort_by_key(|a| a.id);
            let keep = records.remove(0);
            let mut link: BTreeSet<ledger_store::Subject> = BTreeSet::new();
            let mut unlink = Vec::new();
            let mut live_dups = Vec::new();
            for d in records {
                if d.withdrawn_at.is_some() {
                    continue;
                }
                for sub in subjects_of(&store, &d)? {
                    if !covered(&store, &keep, sub)? {
                        link.insert(sub);
                    }
                    if !matches!(sub, ledger_store::Subject::Entry(e) if Some(e) == d.entry_id) {
                        unlink.push((d.id, sub));
                    }
                }
                live_dups.push(d);
            }
            if live_dups.is_empty() {
                continue;
            }
            groups.push(Group {
                sha,
                keep,
                dups: live_dups,
                link,
                unlink,
            });
        }
        // Consolidating writes `duplicate_of`: the books must read the
        // feature before anything at all is journaled (plan P6, R-A).
        if !groups.is_empty() {
            store
                .ensure_feature(ledger_store::format::ATTACHMENT_TEXT)
                .map_err(|e| e.to_string())?;
        }
        // The evidence gate, before anything is journaled: an entry that
        // would be left with none, and needs one, refuses the whole call.
        for g in &groups {
            let keep_stands = g.keep.withdrawn_at.is_none();
            for sub in &g.link {
                if let ledger_store::Subject::Entry(e) = sub {
                    let mut left = store
                        .list_attachments(Some(*e))
                        .map_err(|e| e.to_string())?
                        .into_iter()
                        .filter(|a| a.withdrawn_at.is_none())
                        .filter(|a| !g.dups.iter().any(|d| d.id == a.id))
                        .count();
                    if keep_stands && !covered(&store, &g.keep, *sub)? {
                        left += 1;
                    }
                    if left == 0 {
                        self.ensure_receipt_not_required(&store, *e)
                            .map_err(|why| {
                                format!(
                                    "not consolidated: entry {e}'s only evidence is a duplicate, and the kept file can't stand in for it ({why})"
                                )
                            })?;
                    }
                }
            }
        }
        let out_groups: Vec<DuplicateGroupOut> = groups
            .iter()
            .map(|g| DuplicateGroupOut {
                sha256: g.sha.clone(),
                keep: g.keep.id,
                withdraw: g.dups.iter().map(|d| d.id).collect(),
                links: g.link.iter().map(|s| subject_out(&store, *s)).collect(),
            })
            .collect();
        let withdrawn = out_groups.iter().flat_map(|g| g.withdraw.iter()).count();
        let digest = self.preview_of(
            &store,
            "books.consolidate_duplicates",
            confirmed,
            params.0.preview.as_deref(),
        )?;
        if !confirmed {
            return Ok(Json(ConsolidateDuplicatesOut {
                status: "preview".into(),
                groups: out_groups,
                withdrawn,
                preview: Some(digest),
            }));
        }
        for g in &groups {
            for sub in &g.link {
                store
                    .link_attachment(g.keep.id, *sub)
                    .map_err(|e| e.to_string())?;
            }
            let reason = format!("duplicate of #{}", g.keep.id);
            for (id, sub) in &g.unlink {
                // A link a previous step took off (it was on the kept file
                // already) isn't there to take off again.
                if store
                    .attachment_links(*id)
                    .map_err(|e| e.to_string())?
                    .contains(sub)
                {
                    store
                        .unlink_attachment(*id, *sub, &reason)
                        .map_err(|e| e.to_string())?;
                }
            }
            for d in &g.dups {
                if d.entry_id.is_some() {
                    store
                        .unlink_receipt(d.id, &reason)
                        .map_err(|e| e.to_string())?;
                }
                store
                    .withdraw_attachment_duplicate(d.id, &reason, g.keep.id)
                    .map_err(|e| e.to_string())?;
            }
        }
        Ok(Json(ConsolidateDuplicatesOut {
            status: "consolidated".into(),
            groups: out_groups,
            withdrawn,
            preview: Some(digest),
        }))
    }
}

/// Every subject a filing is evidence of: the entry it is filed on, and
/// every explicit link.
fn subjects_of(
    store: &Store,
    a: &ledger_store::Attachment,
) -> Result<Vec<ledger_store::Subject>, String> {
    let mut out: Vec<ledger_store::Subject> = a
        .entry_id
        .map(ledger_store::Subject::Entry)
        .into_iter()
        .collect();
    out.extend(store.attachment_links(a.id).map_err(|e| e.to_string())?);
    out.sort();
    out.dedup();
    Ok(out)
}

/// Whether `a` is already evidence of `sub`.
fn covered(
    store: &Store,
    a: &ledger_store::Attachment,
    sub: ledger_store::Subject,
) -> Result<bool, String> {
    if let ledger_store::Subject::Entry(e) = sub
        && a.entry_id == Some(e)
    {
        return Ok(true);
    }
    Ok(store
        .attachment_links(a.id)
        .map_err(|e| e.to_string())?
        .contains(&sub))
}
