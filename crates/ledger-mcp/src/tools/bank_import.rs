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
//!   4. Reviewed imports (those passing `preview_digest`, `columns`,
//!      `positive_purchases`, or `row_decisions`) require a matching
//!      recomputed `preview_digest` and zero unresolved blocking flags;
//!      unambiguous legacy 3/4-column calls keep working unchanged.
//!   5. Legitimate duplicates are never silently discarded: repeated rows or
//!      overlapping rows are flagged and kept when explicitly marked `import`.
//! ```

use super::*;
use ledger_import::{
    AmountColumns, BankCsvColumns, BankCsvDirection, BankCsvOptions, DateOrder, ResolvedAmountMode,
    compute_totals, parse_bank_csv_mapped,
};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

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

fn descriptions_similar(a: &str, b: &str) -> bool {
    let na = normalize_desc(a);
    let nb = normalize_desc(b);
    if na.is_empty() || nb.is_empty() {
        return false;
    }
    if na == nb || na.contains(&nb) || nb.contains(&na) {
        return true;
    }
    let ta = desc_tokens(&na);
    let tb = desc_tokens(&nb);
    !ta.is_empty() && !tb.is_empty() && ta.intersection(&tb).next().is_some()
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

    let link_source = match req.source_attachment_id {
        None => false,
        Some(att) => {
            let a = find_attachment(store, att)?;
            if a.withdrawn_at.is_some() {
                return Err(format!("attachment {att} is withdrawn"));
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
        if action == RowAction::Skip && (d.offset_account_code.is_some() || d.description.is_some())
        {
            return Err(format!(
                "row_decisions for source_row {} cannot set offset_account_code or description when action is \"skip\"",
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

    // Collect existing active drafts and non-reversed posted entries touching `bank_id`.
    let base = store.ledger().base_currency();
    let ledger = store.ledger();
    let reversed_ids: HashSet<ledger_core::EntryId> = ledger
        .posted_entries()
        .filter_map(|e| e.reversal_of())
        .collect();

    struct LedgerBankLine<'a> {
        entry_id: u64,
        status: &'static str,
        date: chrono::NaiveDate,
        description: &'a str,
        side: Side,
        amount: Decimal,
    }

    let mut existing_lines: Vec<LedgerBankLine<'_>> = Vec::new();
    for e in ledger.drafts() {
        for line in e.lines() {
            if line.account == bank.0 && line.amount.currency == base {
                existing_lines.push(LedgerBankLine {
                    entry_id: e.id(),
                    status: "draft",
                    date: e.date(),
                    description: e.description(),
                    side: line.side,
                    amount: line.amount.amount,
                });
            }
        }
    }
    for e in ledger.posted_entries() {
        if e.reversal_of().is_some() || reversed_ids.contains(&e.id()) {
            continue;
        }
        for line in e.lines() {
            if line.account == bank.0 && line.amount.currency == base {
                existing_lines.push(LedgerBankLine {
                    entry_id: e.id(),
                    status: "posted",
                    date: e.date(),
                    description: e.description(),
                    side: line.side,
                    amount: line.amount.amount,
                });
            }
        }
    }

    // File-level flags.
    let mut file_flags: Vec<BankCsvFlagOut> = Vec::new();
    let mut unresolved_count: usize = 0;
    let mut unresolved_summary: Vec<String> = Vec::new();

    if parsed.suspected_swapped_split_headers {
        unresolved_count = unresolved_count.saturating_add(1);
        let explanation = "the 4-column CSV headers look reversed (money in third, money out fourth), while QuickBooks 4-column position reads column 3 as money out and column 4 as money in; pass explicit columns mapping with money_out and money_in".to_string();
        unresolved_summary.push(format!("file: {explanation}"));
        file_flags.push(BankCsvFlagOut {
            code: "possible_swapped_split_headers".into(),
            blocking: true,
            resolved: false,
            explanation,
            related_entry_id: None,
            related_entry_status: None,
            related_entry_date: None,
            related_source_rows: Vec::new(),
        });
    }

    if bank.2 == ledger_core::AccountType::Liability
        && matches!(parsed.mapping.amount, ResolvedAmountMode::Signed { .. })
        && req.positive_purchases.is_none()
    {
        let mut inflow_rows = 0usize;
        let mut outflow_rows = 0usize;
        for r in &parsed.rows {
            if r.direction == BankCsvDirection::In {
                inflow_rows = inflow_rows.saturating_add(1);
            } else {
                outflow_rows = outflow_rows.saturating_add(1);
            }
        }
        if inflow_rows > outflow_rows {
            unresolved_count = unresolved_count.saturating_add(1);
            let explanation = format!(
                "account {} is a liability (card) account and {inflow_rows} of {} rows are positive (money in / payments); many card exports write purchases as positive. Pass positive_purchases=true to invert purchases to money out, or positive_purchases=false to confirm these rows are money in",
                bank.1,
                parsed.rows.len()
            );
            unresolved_summary.push(format!("file: {explanation}"));
            file_flags.push(BankCsvFlagOut {
                code: "possible_inverted_card_signs".into(),
                blocking: true,
                resolved: false,
                explanation,
                related_entry_id: None,
                related_entry_status: None,
                related_entry_date: None,
                related_source_rows: Vec::new(),
            });
        }
    }

    // Plan each row, detect overlaps/suspicions, and rehearse exact entry descriptions.
    let mut scratch = store.ledger().clone();
    let mut planned_rows: Vec<PlannedRow> = Vec::with_capacity(parsed.rows.len());
    let mut kept_seen: HashMap<(chrono::NaiveDate, Decimal, String), Vec<u64>> = HashMap::new();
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

        // 1. Check probable overlap against existing drafts and active posted entries.
        for ex in &existing_lines {
            if ex.amount != abs_amount {
                continue;
            }
            let days_apart = (ex.date - row.date).num_days().abs();
            let same_desc = descriptions_similar(ex.description, &effective_desc);
            if ex.side == bank_side {
                if days_apart == 0 || (days_apart <= 3 && same_desc) {
                    row_has_overlap = true;
                    let code = if ex.status == "draft" {
                        "existing_draft"
                    } else {
                        "existing_posted"
                    };
                    let resolved = explicit;
                    let timing = if days_apart == 0 {
                        format!("same date {}", ex.date)
                    } else {
                        format!(
                            "dated {} ({days_apart} day{} apart, matching description)",
                            ex.date,
                            if days_apart == 1 { "" } else { "s" }
                        )
                    };
                    let explanation = format!(
                        "row {} overlaps existing {} entry #{} on account {} ({timing}, same side and amount {}): decide explicitly with row_decisions (skip or import)",
                        row.source_row,
                        ex.status,
                        ex.entry_id,
                        bank.1,
                        money(row.amount)
                    );
                    if !resolved {
                        unresolved_count = unresolved_count.saturating_add(1);
                        unresolved_summary.push(explanation.clone());
                    }
                    flags.push(BankCsvFlagOut {
                        code: code.into(),
                        blocking: true,
                        resolved,
                        explanation,
                        related_entry_id: Some(ex.entry_id),
                        related_entry_status: Some(ex.status.into()),
                        related_entry_date: Some(ex.date.to_string()),
                        related_source_rows: Vec::new(),
                    });
                }
            } else if days_apart == 0 && same_desc {
                row_has_ambiguity = true;
                let resolved = explicit;
                let explanation = format!(
                    "row {} matches existing {} entry #{} on {} for {} with the opposite side (possible sign inversion): check positive_purchases/columns or decide explicitly with row_decisions",
                    row.source_row,
                    ex.status,
                    ex.entry_id,
                    ex.date,
                    money(abs_amount)
                );
                if !resolved {
                    unresolved_count = unresolved_count.saturating_add(1);
                    unresolved_summary.push(explanation.clone());
                }
                flags.push(BankCsvFlagOut {
                    code: "opposite_direction_overlap".into(),
                    blocking: true,
                    resolved,
                    explanation,
                    related_entry_id: Some(ex.entry_id),
                    related_entry_status: Some(ex.status.into()),
                    related_entry_date: Some(ex.date.to_string()),
                    related_source_rows: Vec::new(),
                });
            }
        }

        // 2. Check repeated source rows within the CSV (among non-skipped rows).
        let repeat_key = (row.date, row.amount, normalize_desc(&row.description));
        if action == RowAction::Import {
            if let Some(earlier) = kept_seen.get(&repeat_key) {
                row_has_overlap = true;
                let resolved = explicit;
                let rows_text = earlier
                    .iter()
                    .map(u64::to_string)
                    .collect::<Vec<_>>()
                    .join(", ");
                let explanation = format!(
                    "row {} repeats CSV row{} {} (same date {}, amount {}, and description): pass row_decisions action=\"skip\" to omit a duplicate or action=\"import\" to keep a legitimate duplicate",
                    row.source_row,
                    if earlier.len() == 1 { "" } else { "s" },
                    rows_text,
                    row.date,
                    money(row.amount)
                );
                if !resolved {
                    unresolved_count = unresolved_count.saturating_add(1);
                    unresolved_summary.push(explanation.clone());
                }
                flags.push(BankCsvFlagOut {
                    code: "repeated_source_row".into(),
                    blocking: true,
                    resolved,
                    explanation,
                    related_entry_id: None,
                    related_entry_status: None,
                    related_entry_date: None,
                    related_source_rows: earlier.clone(),
                });
            }
            kept_seen
                .entry(repeat_key)
                .or_default()
                .push(row.source_row);
        }

        // 3. Ambiguous rule tie (must be resolved by offset_account_code override or skip).
        if category_source == "ambiguous_rule" {
            row_has_ambiguity = true;
            let resolved = action == RowAction::Skip;
            let choices: Vec<String> = competing_rules
                .iter()
                .map(|c| format!("{:?} -> {}", c.pattern, c.account_code))
                .collect();
            let explanation = format!(
                "row {} matched competing equal-length rules ({}): pass row_decisions with offset_account_code (or skip) to choose",
                row.source_row,
                choices.join(", ")
            );
            if !resolved {
                unresolved_count = unresolved_count.saturating_add(1);
                unresolved_summary.push(explanation.clone());
            }
            flags.push(BankCsvFlagOut {
                code: "ambiguous_rule".into(),
                blocking: true,
                resolved,
                explanation,
                related_entry_id: None,
                related_entry_status: None,
                related_entry_date: None,
                related_source_rows: Vec::new(),
            });
        }

        // 4. Self-offset (debit and credit on the same account).
        if offset.0 == bank.0 {
            row_has_ambiguity = true;
            let resolved = action == RowAction::Skip;
            let explanation = format!(
                "row {} offsets bank account {} against itself: override offset_account_code or skip this row",
                row.source_row, bank.1
            );
            if !resolved {
                unresolved_count = unresolved_count.saturating_add(1);
                unresolved_summary.push(explanation.clone());
            }
            flags.push(BankCsvFlagOut {
                code: "self_offset".into(),
                blocking: true,
                resolved,
                explanation,
                related_entry_id: None,
                related_entry_status: None,
                related_entry_date: None,
                related_source_rows: Vec::new(),
            });
        }

        // 5. Blank description.
        if effective_desc.trim().is_empty() {
            row_has_ambiguity = true;
            let resolved = explicit;
            let explanation = format!(
                "row {} has an empty description: pass row_decisions with a description override, skip, or explicit import",
                row.source_row
            );
            if !resolved {
                unresolved_count = unresolved_count.saturating_add(1);
                unresolved_summary.push(explanation.clone());
            }
            flags.push(BankCsvFlagOut {
                code: "blank_description".into(),
                blocking: true,
                resolved,
                explanation,
                related_entry_id: None,
                related_entry_status: None,
                related_entry_date: None,
                related_source_rows: Vec::new(),
            });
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
                unresolved_count = unresolved_count.saturating_add(1);
                let explanation = format!("row {} cannot be drafted: {err_msg}", row.source_row);
                unresolved_summary.push(explanation.clone());
                flags.push(BankCsvFlagOut {
                    code: if is_closed {
                        "closed_period".into()
                    } else {
                        "rehearsal_error".into()
                    },
                    blocking: true,
                    resolved: false,
                    explanation,
                    related_entry_id: None,
                    related_entry_status: None,
                    related_entry_date: None,
                    related_source_rows: Vec::new(),
                });
            }
        }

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
        "upload_sha256": ledger_store::journal::sha256_hex(csv.as_bytes()),
        "head_seq": store.head().0,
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

    let preview_rows: Vec<BankCsvPreviewRowOut> = planned_rows
        .iter()
        .map(|r| BankCsvPreviewRowOut {
            source_row: r.out.source_row,
            date: r.out.date.clone(),
            description: r.out.description.clone(),
            entry_description: r.out.entry_description.clone(),
            amount: r.out.amount.clone(),
            direction: r.out.direction.clone(),
            bank_side: r.out.bank_side.clone(),
            offset_account: r.out.offset_account.clone(),
            offset_side: r.out.offset_side.clone(),
            category_source: r.out.category_source.clone(),
            matched_rule: r.out.matched_rule.clone(),
            competing_rules: r
                .out
                .competing_rules
                .iter()
                .map(|c| CompetingRuleOut {
                    pattern: c.pattern.clone(),
                    account_code: c.account_code.clone(),
                })
                .collect(),
            action: r.out.action.clone(),
            decision_source: r.out.decision_source.clone(),
            extra: r.out.extra.clone(),
            flags: r
                .out
                .flags
                .iter()
                .map(|f| BankCsvFlagOut {
                    code: f.code.clone(),
                    blocking: f.blocking,
                    resolved: f.resolved,
                    explanation: f.explanation.clone(),
                    related_entry_id: f.related_entry_id,
                    related_entry_status: f.related_entry_status.clone(),
                    related_entry_date: f.related_entry_date.clone(),
                    related_source_rows: f.related_source_rows.clone(),
                })
                .collect(),
            rehearsal_error: r.out.rehearsal_error.clone(),
        })
        .collect();

    let preview = PreviewBankCsvOut {
        preview_digest: preview_digest.clone(),
        ready_to_import: unresolved_count == 0,
        bank_account_code: bank.1,
        bank_account_type: account_type_str(bank.2).into(),
        currency: base.code().into(),
        headers: parsed.headers,
        column_count: parsed.column_count,
        mapping: mapping_out,
        summary: summary_out,
        file_flags,
        rows: preview_rows,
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
        description = "Read-only preview of a bank or credit-card CSV import: reads the upload without consuming it or creating drafts. Supports QuickBooks 3/4-column layouts or explicit columns (header names or 1-based numbers, signed amount or separate money_out/money_in, extra_columns), date_order, and positive_purchases inversion for cards. Shows exact in/out/net totals, category choices, probable overlaps against drafts, posted entries, and repeated source rows, and returns preview_digest for books.import_bank_csv. Details in books.handbook section files-in-out.",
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
        let plan = plan_bank_csv(&store, &csv, &req)?;
        Ok(Json(plan.preview))
    }

    #[tool(
        name = "books.import_bank_csv",
        title = "Import a bank CSV as drafts",
        description = "Import a bank or card CSV as one DRAFT entry per kept transaction, all or none: the bank/card account on one side, a categorized offset on the other. Give upload_id (books.begin_upload purpose import). Use books.preview_bank_csv first to inspect mapping, totals, overlaps, and suspicions; passing columns, positive_purchases, row_decisions, or preview_digest checks the recomputed preview_digest and requires zero unresolved overlaps or suspicions. Standard unambiguous 3/4-column calls keep working. Bank descriptions holding tax-id shapes are masked to the last four digits. Details in books.handbook section files-in-out.",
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

        if reviewed_mode {
            match p.preview_digest.as_deref().map(str::trim) {
                None | Some("") => {
                    return Err(stale_preview_err(
                        "mapped or reviewed bank imports require preview_digest from books.preview_bank_csv: preview first, review the plan, then pass its preview_digest"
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
                    "bank CSV import has {} unresolved overlap/suspicion issue{}: {}{tail}. Review with books.preview_bank_csv and resolve with row_decisions, columns, positive_purchases, or rules",
                    plan.unresolved_count,
                    if plan.unresolved_count == 1 { "" } else { "s" },
                    sample.join("; ")
                ));
            }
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
