//! Bank and credit-card CSV preview and draft import (`books.preview_bank_csv`
//! and `books.import_bank_csv`).
//!
//! ```text
//! GOAL: let an assistant or human preview any bank or card CSV (including
//!       custom columns, split vs signed layouts, date order, and positive-
//!       purchases card inversion), inspect exact kernel totals, category
//!       choices, overlaps and suspicions, and import drafts only when the
//!       plan still matches the books and every flagged issue is resolved.
//! SOURCE: docs/spec/sources/intuit-bank-csv.md; D-46 (uploads only);
//!         BS-entry-3; BS-entry-4; BS-partner-2; WB-partner-15; WB-format-9.
//! INVARIANTS:
//!   1. `books.preview_bank_csv` is strictly read-only: it never consumes an
//!      upload, never links an attachment, and never writes a journal line.
//!   2. Both tools share `plan_bank_csv`, so previewed rows, directions,
//!      descriptions, totals, flags, and digests match what import executes.
//!   3. Rehearsal validates the exact entry description written to the store
//!      (`"Bank import — {description}"`).
//!   4. Paged statements and calls with `columns`, `positive_purchases`,
//!      `row_decisions` or `preview_digest` require the matching digest.
//!      Every import requires zero unresolved flags. Unambiguous legacy
//!      3/4-column calls still work directly for at most one page.
//!   5. Legitimate duplicates are never silently discarded: repeated rows or
//!      overlapping rows are flagged and kept when explicitly marked `import`.
//!   6. A kept row that matches booked entries is resolved only by naming
//!      each one in `accept_entry_ids`. No other decision on the row, and no
//!      earlier acceptance, covers an entry that appeared since.
//!   7. A signed amount column into a liability account always needs an
//!      explicit `positive_purchases`: no count of signs settles it.
//!      Unlabelled splits and Debit/Credit pairs require explicit directions.
//!   8. `source_attachment_id` is a current `import_source` whose recorded
//!      SHA-256 is the upload's.
//!   9. A reversal dated after its original hides neither: both moved money
//!      on their own dates, so a row can match each. Entries of one reversal
//!      chain on one date cancel in pairs unless the statement itself
//!      shows both directions. When it does, compare every movement.
//!  10. Only the masked output of one unfinished review may be reused in
//!      this session. Read the upload again and match its contents, all
//!      options, the book, its head and settings before returning a page.
//!      Import always rebuilds the plan against the locked store.
//! ```

use super::*;
use ledger_import::{
    AmountColumns, BankCsvColumns, BankCsvDirection, BankCsvOptions, DateOrder, ResolvedAmountMode,
    compute_totals, parse_bank_csv_mapped,
};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// Days either side for a match on amount, side and a similar description.
const NEAR_DAYS: i64 = 3;
/// Days either side when the description is the same too.
const SAME_DESCRIPTION_DAYS: i64 = 10;
/// Unaccepted matches listed per row; a further flag counts the rest.
const MATCHES_LISTED: usize = 10;

/// How matches are found, told in every preview.
const MATCHING_NOTE: &str = "We check drafts and posted movements in this account for the same amount. On the same side, we flag any description on the same date, similar descriptions within 3 days, or identical descriptions within 10 days. An opposite direction needs the same date and similar wording. We check payments and later returns separately. Same-day reversals cancel in pairs unless this file shows both directions for that amount and date. Check each possible match. Fees, splits, a different account or changed wording and dates can hide duplicates.";

fn format_entry_description(desc: &str) -> String {
    format!("Bank import — {desc}")
}

fn mask_for_output(text: &str) -> String {
    if ledger_core::settings::holds_printed_tin(text) {
        ledger_core::settings::mask_printed_tins(text).into_owned()
    } else {
        text.to_string()
    }
}

fn normalize_desc(s: &str) -> String {
    let trimmed = s.trim();
    let stripped = trimmed
        .strip_prefix("Bank import — ")
        .or_else(|| trimmed.strip_prefix("Bank import - "))
        .unwrap_or(trimmed);
    stripped
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

fn desc_tokens(norm: &str) -> BTreeSet<String> {
    norm.split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 3 && !w.chars().all(|c| c.is_ascii_digit()))
        .map(str::to_string)
        .collect()
}

/// Both already normalized.
fn descriptions_similar(na: &str, nb: &str) -> bool {
    if na.is_empty() || nb.is_empty() {
        return false;
    }
    na.contains(nb) || nb.contains(na) || !desc_tokens(na).is_disjoint(&desc_tokens(nb))
}

/// What makes two bank rows the same transaction twice: date, signed
/// amount (positive = money in), normalized description.
type RowKey = (chrono::NaiveDate, Decimal, String);

/// One draft or posted line on the bank account.
struct LedgerBankLine {
    entry_id: u64,
    status: &'static str,
    side: Side,
    /// As a bank row of it would read.
    key: RowKey,
}

/// The posted entries whose bank lines a statement may show, whatever was
/// reversed since. A payment returned later moved money twice. On one
/// day a pair usually corrects a mistake. When the statement shows both
/// amounts, keep both for review even if the descriptions are different.
fn posted_movements<'a>(
    ledger: &'a Ledger,
    bank: ledger_core::AccountId,
    rows: &[ledger_import::MappedBankRow],
) -> Vec<&'a JournalEntry> {
    let amounts: HashSet<_> = rows.iter().map(|r| (r.date, r.amount)).collect();
    let both_sides = |entry: &JournalEntry| {
        entry.lines().iter().filter(|l| l.account == bank).any(|l| {
            let v = l.amount.amount;
            amounts.contains(&(entry.date(), v))
                && amounts.contains(&(entry.date(), ledger_core::money::neg(v)))
        })
    };
    let mut movements = Vec::new();
    for original in ledger
        .posted_entries()
        .filter(|e| e.reversal_of().is_none() && e.lines().iter().any(|line| line.account == bank))
    {
        let chain: Vec<&JournalEntry> = ledger
            .reversal_chain(original.id())
            .into_iter()
            .filter_map(|id| ledger.get_entry(id))
            .collect();
        for run in chain.chunk_by(|a, b| a.date() == b.date()) {
            if run.len() > 1 && both_sides(run[0]) {
                movements.extend_from_slice(run);
            } else if !run.len().is_multiple_of(2) {
                movements.push(run[0]);
            }
        }
    }
    movements
}

/// The matches this row answers for. Of `n` identical rows each takes one
/// entry, closest first, and all answer for the entries left over, so every
/// match is shown. A left-over entry that another row of the file is exactly
/// is that row's.
fn matches_of_row<'a>(
    all: &[&'a LedgerBankLine],
    ordinal: usize,
    key: &RowKey,
    file_rows: &HashMap<RowKey, usize>,
) -> Vec<&'a LedgerBankLine> {
    let n = file_rows.get(key).copied().unwrap_or(1);
    let extras = all
        .iter()
        .skip(n)
        .filter(|ex| ex.key == *key || !file_rows.contains_key(&ex.key));
    let mut ids = BTreeSet::new();
    all.get(ordinal)
        .into_iter()
        .chain(extras)
        .filter(|ex| ids.insert(ex.entry_id))
        .copied()
        .collect()
}

fn new_flag(
    code: &str,
    resolved: bool,
    explanation: String,
    how_to_resolve: impl Into<String>,
) -> BankCsvFlagOut {
    BankCsvFlagOut {
        code: code.into(),
        blocking: true,
        resolved,
        explanation,
        how_to_resolve: how_to_resolve.into(),
        related_entry_id: None,
        related_entry_status: None,
        related_entry_date: None,
        related_source_rows: Vec::new(),
    }
}

/// The unresolved flags, in words.
fn unresolved(prefix: &str, flags: &[BankCsvFlagOut]) -> Vec<String> {
    flags
        .iter()
        .filter(|f| !f.resolved)
        .map(|f| format!("{prefix}{}. {}", f.explanation, f.how_to_resolve))
        .collect()
}

fn parse_date_order(raw: Option<&str>) -> Result<Option<DateOrder>, String> {
    match raw {
        None => Ok(None),
        Some("month_first") => Ok(Some(DateOrder::MonthFirst)),
        Some("day_first") => Ok(Some(DateOrder::DayFirst)),
        Some(other) => Err(format!(
            "date_order must be \"month_first\" or \"day_first\", got {other:?}"
        )),
    }
}

fn build_columns(
    cols: &BankCsvColumnsIn,
    positive_purchases: Option<bool>,
) -> Result<BankCsvColumns, String> {
    let has_signed = cols.amount.is_some();
    let has_out = cols.money_out.is_some();
    let has_in = cols.money_in.is_some();
    let amount = match (has_signed, has_out, has_in) {
        (true, false, false) => AmountColumns::Signed {
            column: cols.amount.clone().unwrap_or_default(),
            positive_purchases: positive_purchases.unwrap_or(false),
        },
        (false, true, true) => {
            if positive_purchases == Some(true) {
                return Err(
                    "positive_purchases applies only to a single signed amount column, not split money_out/money_in columns"
                        .into(),
                );
            }
            AmountColumns::Split {
                money_out: cols.money_out.clone().unwrap_or_default(),
                money_in: cols.money_in.clone().unwrap_or_default(),
            }
        }
        (true, _, _) => {
            return Err(
                "columns must specify either amount (signed) or money_out and money_in (split), not both"
                    .into(),
            );
        }
        (false, true, false) | (false, false, true) => {
            return Err("split amount columns require both money_out and money_in".into());
        }
        (false, false, false) => {
            return Err(
                "columns must specify either amount (signed) or both money_out and money_in (split)"
                    .into(),
            );
        }
    };
    Ok(BankCsvColumns {
        date: cols.date.clone(),
        description: cols.description.clone(),
        amount,
        has_header: cols.has_header,
        extra_columns: cols.extra_columns.clone(),
    })
}

fn side_str(side: Side) -> &'static str {
    match side {
        Side::Debit => "debit",
        Side::Credit => "credit",
    }
}

fn account_type_str(t: ledger_core::AccountType) -> &'static str {
    match t {
        ledger_core::AccountType::Asset => "asset",
        ledger_core::AccountType::Liability => "liability",
        ledger_core::AccountType::Equity => "equity",
        ledger_core::AccountType::Revenue => "revenue",
        ledger_core::AccountType::Expense => "expense",
    }
}

fn date_order_str(order: DateOrder) -> &'static str {
    match order {
        DateOrder::MonthFirst => "month_first",
        DateOrder::DayFirst => "day_first",
    }
}

/// Shared planning input for both `books.preview_bank_csv` and `books.import_bank_csv`.
#[derive(serde::Serialize)]
struct PlanRequest<'a> {
    bank_account_code: &'a str,
    default_offset_code: &'a str,
    rules: &'a HashMap<String, String>,
    date_order: Option<&'a str>,
    columns: Option<&'a BankCsvColumnsIn>,
    positive_purchases: Option<bool>,
    row_decisions: &'a [BankCsvRowDecisionIn],
    source_attachment_id: Option<u64>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RowAction {
    Import,
    Skip,
}

impl RowAction {
    fn as_str(self) -> &'static str {
        match self {
            RowAction::Import => "import",
            RowAction::Skip => "skip",
        }
    }
}

struct PlannedDecision {
    action: RowAction,
    offset: Option<(ledger_core::AccountId, String)>,
    description: Option<String>,
    accept_entry_ids: BTreeSet<u64>,
}

struct PlannedRow {
    source_row: u64,
    date: chrono::NaiveDate,
    description: String,
    entry_description: String,
    amount: Decimal,
    bank_side: Side,
    offset_id: ledger_core::AccountId,
    offset_code: String,
    offset_side: Side,
    action: RowAction,
    rehearsal_error: Option<String>,
    out: BankCsvPreviewRowOut,
}

struct BankCsvPlan {
    bank_id: ledger_core::AccountId,
    link_source: bool,
    preview_digest: String,
    unresolved_count: usize,
    unresolved_summary: Vec<String>,
    import_money_in: Decimal,
    import_money_out: Decimal,
    import_net: Decimal,
    rows: Vec<PlannedRow>,
    preview: PreviewBankCsvOut,
    masked_count: usize,
    masked_out: Vec<MaskedCellOut>,
    masked_note: Option<String>,
}

fn plan_bank_csv(store: &Store, csv: &str, req: &PlanRequest<'_>) -> Result<BankCsvPlan, String> {
    let order = parse_date_order(req.date_order)?;
    let parsed_cols = req
        .columns
        .map(|c| build_columns(c, req.positive_purchases))
        .transpose()?;
    let opts = BankCsvOptions {
        date_order: order,
        columns: parsed_cols,
        positive_purchases: req.positive_purchases,
    };
    let parsed = parse_bank_csv_mapped(csv, &opts).map_err(|e| e.to_string())?;

    let bank = store
        .ledger()
        .chart()
        .find_by_code(req.bank_account_code)
        .map(|a| (a.id, a.code.clone(), a.account_type))
        .ok_or_else(|| format!("unknown bank account code: {}", req.bank_account_code))?;

    let upload_sha256 = ledger_store::journal::sha256_hex(csv.as_bytes());
    let link_source = match req.source_attachment_id {
        None => false,
        Some(att) => {
            let a = find_attachment(store, att)?;
            if a.withdrawn_at.is_some() {
                return Err(format!("attachment {att} is withdrawn"));
            }
            if a.category != "import_source" {
                return Err(format!(
                    "source_attachment_id {att} is filed as {:?}, not \"import_source\": give this CSV filed with books.file_document category import_source, or leave source_attachment_id out (a file is kept once, under one category)",
                    a.category
                ));
            }
            if a.blob_sha != upload_sha256 {
                return Err(format!(
                    "source_attachment_id {att} is not the uploaded file: their SHA-256 differ. Give the import_source filed from these exact bytes (books.find_attachment with sha256 {upload_sha256}), or leave source_attachment_id out"
                ));
            }
            !store
                .attachment_links(att)
                .map_err(|e| e.to_string())?
                .contains(&ledger_store::Subject::Account(bank.0))
        }
    };

    let default_offset = store
        .ledger()
        .chart()
        .find_by_code(req.default_offset_code)
        .map(|a| (a.id, a.code.clone()))
        .ok_or_else(|| format!("unknown offset account code: {}", req.default_offset_code))?;

    // Resolve and sort categorization rules upfront.
    let mut rules: Vec<(String, String, (ledger_core::AccountId, String))> = Vec::new();
    for (pattern, code) in req.rules {
        let (id, c) = store
            .ledger()
            .chart()
            .find_by_code(code)
            .map(|a| (a.id, a.code.clone()))
            .ok_or_else(|| format!("unknown rule account code: {code}"))?;
        rules.push((pattern.to_lowercase(), pattern.clone(), (id, c)));
    }
    rules.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));

    // Validate and index per-row decisions against parsed source_row numbers.
    let valid_source_rows: HashSet<u64> = parsed.rows.iter().map(|r| r.source_row).collect();
    let mut decisions: BTreeMap<u64, PlannedDecision> = BTreeMap::new();
    for d in req.row_decisions {
        if !valid_source_rows.contains(&d.source_row) {
            return Err(format!(
                "row_decisions names source_row {}, which does not match any transaction row in the CSV",
                d.source_row
            ));
        }
        let action = match d.action.as_str() {
            "import" => RowAction::Import,
            "skip" => RowAction::Skip,
            other => {
                return Err(format!(
                    "row_decisions action for source_row {} must be \"import\" or \"skip\", got {other:?}",
                    d.source_row
                ));
            }
        };
        if action == RowAction::Skip
            && (d.offset_account_code.is_some()
                || d.description.is_some()
                || !d.accept_entry_ids.is_empty())
        {
            return Err(format!(
                "row_decisions for source_row {} cannot set offset_account_code, description or accept_entry_ids when action is \"skip\"",
                d.source_row
            ));
        }
        let offset = match &d.offset_account_code {
            None => None,
            Some(code) => {
                let found = store
                    .ledger()
                    .chart()
                    .find_by_code(code)
                    .map(|a| (a.id, a.code.clone()))
                    .ok_or_else(|| {
                        format!(
                            "unknown offset_account_code {code:?} in row_decisions for source_row {}",
                            d.source_row
                        )
                    })?;
                Some(found)
            }
        };
        let description = match &d.description {
            None => None,
            Some(text) => {
                let trimmed = text.trim();
                if trimmed.is_empty() {
                    return Err(format!(
                        "row_decisions description override for source_row {} must not be empty",
                        d.source_row
                    ));
                }
                Some(trimmed.to_string())
            }
        };
        if decisions
            .insert(
                d.source_row,
                PlannedDecision {
                    action,
                    offset,
                    description,
                    accept_entry_ids: d.accept_entry_ids.iter().copied().collect(),
                },
            )
            .is_some()
        {
            return Err(format!(
                "row_decisions lists source_row {} more than once",
                d.source_row
            ));
        }
    }

    // Collect the drafts and posted movements touching `bank_id`.
    let base = store.ledger().base_currency();
    let ledger = store.ledger();
    // Searched by amount and date window.
    let mut existing_lines: BTreeMap<_, Vec<LedgerBankLine>> = BTreeMap::new();
    let drafts = ledger.drafts().into_iter().map(|e| (e, "draft"));
    let posted = posted_movements(ledger, bank.0, &parsed.rows)
        .into_iter()
        .map(|e| (e, "posted"));
    for (e, status) in drafts.chain(posted) {
        for line in e.lines() {
            if line.account == bank.0 && line.amount.currency == base {
                existing_lines
                    .entry((line.amount.amount, e.date()))
                    .or_default()
                    .push(LedgerBankLine {
                        entry_id: e.id(),
                        status,
                        side: line.side,
                        key: (
                            e.date(),
                            ledger_core::money::on_side(Side::Debit, line.side, line.amount.amount),
                            normalize_desc(e.description()),
                        ),
                    });
            }
        }
    }

    // File-level flags.
    let mut file_flags: Vec<BankCsvFlagOut> = Vec::new();
    // The bank's credit can mean a deposit. QuickBooks labels a
    // withdrawal Credit. A headerless fourth column could even be
    // a memo. Keep the positional preview but require a direction.
    if !parsed.mapping.explicit_columns
        && !parsed.rows.is_empty()
        && let ResolvedAmountMode::Split {
            money_out_header, ..
        } = &parsed.mapping.amount
        && money_out_header
            .as_deref()
            .is_none_or(|h| h.eq_ignore_ascii_case("credit") || h.eq_ignore_ascii_case("debit"))
    {
        file_flags.push(new_flag(
            "confirm_split_columns",
            false,
            "This preview assumes money out in column 3 and money in in column 4. The headings do not settle which is which. Confirm money_out and money_in against a known purchase or deposit.".into(),
            "Pass columns with date, description, money_out and money_in by name or position. For an amount and a memo map amount instead.",
        ));
    }
    if parsed.suspected_swapped_split_headers {
        file_flags.push(new_flag(
            "possible_swapped_split_headers",
            false,
            "the 4-column CSV headers look reversed (money in third, money out fourth), while QuickBooks 4-column position reads column 3 as money out and column 4 as money in".into(),
            "Pass columns naming the date, description, money_out and money_in columns",
        ));
    }

    if bank.2 == ledger_core::AccountType::Liability
        && matches!(parsed.mapping.amount, ResolvedAmountMode::Signed { .. })
        && req.positive_purchases.is_none()
        && !parsed.rows.is_empty()
    {
        let positive = parsed
            .rows
            .iter()
            .filter(|r| r.direction == BankCsvDirection::In)
            .count();
        file_flags.push(new_flag(
            "possible_inverted_card_signs",
            false,
            format!(
                "account {} is a liability (a card or loan) and this file has one signed amount column, {positive} positive and {} negative. Some exports write purchases as positive, others as negative, and the count of each doesn't say which",
                bank.1,
                parsed.rows.len().saturating_sub(positive)
            ),
            "Find a row known to be a purchase or a payment. Pass positive_purchases=true if purchases are positive in this file, positive_purchases=false if they are negative, and check the directions in the new preview",
        ));
    }
    let mut unresolved_summary = unresolved("file: ", &file_flags);

    // Plan each row, detect overlaps/suspicions, and rehearse exact entry descriptions.
    let mut scratch = store.ledger().clone();
    let mut planned_rows: Vec<PlannedRow> = Vec::with_capacity(parsed.rows.len());
    let mut file_rows: HashMap<RowKey, usize> = HashMap::new();
    for r in &parsed.rows {
        *file_rows
            .entry((r.date, r.amount, normalize_desc(&r.description)))
            .or_default() += 1;
    }
    let mut seen: HashMap<RowKey, (u64, usize)> = HashMap::new();
    let mut overlap_count: usize = 0;
    let mut ambiguous_count: usize = 0;
    let mut unmatched_count: usize = 0;
    let mut import_count: usize = 0;
    let mut skip_count: usize = 0;

    for row in &parsed.rows {
        let decision = decisions.get(&row.source_row);
        let action = decision.map_or(RowAction::Import, |d| d.action);
        let explicit = decision.is_some();
        let effective_desc = decision
            .and_then(|d| d.description.clone())
            .unwrap_or_else(|| row.description.clone());
        let entry_description = format_entry_description(&effective_desc);

        // Categorize using raw bank description (`as_written`), unless overridden.
        let desc_lower = row.as_written.to_lowercase();
        let matched_rules: Vec<&(String, String, (ledger_core::AccountId, String))> = rules
            .iter()
            .filter(|(pat, _, _)| desc_lower.contains(pat.as_str()))
            .collect();
        let max_len = matched_rules.first().map_or(0, |(pat, _, _)| pat.len());
        let top_rules: Vec<&(String, String, (ledger_core::AccountId, String))> = matched_rules
            .into_iter()
            .take_while(|(pat, _, _)| pat.len() == max_len)
            .collect();
        let distinct_accounts: BTreeSet<ledger_core::AccountId> =
            top_rules.iter().map(|(_, _, (id, _))| *id).collect();
        let has_rule_tie = distinct_accounts.len() > 1;

        let (offset, category_source, matched_rule, competing_rules) =
            if let Some(ov) = decision.and_then(|d| d.offset.clone()) {
                (ov, "override", None, Vec::new())
            } else if top_rules.is_empty() {
                (default_offset.clone(), "default", None, Vec::new())
            } else if has_rule_tie {
                let competing = top_rules
                    .iter()
                    .map(|(_, raw_pat, (_, code))| CompetingRuleOut {
                        pattern: mask_for_output(raw_pat),
                        account_code: code.clone(),
                    })
                    .collect();
                (top_rules[0].2.clone(), "ambiguous_rule", None, competing)
            } else {
                (
                    top_rules[0].2.clone(),
                    "rule",
                    Some(mask_for_output(&top_rules[0].1)),
                    Vec::new(),
                )
            };

        let (bank_side, offset_side) = if row.amount > Decimal::ZERO {
            (Side::Debit, Side::Credit)
        } else {
            (Side::Credit, Side::Debit)
        };
        let abs_amount = row.amount.abs();

        let mut flags: Vec<BankCsvFlagOut> = Vec::new();
        let mut row_has_overlap = false;
        let mut row_has_ambiguity = false;

        let key: RowKey = (row.date, row.amount, normalize_desc(&row.description));
        let (first, count) = seen.entry(key.clone()).or_insert((row.source_row, 0usize));
        let ordinal = *count;
        *count += 1;

        // Compare the bank's own description: editing the draft's must not
        // hide an overlap.
        let range = chrono::Days::new(SAME_DESCRIPTION_DAYS.unsigned_abs());
        let start = row
            .date
            .checked_sub_days(range)
            .unwrap_or(chrono::NaiveDate::MIN);
        let end = row
            .date
            .checked_add_days(range)
            .unwrap_or(chrono::NaiveDate::MAX);
        let days = |ex: &LedgerBankLine| (ex.key.0 - row.date).num_days().abs();
        let mut same: Vec<&LedgerBankLine> = Vec::new();
        let mut opposite: Vec<&LedgerBankLine> = Vec::new();
        for ex in existing_lines
            .range((abs_amount, start)..=(abs_amount, end))
            .flat_map(|(_, lines)| lines)
        {
            let apart = days(ex);
            let similar = || descriptions_similar(&ex.key.2, &key.2);
            if ex.side != bank_side {
                if apart == 0 && similar() {
                    opposite.push(ex);
                }
            } else if apart == 0
                || (apart <= NEAR_DAYS && similar())
                // Further out, an entry that is exactly another row of this
                // file (last week's same charge) is that row's.
                || (!key.2.is_empty()
                    && ex.key.2 == key.2
                    && !file_rows.contains_key(&ex.key))
            {
                same.push(ex);
            }
        }
        // Closest first: the same transaction, then near, then the wider window.
        same.sort_by_key(|ex| (ex.key != key, days(ex), ex.entry_id));

        let accepted = decision.map(|d| &d.accept_entry_ids);
        let is_accepted = |id: u64| accepted.is_some_and(|ids| ids.contains(&id));
        let mut unlisted = 0usize;
        let mut listed = 0usize;
        for (ex, inverted) in matches_of_row(&same, ordinal, &key, &file_rows)
            .into_iter()
            .map(|ex| (ex, false))
            .chain(
                matches_of_row(&opposite, ordinal, &key, &file_rows)
                    .into_iter()
                    .map(|ex| (ex, true)),
            )
        {
            if inverted {
                row_has_ambiguity = true;
            } else {
                row_has_overlap = true;
            }
            let id = ex.entry_id;
            if !is_accepted(id) {
                if listed == MATCHES_LISTED {
                    unlisted += 1;
                    continue;
                }
                listed += 1;
            }
            let on = ex.key.0;
            let when = match days(ex) {
                0 => format!("the same date {on}"),
                1 => format!("{on}, 1 day apart"),
                n => format!("{on}, {n} days apart"),
            };
            let words = if !key.2.is_empty() && ex.key.2 == key.2 {
                "the same description"
            } else if descriptions_similar(&ex.key.2, &key.2) {
                "a similar description"
            } else {
                "a different description"
            };
            let mut flag = if inverted {
                new_flag(
                    "opposite_direction_overlap",
                    action == RowAction::Skip || is_accepted(id),
                    format!(
                        "row {} for {} matches {} entry #{id} with the opposite side: {when}, {words}. The signs may be inverted, or one may refund the other",
                        row.source_row,
                        money(row.amount),
                        ex.status,
                    ),
                    format!(
                        "Check the direction first (positive_purchases or columns). If it is right, compare the row with books.get_entry #{id}: row_decisions action \"skip\" leaves the row out, action \"import\" with {id} in accept_entry_ids keeps both"
                    ),
                )
            } else {
                new_flag(
                    if ex.status == "draft" {
                        "existing_draft"
                    } else {
                        "existing_posted"
                    },
                    action == RowAction::Skip || is_accepted(id),
                    format!(
                        "row {} may already be {} entry #{id} on account {}: same side and amount {}, {when}, {words}",
                        row.source_row,
                        ex.status,
                        bank.1,
                        money(row.amount)
                    ),
                    format!(
                        "Compare the row with books.get_entry #{id}. The same transaction: row_decisions action \"skip\". Separate transactions: action \"import\" with {id} in accept_entry_ids. Ask the human when the records don't settle it"
                    ),
                )
            };
            flag.related_entry_id = Some(id);
            flag.related_entry_status = Some(ex.status.into());
            flag.related_entry_date = Some(on.to_string());
            flags.push(flag);
        }
        if unlisted > 0 {
            flags.push(new_flag(
                "more_matches",
                action == RowAction::Skip,
                format!(
                    "row {} matches {unlisted} further entries not listed here",
                    row.source_row
                ),
                "Compare the listed entries first: one may be this transaction, and then the row is skipped. Each one accepted as separate makes room to list another in the next preview",
            ));
        }
        for id in accepted.into_iter().flatten() {
            if !same.iter().chain(&opposite).any(|ex| ex.entry_id == *id) {
                let mut flag = new_flag(
                    "accepted_entry_not_matched",
                    false,
                    format!(
                        "row_decisions for row {} accepts entry #{id}, which is not a current match for that row",
                        row.source_row
                    ),
                    format!(
                        "Take {id} out of accept_entry_ids, and decide again on the matches shown for this row"
                    ),
                );
                flag.related_entry_id = Some(*id);
                flags.push(flag);
            }
        }

        // Cite the first occurrence only, keeping the preview linear in size.
        if ordinal > 0 {
            row_has_overlap = true;
            let mut flag = new_flag(
                "repeated_source_row",
                explicit,
                format!(
                    "row {} repeats CSV row {first} (same date {}, amount {}, and description)",
                    row.source_row,
                    row.date,
                    money(row.amount)
                ),
                "Pass row_decisions action \"skip\" if the file lists one transaction twice, or action \"import\" if there were two",
            );
            flag.related_source_rows = vec![*first];
            flags.push(flag);
        }

        // 3. Ambiguous rule tie (must be resolved by offset_account_code override or skip).
        if category_source == "ambiguous_rule" {
            row_has_ambiguity = true;
            let choices: Vec<String> = competing_rules
                .iter()
                .map(|c| format!("{:?} -> {}", c.pattern, c.account_code))
                .collect();
            flags.push(new_flag(
                "ambiguous_rule",
                action == RowAction::Skip,
                format!(
                    "row {} matched competing equal-length rules ({})",
                    row.source_row,
                    choices.join(", ")
                ),
                "Pass row_decisions with offset_account_code for the right account, or action \"skip\"",
            ));
        }

        // 4. Self-offset (debit and credit on the same account).
        if offset.0 == bank.0 {
            row_has_ambiguity = true;
            flags.push(new_flag(
                "self_offset",
                action == RowAction::Skip,
                format!(
                    "row {} offsets bank account {} against itself",
                    row.source_row, bank.1
                ),
                "Pass row_decisions with another offset_account_code, or action \"skip\"",
            ));
        }

        // 5. Blank description.
        if effective_desc.trim().is_empty() {
            row_has_ambiguity = true;
            flags.push(new_flag(
                "blank_description",
                explicit,
                format!("row {} has an empty description", row.source_row),
                "Pass row_decisions with a description, action \"skip\", or action \"import\" to keep it blank",
            ));
        }

        // 6. Rehearse the exact entry description written (`"Bank import — {desc}"`) on scratch ledger.
        let mut rehearsal_error = None;
        if action == RowAction::Import {
            let amt = Money::new(abs_amount, base);
            let res = scratch
                .try_create_entry(row.date, &entry_description)
                .and_then(|e| scratch.add_line(e, bank.0, bank_side, amt).map(|()| e))
                .and_then(|e| scratch.add_line(e, offset.0, offset_side, amt));
            if let Err(err) = res {
                let is_closed = matches!(err, ledger_core::LedgerError::ClosedPeriod(_, _));
                let err_msg = err.to_string();
                rehearsal_error = Some(err_msg.clone());
                flags.push(new_flag(
                    if is_closed {
                        "closed_period"
                    } else {
                        "rehearsal_error"
                    },
                    false,
                    format!("row {} cannot be drafted: {err_msg}", row.source_row),
                    if is_closed {
                        "Pass row_decisions action \"skip\", and ask the human how to record a transaction dated in a closed period"
                    } else {
                        "Correct what the message names, or pass row_decisions action \"skip\""
                    },
                ));
            }
        }
        unresolved_summary.extend(unresolved("", &flags));

        if row_has_overlap {
            overlap_count = overlap_count.saturating_add(1);
        }
        if row_has_ambiguity {
            ambiguous_count = ambiguous_count.saturating_add(1);
        }
        match action {
            RowAction::Import => {
                import_count = import_count.saturating_add(1);
                if category_source == "default" {
                    unmatched_count = unmatched_count.saturating_add(1);
                }
            }
            RowAction::Skip => {
                skip_count = skip_count.saturating_add(1);
            }
        }

        let out = BankCsvPreviewRowOut {
            source_row: row.source_row,
            date: row.date.to_string(),
            description: effective_desc.clone(),
            entry_description: entry_description.clone(),
            amount: money(row.amount),
            direction: row.direction.as_str().into(),
            bank_side: side_str(bank_side).into(),
            offset_account: offset.1.clone(),
            offset_side: side_str(offset_side).into(),
            category_source: category_source.into(),
            matched_rule,
            competing_rules,
            action: action.as_str().into(),
            decision_source: if explicit { "explicit" } else { "default" }.into(),
            extra: row.extra.clone(),
            flags,
            rehearsal_error: rehearsal_error.clone(),
        };

        planned_rows.push(PlannedRow {
            source_row: row.source_row,
            date: row.date,
            description: effective_desc,
            entry_description,
            amount: row.amount,
            bank_side,
            offset_id: offset.0,
            offset_code: offset.1,
            offset_side,
            action,
            rehearsal_error,
            out,
        });
    }

    let unresolved_count = unresolved_summary.len();

    // Compute exact totals of kept rows through core money/kernel only.
    let import_totals = compute_totals(
        planned_rows
            .iter()
            .filter(|r| r.action == RowAction::Import)
            .map(|r| r.amount),
    )
    .map_err(|e| e.to_string())?;

    // Build masked cell summary (preserving exact existing masked_note wording).
    let desc_masked_count: usize = parsed
        .masked
        .iter()
        .fold(0, |n: usize, m| n.saturating_add(m.numbers));
    let extra_masked_count: usize = parsed
        .extra_masked
        .iter()
        .fold(0, |n: usize, m| n.saturating_add(m.numbers));
    let masked_count = desc_masked_count.saturating_add(extra_masked_count);
    let mut masked_out: Vec<MaskedCellOut> = parsed
        .masked
        .iter()
        .map(|m| MaskedCellOut {
            row: m.line,
            column: m.column.to_string(),
            numbers: m.numbers,
        })
        .collect();
    for em in &parsed.extra_masked {
        masked_out.push(MaskedCellOut {
            row: em.line,
            column: em.column.clone(),
            numbers: em.numbers,
        });
    }
    let masked_note = if desc_masked_count > 0 {
        let lines: Vec<String> = parsed.masked.iter().map(|m| m.line.to_string()).collect();
        let mut note = format!(
            "{desc_masked_count} value{} in the Description column read as a tax id (nine digits standing alone, or an SSN's or an EIN's shape) and {} kept masked to the last four digits, on line{} {}. A bank's description is not typed by a person and often carries a nine-digit reference, so the file was not refused; a tax id is stored only with books.set_tin or a W-9 (books.set_w9)",
            if desc_masked_count == 1 { "" } else { "s" },
            if desc_masked_count == 1 {
                "was"
            } else {
                "were"
            },
            if lines.len() == 1 { "" } else { "s" },
            lines.join(", ")
        );
        if extra_masked_count > 0 {
            note.push_str(&format!(
                " ({extra_masked_count} additional value{} in header/extra columns also masked)",
                if extra_masked_count == 1 { "" } else { "s" }
            ));
        }
        Some(note)
    } else if extra_masked_count > 0 {
        Some(format!(
            "{extra_masked_count} value{} in header/extra columns read as a tax id and {} kept masked to the last four digits; a tax id is stored only with books.set_tin or a W-9 (books.set_w9)",
            if extra_masked_count == 1 { "" } else { "s" },
            if extra_masked_count == 1 {
                "was"
            } else {
                "were"
            }
        ))
    } else {
        None
    };

    // Build canonical preview digest covering upload bytes, books head/settings,
    // options, decisions, planned rows, and unresolved count.
    let sorted_rules: BTreeMap<&str, &str> = req
        .rules
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    let canonical_decisions: Vec<serde_json::Value> = decisions
        .iter()
        .map(|(row, d)| {
            serde_json::json!({
                "source_row": row,
                "action": d.action.as_str(),
                "offset_account_id": d.offset.as_ref().map(|(id, _)| *id),
                "description": d.description,
                "accept_entry_ids": d.accept_entry_ids,
            })
        })
        .collect();
    let digest_rows: Vec<serde_json::Value> = planned_rows
        .iter()
        .map(|r| {
            serde_json::json!({
                "source_row": r.source_row,
                "date": r.date.to_string(),
                "entry_description": r.entry_description,
                "amount": money(r.amount),
                "bank_side": side_str(r.bank_side),
                "offset_id": r.offset_id,
                "action": r.action.as_str(),
                "rehearsal_error": r.rehearsal_error,
            })
        })
        .collect();
    let digest_payload = serde_json::json!({
        "tool": "books.import_bank_csv",
        "upload_sha256": upload_sha256,
        "books_id": store.books_id(),
        "head": store.head(),
        "settings_seq": store.ledger().settings().last_seq(),
        "bank_account_id": bank.0,
        "bank_account_code": bank.1,
        "default_offset_id": default_offset.0,
        "default_offset_code": default_offset.1,
        "source_attachment_id": req.source_attachment_id,
        "source_would_link": link_source,
        "date_order": date_order_str(parsed.mapping.date_order),
        "positive_purchases": req.positive_purchases,
        "columns": req.columns,
        "rules": sorted_rules,
        "row_decisions": canonical_decisions,
        "planned_rows": digest_rows,
        "unresolved_count": unresolved_count,
    });
    let preview_digest = Preview::of(&digest_payload);

    let (
        amount_mode,
        amount_column,
        amount_header,
        positive_purchases_resolved,
        money_out_column,
        money_out_header,
        money_in_column,
        money_in_header,
    ) = match &parsed.mapping.amount {
        ResolvedAmountMode::Signed {
            column,
            header,
            positive_purchases,
        } => (
            "signed".to_string(),
            Some(*column),
            header.clone(),
            *positive_purchases,
            None,
            None,
            None,
            None,
        ),
        ResolvedAmountMode::Split {
            money_out_column,
            money_out_header,
            money_in_column,
            money_in_header,
        } => (
            "split".to_string(),
            None,
            None,
            false,
            Some(*money_out_column),
            money_out_header.clone(),
            Some(*money_in_column),
            money_in_header.clone(),
        ),
    };

    let mapping_out = BankCsvResolvedMappingOut {
        date_column: parsed.mapping.date_column,
        date_header: parsed.mapping.date_header,
        description_column: parsed.mapping.description_column,
        description_header: parsed.mapping.description_header,
        amount_mode,
        amount_column,
        amount_header,
        positive_purchases: positive_purchases_resolved,
        money_out_column,
        money_out_header,
        money_in_column,
        money_in_header,
        extra_columns: parsed
            .mapping
            .extra_columns
            .into_iter()
            .map(|e| BankCsvExtraColumnOut {
                column: e.column,
                label: e.label,
            })
            .collect(),
        date_order: date_order_str(parsed.mapping.date_order).into(),
        has_header: parsed.mapping.has_header,
        explicit_columns: parsed.mapping.explicit_columns,
    };

    let summary_out = BankCsvSummaryOut {
        total_rows: planned_rows.len(),
        import_count,
        skip_count,
        skipped_zero_rows: parsed.skipped_zero_rows,
        money_in_total: money(import_totals.money_in),
        money_out_total: money(import_totals.money_out),
        net_total: money(import_totals.net),
        source_money_in_total: money(parsed.totals.money_in),
        source_money_out_total: money(parsed.totals.money_out),
        source_net_total: money(parsed.totals.net),
        overlap_count,
        ambiguous_count,
        unmatched_count,
        unresolved_count,
    };

    // The rows stay in the plan; the caller fills `preview.rows` with the ones it returns.
    let preview = PreviewBankCsvOut {
        preview_digest: Some(preview_digest.clone()),
        ready_to_import: unresolved_count == 0,
        bank_account_code: bank.1,
        bank_account_type: account_type_str(bank.2).into(),
        currency: base.code().into(),
        headers: parsed.headers,
        column_count: parsed.column_count,
        mapping: mapping_out,
        summary: summary_out,
        file_flags,
        matching_note: MATCHING_NOTE.into(),
        rows: Vec::new(),
        page: None,
        source_attachment_id: req.source_attachment_id,
        source_would_link: link_source,
        masked_count,
        masked: masked_out
            .iter()
            .map(|m| MaskedCellOut {
                row: m.row,
                column: m.column.clone(),
                numbers: m.numbers,
            })
            .collect(),
        masked_note: masked_note.clone(),
    };

    Ok(BankCsvPlan {
        bank_id: bank.0,
        link_source,
        preview_digest,
        unresolved_count,
        unresolved_summary,
        import_money_in: import_totals.money_in,
        import_money_out: import_totals.money_out,
        import_net: import_totals.net,
        rows: planned_rows,
        preview,
        masked_count,
        masked_out,
        masked_note,
    })
}

/// Rows per page of a large or filtered preview.
const PREVIEW_PAGE_ROWS: usize = 25;

/// The cursor's seal: it binds the whole plan's digest, the offset and the
/// filter, and reveals none of them but the offset and the filter.
fn cursor_seal(digest: &str, offset: usize, unresolved_only: bool) -> String {
    let seal = Preview::of(&serde_json::json!({
        "tool": "books.preview_bank_csv.cursor",
        "preview_digest": digest,
        "offset": offset,
        "unresolved_only": unresolved_only,
    }));
    seal[..32].to_string()
}

fn filter_char(unresolved_only: bool) -> char {
    if unresolved_only { 'u' } else { 'a' }
}

/// Opens a cursor against this plan: the offset it names, in this view.
fn open_cursor(
    cursor: &str,
    digest: &str,
    unresolved_only: bool,
    view: usize,
) -> Result<usize, String> {
    let bad = || {
        "cursor is not one that books.preview_bank_csv gave: preview again from the first page, without cursor".to_string()
    };
    let mut parts = cursor.split('.');
    let (Some(off), Some(filter), Some(seal), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(bad());
    };
    let offset: usize = off.parse().map_err(|_| bad())?;
    let cursor_only = match filter {
        "u" => true,
        "a" => false,
        _ => return Err(bad()),
    };
    if offset.to_string() != off || offset == 0 || !offset.is_multiple_of(PREVIEW_PAGE_ROWS) {
        return Err(bad());
    }
    if cursor_only != unresolved_only || seal != cursor_seal(digest, offset, cursor_only) {
        return Err(stale_preview_err(
            "this cursor is for another file, books, rules, decisions or view than this call: its books, upload, mapping, rules, row_decisions or unresolved_only changed since it was given. Preview again from the first page, without cursor".into(),
        ));
    }
    if offset >= view {
        return Err(bad());
    }
    Ok(offset)
}

/// Only the public view survives a page boundary. No raw CSV, rules,
/// internal draft plan or upload claim is kept. A miss, including a
/// different session, costs a replan and cannot make a cursor valid.
pub(super) struct Review {
    key: String,
    header: PreviewBankCsvOut,
    rows: Vec<BankCsvPreviewRowOut>,
}

impl Review {
    fn new(key: String, plan: BankCsvPlan) -> Self {
        Self {
            key,
            header: plan.preview,
            rows: plan.rows.into_iter().map(|r| r.out).collect(),
        }
    }

    // Bound both the row count and serialized output, including large
    // extra cells and repeated flags. Stop counting when it won't fit.
    fn fits(&self) -> bool {
        struct Budget(usize);
        impl std::io::Write for Budget {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.0 = self
                    .0
                    .checked_sub(bytes.len())
                    .ok_or(std::io::ErrorKind::FileTooLarge)?;
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        self.rows.len() <= 10_000
            && serde_json::to_writer(Budget(8 * 1024 * 1024), &(&self.header, &self.rows)).is_ok()
    }
}

/// One page of the plan's review. A preview of no more than a page, unfiltered
/// and without cursor, is returned whole, as it always was. Summary, flags and
/// masked notes are always the whole plan's; only the last page of the
/// unfiltered review carries `preview_digest` and may say `ready_to_import`.
fn page_preview(
    review: &Review,
    cursor: Option<&str>,
    only: bool,
) -> Result<PreviewBankCsvOut, String> {
    let mut out = review.header.clone();
    if cursor.is_none() && !only && review.rows.len() <= PREVIEW_PAGE_ROWS {
        out.rows = review.rows.clone();
        return Ok(out);
    }
    let digest = out
        .preview_digest
        .as_deref()
        .expect("full review has a digest");
    let view: Vec<_> = review
        .rows
        .iter()
        .filter(|r| !only || r.flags.iter().any(|f| f.blocking && !f.resolved))
        .collect();
    let offset = match cursor {
        Some(c) => open_cursor(c, digest, only, view.len())?,
        None => 0,
    };
    let end = view.len().min(offset + PREVIEW_PAGE_ROWS);
    out.rows = view[offset..end].iter().copied().cloned().collect();
    // Thousands of masked descriptions otherwise repeat the full
    // statement's row index and its long explanation on every page.
    if out.masked.len() > PREVIEW_PAGE_ROWS {
        let visible: HashSet<_> = out.rows.iter().map(|r| r.source_row).collect();
        let first = review.rows.first().map(|r| r.source_row);
        out.masked
            .retain(|m| first.is_some_and(|line| m.row < line) || visible.contains(&m.row));
        out.masked_note = Some(format!(
            "The file has {} values that look like tax IDs, masked to the last four digits. This page lists masked cells for the headers and the rows shown.",
            out.masked_count
        ));
    }
    let next_cursor = (end < view.len()).then(|| {
        format!(
            "{end}.{}.{}",
            filter_char(only),
            cursor_seal(digest, end, only)
        )
    });
    let last_of_full_review = !only && next_cursor.is_none();
    let ready = out.ready_to_import;
    let note = match (only, last_of_full_review) {
        (false, false) => "A page of the full review: summary, flags and totals are of the whole file. Read every page with next_cursor and the same other arguments. Only the last page gives preview_digest and ready_to_import.".to_string(),
        (false, true) if ready => "The last page of the full review: preview_digest and ready_to_import are for the whole file.".to_string(),
        (false, true) => "The last page of the full review: preview_digest is for the whole file, which still has unresolved flags to answer with row_decisions.".to_string(),
        (true, _) => "Only the rows with an unresolved blocking flag, 25 to a page. This view gives no preview_digest and never says ready_to_import: answer these with row_decisions, then read the full review (without unresolved_only) to import.".to_string(),
    };
    out.page = Some(BankCsvPageOut {
        view: if only { "unresolved_only" } else { "all_rows" }.into(),
        matching_rows: view.len(),
        returned_rows: out.rows.len(),
        next_cursor,
        note,
    });
    if !last_of_full_review {
        out.preview_digest = None;
        out.ready_to_import = false;
    }
    Ok(out)
}

fn stale_preview_err(message: String) -> String {
    serde_json::json!({
        "code": "stale_preview",
        "message": message,
        "remedy_tool": "books.preview_bank_csv",
    })
    .to_string()
}

#[tool_router(router = bank_import_router, vis = "pub(super)")]
impl BooksServer {
    #[tool(
        name = "books.preview_bank_csv",
        title = "Preview a bank or card CSV import",
        description = "Preview a bank or card CSV without consuming the upload or creating drafts. Give upload_id, bank_account_code (a card's liability account) and default_offset_code. Use 3/4 columns or map headers or 1-based positions with columns. A signed amount column into a liability needs positive_purchases: true if charges are positive, false if negative. Check directions, totals, categories, duplicates. Each flag says how_to_resolve it: answer with row_decisions, and preview again. Over 25 rows it pages: send next_cursor as cursor; unresolved_only lists flagged rows; only the last full page gives preview_digest for books.import_bank_csv. See books.handbook section files-in-out.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn preview_bank_csv(
        &self,
        params: Parameters<PreviewBankCsvParams>,
    ) -> Result<Json<PreviewBankCsvOut>, String> {
        let p = params.0;
        // Read upload bytes and release the claim immediately: preview NEVER
        // consumes the upload (INVARIANT 1).
        let (csv, claim) = self.csv_given(&p.upload_id)?;
        drop(claim);
        let store = self.lock()?;
        let req = PlanRequest {
            bank_account_code: &p.bank_account_code,
            default_offset_code: &p.default_offset_code,
            rules: &p.rules,
            date_order: p.date_order.as_deref(),
            columns: p.columns.as_ref(),
            positive_purchases: p.positive_purchases,
            row_decisions: &p.row_decisions,
            source_attachment_id: p.source_attachment_id,
        };
        // csv_given above rechecks the token, expiry and file contents.
        // Serialize the whole request, so future mapping fields participate
        // without a second list of options to keep in sync.
        let key = Preview::of(&serde_json::json!([
            store.books_id(),
            store.head(),
            store.ledger().settings().last_seq(),
            p.upload_id,
            ledger_store::journal::sha256_hex(csv.as_bytes()),
            req,
        ]));
        let mut slot = self.bank_review.lock().unwrap_or_else(|e| e.into_inner());
        let cached = slot.take().filter(|review| review.key == key);
        let reused = cached.is_some();
        let review = match cached {
            Some(review) => review,
            None => Review::new(key, plan_bank_csv(&store, &csv, &req)?),
        };
        drop(store);
        let out = page_preview(&review, p.cursor.as_deref(), p.unresolved_only)?;
        if out.page.as_ref().is_some_and(|p| p.next_cursor.is_some()) && (reused || review.fits()) {
            *slot = Some(review);
        }
        Ok(Json(out))
    }

    #[tool(
        name = "books.import_bank_csv",
        title = "Import a bank CSV as drafts",
        description = "Import a bank or card CSV as one DRAFT entry per kept transaction, all or none: the bank/card account on one side, a categorized offset on the other. Give upload_id (books.begin_upload purpose import). First inspect books.preview_bank_csv and resolve every flag. All imports refuse unresolved flags. Send the same arguments and preview_digest, required for more than 25 transactions or with columns, positive_purchases or row_decisions. A preview applies only to the same book and unchanged journal. Bank descriptions holding tax-id shapes are masked to the last four digits. Details in books.handbook section files-in-out.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn import_bank_csv(
        &self,
        params: Parameters<ImportBankCsvParams>,
    ) -> Result<Json<ImportBankCsvOut>, String> {
        let p = params.0;
        let reviewed_mode = p.preview_digest.is_some()
            || p.columns.is_some()
            || p.positive_purchases.is_some()
            || !p.row_decisions.is_empty();

        let (csv, claim) = self.csv_given(&p.upload_id)?;
        let mut store = self.lock()?;
        self.bank_review
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        let req = PlanRequest {
            bank_account_code: &p.bank_account_code,
            default_offset_code: &p.default_offset_code,
            rules: &p.rules,
            date_order: p.date_order.as_deref(),
            columns: p.columns.as_ref(),
            positive_purchases: p.positive_purchases,
            row_decisions: &p.row_decisions,
            source_attachment_id: p.source_attachment_id,
        };
        let plan = plan_bank_csv(&store, &csv, &req)?;

        // A missing or null digest from the first page must never
        // accidentally request a legacy import of the entire statement.
        if reviewed_mode || plan.rows.len() > PREVIEW_PAGE_ROWS {
            match p.preview_digest.as_deref().map(str::trim) {
                None | Some("") => {
                    return Err(stale_preview_err(
                        "paged, mapped or reviewed bank imports require preview_digest from books.preview_bank_csv. Review every page and use the digest from the last unfiltered page"
                            .into(),
                    ));
                }
                Some(given) if given != plan.preview_digest => {
                    return Err(stale_preview_err(
                        "the books, CSV, mapping, rules, or row_decisions changed since books.preview_bank_csv ran: call books.preview_bank_csv again and pass the new preview_digest"
                            .into(),
                    ));
                }
                Some(_) => {}
            }
        }
        if plan.unresolved_count > 0 {
            let sample: Vec<&str> = plan
                .unresolved_summary
                .iter()
                .take(5)
                .map(String::as_str)
                .collect();
            let more = plan.unresolved_summary.len().saturating_sub(sample.len());
            let tail = if more > 0 {
                format!(" (+{more} more)")
            } else {
                String::new()
            };
            return Err(format!(
                "bank CSV import has {} unresolved overlap/suspicion issue{}: {}{tail}. Review with books.preview_bank_csv and resolve with row_decisions (accept_entry_ids to keep a row that matches an entry), columns, positive_purchases, or rules",
                plan.unresolved_count,
                if plan.unresolved_count == 1 { "" } else { "s" },
                sample.join("; ")
            ));
        }

        // Check exact rehearsal result for every kept row before consuming upload or writing.
        for row in &plan.rows {
            if row.action == RowAction::Import
                && let Some(err) = &row.rehearsal_error
            {
                return Err(format!("{} {}: {err}", row.date, row.description));
            }
        }

        // Rehearsed whole: the upload is used up as the writing begins.
        files::filed(claim);
        let base = store.ledger().base_currency();
        let mut imported = Vec::new();
        let mut skipped_rows = Vec::new();
        for row in plan.rows {
            if row.action == RowAction::Skip {
                skipped_rows.push(row.source_row);
                continue;
            }
            let amount = Money::new(row.amount.abs(), base);
            let entry_id = store
                .create_entry(row.date, &row.entry_description)
                .map_err(|e| e.to_string())?;
            store
                .add_line(entry_id, plan.bank_id, row.bank_side, amount)
                .map_err(|e| e.to_string())?;
            store
                .add_line(entry_id, row.offset_id, row.offset_side, amount)
                .map_err(|e| e.to_string())?;
            imported.push(ImportedTxnOut {
                entry_id,
                source_row: row.source_row,
                date: row.date.to_string(),
                description: row.description,
                amount: money(row.amount),
                offset_account: row.offset_code,
            });
        }
        if plan.link_source
            && let Some(att) = p.source_attachment_id
        {
            store
                .link_attachment(att, ledger_store::Subject::Account(plan.bank_id))
                .map_err(|e| e.to_string())?;
        }

        let count = imported.len();
        let skipped_count = skipped_rows.len();
        Ok(Json(ImportBankCsvOut {
            imported,
            count,
            skipped_count,
            skipped_rows,
            money_in_total: money(plan.import_money_in),
            money_out_total: money(plan.import_money_out),
            net_total: money(plan.import_net),
            preview_digest: plan.preview_digest,
            source_attachment_id: p.source_attachment_id,
            source_linked: plan.link_source,
            masked_count: plan.masked_count,
            masked: plan.masked_out,
            masked_note: plan.masked_note,
        }))
    }
}

#[cfg(test)]
#[test]
fn paged_review_budget_counts_rows_and_encoded_content() {
    let dir = crate::server::test_support::unit_dir("preview-bounds");
    let mut store = crate::server::test_support::store(&dir);
    store
        .add_account("1000", "Bank", ledger_core::AccountType::Asset, None, false)
        .unwrap();
    store
        .add_account(
            "6000",
            "Supplies",
            ledger_core::AccountType::Expense,
            None,
            false,
        )
        .unwrap();
    let req = PlanRequest {
        bank_account_code: "1000",
        default_offset_code: "6000",
        rules: &HashMap::new(),
        date_order: None,
        columns: None,
        positive_purchases: None,
        row_decisions: &[],
        source_attachment_id: None,
    };
    let plan = plan_bank_csv(
        &store,
        "Date,Description,Amount\n2026-02-10,Office,-15.00\n",
        &req,
    )
    .unwrap();
    let mut review = Review::new("key".to_string(), plan);
    assert!(review.fits());
    review.rows.resize(10_001, review.rows[0].clone());
    assert!(!review.fits());
    review.rows.truncate(1);
    review.header.matching_note = "\t".repeat(4 * 1024 * 1024);
    assert!(
        !review.fits(),
        "escaped characters count toward the byte limit"
    );
}
