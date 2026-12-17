//! Explicit bank and credit-card CSV mapping, masking, and exact totals.
//!
//! ```text
//! GOAL: parse any bank or credit-card CSV into dated, signed, TIN-masked
//!       transactions with source line numbers and exact kernel totals,
//!       never guessing column roles, date order, or card sign inversion.
//! SOURCE: docs/spec/sources/intuit-bank-csv.md; BS-entry-3; BS-entry-4;
//!         BS-partner-2; WB-partner-15.
//! INVARIANTS:
//!   1. Legacy unmapped CSVs follow bank_csv's 3- or 4-column layout; any
//!      other column count is refused unless explicit columns are given.
//!   2. Explicit columns separate signed (`amount`) from split
//!      (`money_out` and `money_in`), require distinct column indices,
//!      reject ambiguous duplicate header names, and refuse `positive_purchases`
//!      on split columns.
//!   3. All amount parsing reuses `bank_csv::parse_amount`; all sign flips
//!      and in/out/net totals go through `ledger_core::money` / `kernel`.
//!   4. Every kept description, header, and extra cell has printed TIN
//!      shapes masked to the last four digits; raw descriptions stay in
//!      `as_written` for rule matching only.
//! ```

use crate::bank_csv::{BankCsvError, DateOrder, MaskedCell, date_order, parse_amount, parse_date};
use chrono::NaiveDate;
use ledger_core::money;
use rust_decimal::Decimal;
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;

/// Direction of a bank or credit-card transaction from the account's perspective.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BankCsvDirection {
    /// Positive amount: deposit, refund, or card payment (debit bank/card, credit offset).
    In,
    /// Negative amount: purchase, charge, or withdrawal (credit bank/card, debit offset).
    Out,
}

impl BankCsvDirection {
    /// Wire representation: `"in"` or `"out"`.
    pub fn as_str(self) -> &'static str {
        match self {
            BankCsvDirection::In => "in",
            BankCsvDirection::Out => "out",
        }
    }
}

/// Separate signed vs split amount column selectors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AmountColumns {
    /// Single signed amount column.
    /// When `positive_purchases` is `true`, positive numbers represent purchases
    /// (money out) and are negated through `ledger_core::money::neg`.
    Signed {
        /// Header name (case-insensitive) or 1-based column number.
        column: String,
        /// Whether positive amounts represent purchases / money out.
        positive_purchases: bool,
    },
    /// Separate non-negative split columns for money out and money in.
    Split {
        /// Header name or 1-based column number for money out (purchases/withdrawals).
        money_out: String,
        /// Header name or 1-based column number for money in (deposits/payments/refunds).
        money_in: String,
    },
}

/// Explicit column mapping for a bank or credit-card CSV (including files with extra columns).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BankCsvColumns {
    /// Header name (case-insensitive) or 1-based column number for the date.
    pub date: String,
    /// Header name (case-insensitive) or 1-based column number for the description.
    pub description: String,
    /// Signed or split amount column mapping.
    pub amount: AmountColumns,
    /// Whether the first non-blank row is a header row.
    /// `None` infers `true` if any column selector is a header name or if the
    /// mapped date cell in the first row contains `"date"`.
    pub has_header: Option<bool>,
    /// Optional additional columns (header name or 1-based number) to carry into preview.
    pub extra_columns: Vec<String>,
}

/// Options for parsing a bank or credit-card CSV.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BankCsvOptions {
    /// Slash date order when the file itself does not settle it.
    pub date_order: Option<DateOrder>,
    /// Explicit column mapping; `None` uses the 3- or 4-column QuickBooks layout.
    pub columns: Option<BankCsvColumns>,
    /// Explicit positive-purchases inversion for single signed-amount layouts.
    /// Refused when paired with split columns (mapped or 4-column legacy).
    pub positive_purchases: Option<bool>,
}

/// Resolved amount column layout (1-based column numbers).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolvedAmountMode {
    /// Single signed column.
    Signed {
        /// 1-based column number.
        column: usize,
        /// TIN-masked header name, if the file had headers.
        header: Option<String>,
        /// Whether positive values were inverted to money out.
        positive_purchases: bool,
    },
    /// Split money-out and money-in columns.
    Split {
        /// 1-based column number for money out.
        money_out_column: usize,
        /// TIN-masked header name for money out, if present.
        money_out_header: Option<String>,
        /// 1-based column number for money in.
        money_in_column: usize,
        /// TIN-masked header name for money in, if present.
        money_in_header: Option<String>,
    },
}

/// One resolved extra column carried into preview.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedExtraColumn {
    /// 1-based column number.
    pub column: usize,
    /// Display key (TIN-masked header name, or `"Column N"` when headerless).
    pub label: String,
}

/// Exact mapping resolved for a parsed bank or credit-card CSV.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedBankCsvMapping {
    /// 1-based date column number.
    pub date_column: usize,
    /// TIN-masked date header, if present.
    pub date_header: Option<String>,
    /// 1-based description column number.
    pub description_column: usize,
    /// TIN-masked description header, if present.
    pub description_header: Option<String>,
    /// Resolved signed or split amount columns.
    pub amount: ResolvedAmountMode,
    /// Resolved extra preview columns.
    pub extra_columns: Vec<ResolvedExtraColumn>,
    /// Slash date order used.
    pub date_order: DateOrder,
    /// Whether the first non-blank row was treated as a header.
    pub has_header: bool,
    /// Whether explicit `columns` mapping was supplied.
    pub explicit_columns: bool,
}

/// One parsed, TIN-masked transaction row with its 1-based file line number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MappedBankRow {
    /// 1-based line number in the CSV file.
    pub source_row: u64,
    /// Parsed transaction date.
    pub date: NaiveDate,
    /// Bank description with any tax-id-shaped numbers masked to the last four digits.
    pub description: String,
    /// Raw bank description as written, for rule matching only (never stored or shown).
    pub as_written: String,
    /// Signed amount: positive = money in, negative = money out.
    pub amount: Decimal,
    /// Transaction direction derived from `amount`.
    pub direction: BankCsvDirection,
    /// Requested extra columns for review, TIN-masked.
    pub extra: BTreeMap<String, String>,
    /// Count of tax-id-shaped numbers masked in `description` on this row.
    pub masked_numbers: usize,
}

/// A non-description cell (header or extra column) that had tax-id shapes masked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MaskedExtraCell {
    /// 1-based line number in the CSV file.
    pub line: u64,
    /// Column name or label.
    pub column: String,
    /// Number of tax-id-shaped values masked in this cell.
    pub numbers: usize,
}

/// Exact in/out/net totals computed exclusively via `ledger_core::money` / `kernel`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BankCsvTotals {
    /// Exact sum of all inflows (`amount > 0`), non-negative.
    pub money_in: Decimal,
    /// Exact sum of all outflows (`|amount|` where `amount < 0`), non-negative.
    pub money_out: Decimal,
    /// Exact net (`money_in - money_out`), signed.
    pub net: Decimal,
}

/// Parsed bank or credit-card CSV ready for preview or draft creation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MappedBankImport {
    /// TIN-masked header cells if the file had a header row.
    pub headers: Vec<String>,
    /// Number of columns in the file (0 if empty).
    pub column_count: usize,
    /// Exact resolved column mapping and options.
    pub mapping: ResolvedBankCsvMapping,
    /// Non-zero transactions in file order.
    pub rows: Vec<MappedBankRow>,
    /// 1-based line numbers of zero-amount rows skipped.
    pub skipped_zero_rows: Vec<u64>,
    /// Description cells that had tax-id-shaped numbers masked.
    pub masked: Vec<MaskedCell>,
    /// Header or extra-column cells that had tax-id-shaped numbers masked.
    pub extra_masked: Vec<MaskedExtraCell>,
    /// Exact totals across all parsed rows.
    pub totals: BankCsvTotals,
    /// True when an unmapped 4-column CSV's headers look inverted (money-in third, money-out fourth).
    pub suspected_swapped_split_headers: bool,
}

/// Errors from bank/card CSV mapping and parsing.
#[derive(Debug, Error, PartialEq)]
pub enum BankCsvMapError {
    /// Underlying bank CSV error (bad date, bad amount, ambiguous date order, malformed CSV).
    #[error(transparent)]
    Csv(#[from] BankCsvError),
    /// Invalid or ambiguous column mapping, sign option, or split cell.
    #[error("{0}")]
    Mapping(String),
    /// Exact arithmetic overflow while computing totals.
    #[error("totals are too large for exact arithmetic: {0}")]
    AmountOverflow(String),
}

/// Compute exact in/out/net totals for a sequence of signed transaction amounts
/// using `ledger_core::money` / `kernel` only.
pub fn compute_totals(
    amounts: impl IntoIterator<Item = Decimal>,
) -> Result<BankCsvTotals, BankCsvMapError> {
    let mut inflows = Vec::new();
    let mut outflows = Vec::new();
    for amount in amounts {
        if amount > Decimal::ZERO {
            inflows.push(amount);
        } else if amount < Decimal::ZERO {
            outflows.push(money::neg(amount));
        }
    }
    let money_in = money::sum_exact(inflows, "bank CSV money in total")
        .map_err(|e| BankCsvMapError::AmountOverflow(e.to_string()))?;
    let money_out = money::sum_exact(outflows, "bank CSV money out total")
        .map_err(|e| BankCsvMapError::AmountOverflow(e.to_string()))?;
    let net = money::sub_exact(money_in, money_out, "bank CSV net total")
        .map_err(|e| BankCsvMapError::AmountOverflow(e.to_string()))?;
    Ok(BankCsvTotals {
        money_in,
        money_out,
        net,
    })
}

/// Parse a bank or credit-card CSV with optional explicit column mapping,
/// date order, and positive-purchases inversion.
pub fn parse_bank_csv_mapped(
    text: &str,
    options: &BankCsvOptions,
) -> Result<MappedBankImport, BankCsvMapError> {
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .trim(csv::Trim::All)
        .from_reader(text.as_bytes());

    let mut non_blank: Vec<(u64, Vec<String>)> = Vec::new();
    for (idx, record) in reader.records().enumerate() {
        let record = record.map_err(|e| BankCsvError::Csv(e.to_string()))?;
        let fields: Vec<String> = record.iter().map(str::to_string).collect();
        if fields.iter().all(|f| f.is_empty()) {
            continue;
        }
        let line = crate::line_of(text, &record, idx + 1);
        non_blank.push((line, fields));
    }

    if let Some(cols) = &options.columns {
        parse_explicit(non_blank, cols, options)
    } else {
        parse_legacy(non_blank, options)
    }
}

fn is_one_based_index(selector: &str) -> Option<usize> {
    let s = selector.trim();
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse::<usize>().ok().filter(|&n| n >= 1)
}

fn mask_text(text: &str) -> (String, usize) {
    let numbers = ledger_core::settings::count_printed_tins(text);
    if numbers > 0 {
        (
            ledger_core::settings::mask_printed_tins(text).into_owned(),
            numbers,
        )
    } else {
        (text.to_string(), 0)
    }
}

fn looks_like_inflow_header(h: &str) -> bool {
    let lower = h.trim().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "deposit" | "deposits" | "money in" | "inflow" | "inflows" | "payments in" | "amount in"
    )
}

fn looks_like_outflow_header(h: &str) -> bool {
    let lower = h.trim().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "withdrawal"
            | "withdrawals"
            | "money out"
            | "outflow"
            | "outflows"
            | "charge"
            | "charges"
            | "purchase"
            | "purchases"
            | "amount out"
    )
}

fn resolve_selector(
    role: &str,
    selector: &str,
    raw_headers: Option<&[String]>,
    col_count: usize,
) -> Result<usize, BankCsvMapError> {
    let trimmed = selector.trim();
    if trimmed.is_empty() {
        return Err(BankCsvMapError::Mapping(format!(
            "column selector for {role} must not be empty"
        )));
    }
    if let Some(headers) = raw_headers {
        let matches: Vec<usize> = headers
            .iter()
            .enumerate()
            .filter_map(|(i, h)| h.trim().eq_ignore_ascii_case(trimmed).then_some(i))
            .collect();
        if matches.len() > 1 {
            let cols: Vec<String> = matches.iter().map(|i| (i + 1).to_string()).collect();
            return Err(BankCsvMapError::Mapping(format!(
                "column {trimmed:?} for {role} matches more than one header (columns {}); pass a 1-based column number instead",
                cols.join(", ")
            )));
        }
        if let Some(&idx) = matches.first() {
            return Ok(idx);
        }
    }
    if let Some(one_based) = is_one_based_index(trimmed) {
        if one_based > col_count {
            return Err(BankCsvMapError::Mapping(format!(
                "column {one_based} for {role} is out of range for a {col_count}-column CSV"
            )));
        }
        return Ok(one_based - 1);
    }
    if trimmed == "0" {
        return Err(BankCsvMapError::Mapping(format!(
            "column numbers are 1-based: got \"0\" for {role}"
        )));
    }
    if let Some(headers) = raw_headers {
        let masked_headers: Vec<String> = headers.iter().map(|h| mask_text(h).0).collect();
        Err(BankCsvMapError::Mapping(format!(
            "column {trimmed:?} for {role} was not found in headers {masked_headers:?}"
        )))
    } else {
        Err(BankCsvMapError::Mapping(format!(
            "column {trimmed:?} for {role} is not a 1-based column number, and this CSV has no header row"
        )))
    }
}

fn parse_split_cells(
    line: u64,
    out_raw: &str,
    in_raw: &str,
    strict_non_negative: bool,
) -> Result<Option<Decimal>, BankCsvMapError> {
    let out_amt = if out_raw.is_empty() {
        None
    } else {
        let parsed = parse_amount(out_raw)?;
        if strict_non_negative && parsed < Decimal::ZERO {
            return Err(BankCsvMapError::Mapping(format!(
                "row {line}: money_out column must not be negative ({out_raw:?})"
            )));
        }
        if parsed.is_zero() { None } else { Some(parsed) }
    };
    let in_amt = if in_raw.is_empty() {
        None
    } else {
        let parsed = parse_amount(in_raw)?;
        if strict_non_negative && parsed < Decimal::ZERO {
            return Err(BankCsvMapError::Mapping(format!(
                "row {line}: money_in column must not be negative ({in_raw:?})"
            )));
        }
        if parsed.is_zero() { None } else { Some(parsed) }
    };
    match (out_amt, in_amt) {
        (Some(o), None) => Ok(Some(money::neg(o))),
        (None, Some(i)) => Ok(Some(i)),
        (None, None) => Ok(None),
        (Some(_), Some(_)) => {
            Err(BankCsvError::Csv(format!("row {line} has both money out and money in")).into())
        }
    }
}

fn parse_legacy(
    non_blank: Vec<(u64, Vec<String>)>,
    options: &BankCsvOptions,
) -> Result<MappedBankImport, BankCsvMapError> {
    let positive_purchases = options.positive_purchases.unwrap_or(false);
    if non_blank.is_empty() {
        let order = options.date_order.unwrap_or(DateOrder::MonthFirst);
        return Ok(MappedBankImport {
            headers: Vec::new(),
            column_count: 0,
            mapping: ResolvedBankCsvMapping {
                date_column: 1,
                date_header: None,
                description_column: 2,
                description_header: None,
                amount: ResolvedAmountMode::Signed {
                    column: 3,
                    header: None,
                    positive_purchases,
                },
                extra_columns: Vec::new(),
                date_order: order,
                has_header: false,
                explicit_columns: false,
            },
            rows: Vec::new(),
            skipped_zero_rows: Vec::new(),
            masked: Vec::new(),
            extra_masked: Vec::new(),
            totals: BankCsvTotals {
                money_in: Decimal::ZERO,
                money_out: Decimal::ZERO,
                net: Decimal::ZERO,
            },
            suspected_swapped_split_headers: false,
        });
    }

    let col_count = non_blank[0].1.len();
    let has_header = non_blank[0].1[0].eq_ignore_ascii_case("date");
    let mut iter = non_blank.into_iter();
    let mut extra_masked = Vec::new();
    let (raw_headers, masked_headers) = if has_header {
        let (hdr_line, hdr) = iter.next().expect("non_blank is non-empty");
        let mut masked_h = Vec::with_capacity(hdr.len());
        for (i, cell) in hdr.iter().enumerate() {
            let (m, n) = mask_text(cell);
            if n > 0 {
                extra_masked.push(MaskedExtraCell {
                    line: hdr_line,
                    column: format!("Header column {}", i + 1),
                    numbers: n,
                });
            }
            masked_h.push(m);
        }
        (Some(hdr), masked_h)
    } else {
        (None, Vec::new())
    };

    if !matches!(col_count, 3 | 4) {
        if has_header {
            return Err(BankCsvMapError::Mapping(format!(
                "expected 3 or 4 columns, found {col_count} (headers: {masked_headers:?}); pass explicit columns mapping and review with books.preview_bank_csv"
            )));
        }
        return Err(BankCsvError::BadColumnCount(col_count).into());
    }

    if col_count == 4 && options.positive_purchases == Some(true) {
        return Err(BankCsvMapError::Mapping(
            "positive_purchases applies only to a single signed amount column, not 4-column split money_out/money_in layouts"
                .into(),
        ));
    }

    let suspected_swapped_split_headers = col_count == 4
        && raw_headers
            .as_ref()
            .is_some_and(|h| looks_like_inflow_header(&h[2]) && looks_like_outflow_header(&h[3]));

    let mut raw_rows: Vec<(u64, String, String, Decimal)> = Vec::new();
    let mut skipped_zero_rows = Vec::new();
    for (line, fields) in iter {
        if fields.len() != col_count {
            return Err(BankCsvError::BadColumnCount(fields.len()).into());
        }
        let amount_opt = match col_count {
            3 => {
                let mut amt = parse_amount(&fields[2])?;
                if amt.is_zero() {
                    None
                } else {
                    if positive_purchases {
                        amt = money::neg(amt);
                    }
                    Some(amt)
                }
            }
            4 => parse_split_cells(line, &fields[2], &fields[3], false)?,
            n => return Err(BankCsvError::BadColumnCount(n).into()),
        };
        match amount_opt {
            None => skipped_zero_rows.push(line),
            Some(amount) => raw_rows.push((line, fields[0].clone(), fields[1].clone(), amount)),
        }
    }

    let resolved_order = date_order(raw_rows.iter().map(|r| r.1.as_str()), options.date_order)?;
    let mut rows = Vec::with_capacity(raw_rows.len());
    let mut masked = Vec::new();
    for (line, date_s, as_written, amount) in raw_rows {
        let date = parse_date(&date_s, resolved_order)?;
        let (description, numbers) = mask_text(&as_written);
        if numbers > 0 {
            masked.push(MaskedCell {
                line,
                column: "Description",
                numbers,
            });
        }
        let direction = if amount > Decimal::ZERO {
            BankCsvDirection::In
        } else {
            BankCsvDirection::Out
        };
        rows.push(MappedBankRow {
            source_row: line,
            date,
            description,
            as_written,
            amount,
            direction,
            extra: BTreeMap::new(),
            masked_numbers: numbers,
        });
    }

    let totals = compute_totals(rows.iter().map(|r| r.amount))?;
    let date_header = masked_headers.first().cloned();
    let description_header = masked_headers.get(1).cloned();
    let amount_mode = if col_count == 3 {
        ResolvedAmountMode::Signed {
            column: 3,
            header: masked_headers.get(2).cloned(),
            positive_purchases,
        }
    } else {
        ResolvedAmountMode::Split {
            money_out_column: 3,
            money_out_header: masked_headers.get(2).cloned(),
            money_in_column: 4,
            money_in_header: masked_headers.get(3).cloned(),
        }
    };

    Ok(MappedBankImport {
        headers: masked_headers,
        column_count: col_count,
        mapping: ResolvedBankCsvMapping {
            date_column: 1,
            date_header,
            description_column: 2,
            description_header,
            amount: amount_mode,
            extra_columns: Vec::new(),
            date_order: resolved_order,
            has_header,
            explicit_columns: false,
        },
        rows,
        skipped_zero_rows,
        masked,
        extra_masked,
        totals,
        suspected_swapped_split_headers,
    })
}

fn parse_explicit(
    non_blank: Vec<(u64, Vec<String>)>,
    cols: &BankCsvColumns,
    options: &BankCsvOptions,
) -> Result<MappedBankImport, BankCsvMapError> {
    // Validate positive_purchases consistency with signed vs split mode.
    let effective_positive_purchases = match (&cols.amount, options.positive_purchases) {
        (AmountColumns::Split { .. }, Some(true)) => {
            return Err(BankCsvMapError::Mapping(
                "positive_purchases applies only to a single signed amount column, not split money_out/money_in columns"
                    .into(),
            ));
        }
        (AmountColumns::Split { .. }, _) => false,
        (
            AmountColumns::Signed {
                positive_purchases, ..
            },
            Some(top),
        ) => *positive_purchases || top,
        (
            AmountColumns::Signed {
                positive_purchases, ..
            },
            None,
        ) => *positive_purchases,
    };

    if non_blank.is_empty() {
        return Err(BankCsvMapError::Mapping(
            "the CSV has no rows to map".into(),
        ));
    }

    let col_count = non_blank[0].1.len();

    // Determine whether the first non-blank row is a header.
    let all_selectors_numeric = {
        let mut sels: Vec<&str> = vec![cols.date.as_str(), cols.description.as_str()];
        match &cols.amount {
            AmountColumns::Signed { column, .. } => sels.push(column.as_str()),
            AmountColumns::Split {
                money_out,
                money_in,
            } => {
                sels.push(money_out.as_str());
                sels.push(money_in.as_str());
            }
        }
        for e in &cols.extra_columns {
            sels.push(e.as_str());
        }
        sels.iter().all(|s| is_one_based_index(s).is_some())
    };

    let has_header = match cols.has_header {
        Some(h) => h,
        None => {
            if !all_selectors_numeric {
                true
            } else {
                // All selectors are 1-based numbers: treat row 1 as header only if the mapped
                // date cell looks like a header (contains "date" case-insensitively).
                is_one_based_index(&cols.date)
                    .and_then(|n| non_blank[0].1.get(n - 1))
                    .is_some_and(|cell| cell.to_ascii_lowercase().contains("date"))
            }
        }
    };

    let mut iter = non_blank.into_iter();
    let mut extra_masked = Vec::new();
    let (raw_headers, masked_headers) = if has_header {
        let (hdr_line, hdr) = iter.next().expect("non_blank is non-empty");
        let mut masked_h = Vec::with_capacity(hdr.len());
        for (i, cell) in hdr.iter().enumerate() {
            let (m, n) = mask_text(cell);
            if n > 0 {
                extra_masked.push(MaskedExtraCell {
                    line: hdr_line,
                    column: format!("Header column {}", i + 1),
                    numbers: n,
                });
            }
            masked_h.push(m);
        }
        (Some(hdr), masked_h)
    } else {
        (None, Vec::new())
    };

    let date_idx = resolve_selector("date", &cols.date, raw_headers.as_deref(), col_count)?;
    let desc_idx = resolve_selector(
        "description",
        &cols.description,
        raw_headers.as_deref(),
        col_count,
    )?;

    let mut used = BTreeSet::new();
    used.insert(date_idx);
    if !used.insert(desc_idx) {
        return Err(BankCsvMapError::Mapping(
            "columns must map distinct CSV columns (date and description point to the same column)"
                .into(),
        ));
    }

    let resolved_amount = match &cols.amount {
        AmountColumns::Signed { column, .. } => {
            let amt_idx = resolve_selector("amount", column, raw_headers.as_deref(), col_count)?;
            if !used.insert(amt_idx) {
                return Err(BankCsvMapError::Mapping(
                    "columns must map distinct CSV columns (amount overlaps date or description)"
                        .into(),
                ));
            }
            ResolvedAmountMode::Signed {
                column: amt_idx + 1,
                header: masked_headers.get(amt_idx).cloned(),
                positive_purchases: effective_positive_purchases,
            }
        }
        AmountColumns::Split {
            money_out,
            money_in,
        } => {
            let out_idx =
                resolve_selector("money_out", money_out, raw_headers.as_deref(), col_count)?;
            if !used.insert(out_idx) {
                return Err(BankCsvMapError::Mapping(
                    "columns must map distinct CSV columns (money_out overlaps another mapped column)"
                        .into(),
                ));
            }
            let in_idx = resolve_selector("money_in", money_in, raw_headers.as_deref(), col_count)?;
            if !used.insert(in_idx) {
                return Err(BankCsvMapError::Mapping(
                    "columns must map distinct CSV columns (money_in overlaps another mapped column)"
                        .into(),
                ));
            }
            ResolvedAmountMode::Split {
                money_out_column: out_idx + 1,
                money_out_header: masked_headers.get(out_idx).cloned(),
                money_in_column: in_idx + 1,
                money_in_header: masked_headers.get(in_idx).cloned(),
            }
        }
    };

    let mut resolved_extras = Vec::new();
    let mut seen_extra_idx = BTreeSet::new();
    for sel in &cols.extra_columns {
        let idx = resolve_selector("extra_columns", sel, raw_headers.as_deref(), col_count)?;
        if !seen_extra_idx.insert(idx) {
            return Err(BankCsvMapError::Mapping(format!(
                "extra_columns lists column {} more than once",
                idx + 1
            )));
        }
        let label = masked_headers
            .get(idx)
            .filter(|h| !h.trim().is_empty())
            .cloned()
            .unwrap_or_else(|| format!("Column {}", idx + 1));
        resolved_extras.push(ResolvedExtraColumn {
            column: idx + 1,
            label,
        });
    }

    struct RawMappedRow {
        line: u64,
        date_s: String,
        as_written: String,
        amount: Decimal,
        extra_cells: Vec<(String, String)>,
    }

    let mut raw_rows = Vec::new();
    let mut skipped_zero_rows = Vec::new();
    for (line, fields) in iter {
        if fields.len() != col_count {
            return Err(BankCsvMapError::Mapping(format!(
                "row {line} has {} columns, expected {col_count}",
                fields.len()
            )));
        }
        let amount_opt = match &resolved_amount {
            ResolvedAmountMode::Signed {
                column,
                positive_purchases,
                ..
            } => {
                let raw = &fields[*column - 1];
                if raw.is_empty() {
                    None
                } else {
                    let mut amt = parse_amount(raw)?;
                    if amt.is_zero() {
                        None
                    } else {
                        if *positive_purchases {
                            amt = money::neg(amt);
                        }
                        Some(amt)
                    }
                }
            }
            ResolvedAmountMode::Split {
                money_out_column,
                money_in_column,
                ..
            } => parse_split_cells(
                line,
                &fields[*money_out_column - 1],
                &fields[*money_in_column - 1],
                true,
            )?,
        };
        let Some(amount) = amount_opt else {
            skipped_zero_rows.push(line);
            continue;
        };
        let mut extra_cells = Vec::with_capacity(resolved_extras.len());
        for ec in &resolved_extras {
            extra_cells.push((ec.label.clone(), fields[ec.column - 1].clone()));
        }
        raw_rows.push(RawMappedRow {
            line,
            date_s: fields[date_idx].clone(),
            as_written: fields[desc_idx].clone(),
            amount,
            extra_cells,
        });
    }

    let resolved_order = date_order(
        raw_rows.iter().map(|r| r.date_s.as_str()),
        options.date_order,
    )?;

    let mut rows = Vec::with_capacity(raw_rows.len());
    let mut masked = Vec::new();
    for r in raw_rows {
        let date = parse_date(&r.date_s, resolved_order)?;
        let (description, numbers) = mask_text(&r.as_written);
        if numbers > 0 {
            masked.push(MaskedCell {
                line: r.line,
                column: "Description",
                numbers,
            });
        }
        let mut extra = BTreeMap::new();
        for (label, raw_val) in r.extra_cells {
            let (masked_val, n) = mask_text(&raw_val);
            if n > 0 {
                extra_masked.push(MaskedExtraCell {
                    line: r.line,
                    column: label.clone(),
                    numbers: n,
                });
            }
            extra.insert(label, masked_val);
        }
        let direction = if r.amount > Decimal::ZERO {
            BankCsvDirection::In
        } else {
            BankCsvDirection::Out
        };
        rows.push(MappedBankRow {
            source_row: r.line,
            date,
            description,
            as_written: r.as_written,
            amount: r.amount,
            direction,
            extra,
            masked_numbers: numbers,
        });
    }

    let totals = compute_totals(rows.iter().map(|r| r.amount))?;

    Ok(MappedBankImport {
        headers: masked_headers.clone(),
        column_count: col_count,
        mapping: ResolvedBankCsvMapping {
            date_column: date_idx + 1,
            date_header: masked_headers.get(date_idx).cloned(),
            description_column: desc_idx + 1,
            description_header: masked_headers.get(desc_idx).cloned(),
            amount: resolved_amount,
            extra_columns: resolved_extras,
            date_order: resolved_order,
            has_header,
            explicit_columns: true,
        },
        rows,
        skipped_zero_rows,
        masked,
        extra_masked,
        totals,
        suspected_swapped_split_headers: false,
    })
}
