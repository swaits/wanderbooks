//! Parse QuickBooks Online bank/credit-card upload CSVs.
//!
//! ```text
//! GOAL: read a bank or card export into dated, signed transactions, never
//!       guessing at what a cell means.
//! SOURCE: docs/spec/sources/intuit-bank-csv.md (Intuit, "Format CSV files
//!         in Excel to get bank transactions into QuickBooks"; "Manually
//!         upload transactions into QuickBooks Online").
//! INVARIANTS:
//!   1. Two layouts, by column count (Intuit): 3 columns Date, Description,
//!      Amount (a payment negative, a deposit positive); 4 columns Date,
//!      Description, then money out, then money in, each positive with the
//!      other cell blank or zero. Intuit heads those two "Credit, Debit" (its example
//!      puts the payment under Credit and the deposit under Debit); bank
//!      exports often head them "Debit, Credit" in the bank's sense; both
//!      put money out third, so the columns are read by position.
//!      Nonstandard headings require a mapping. A signed amount and a
//!      blank memo must never be mistaken for a money-out column.
//!   2. Every transaction MUST carry a nonzero amount in whole cents; a zero
//!      row is skipped (Intuit: leave zero cells blank).
//!   3. A slash date's order (month or day first) MUST come from the file or
//!      the caller, never a guess: Intuit recommends dd/mm/yyyy while US
//!      banks write mm/dd/yyyy, and a date like 3/4/2026 reads both ways.
//!      A part over 12 settles the order for the whole file; a file that
//!      settles both ways is refused; a file that settles neither needs the
//!      caller's order. ISO dates (2026-03-04) need none.
//!   4. A two-digit year follows the POSIX rule (69-99 are 1900s, 00-68
//!      2000s).
//!   5. NEVER accept an amount with a fraction of a cent, a double negative
//!      ("(-5)", "--5"), or both of a 4-column row's amounts.
//! ```
//!
//! Amounts may carry `$`, thousands commas, and parentheses for negatives
//! (common in bank exports; Intuit's pages are silent on these: CONVENTION).
//! A header row is optional: the first non-blank row is a header when its
//! first cell says "date".

use chrono::NaiveDate;
use rust_decimal::Decimal;
use thiserror::Error;

/// One parsed bank transaction.
#[derive(Clone, Debug, PartialEq)]
pub struct BankTransaction {
    /// Transaction date.
    pub date: NaiveDate,
    /// Bank's description.
    pub description: String,
    /// Signed amount: positive = money in, negative = money out.
    pub amount: Decimal,
}

/// Which part of a slash date (3/4/2026) is the month.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateOrder {
    /// mm/dd/yyyy (US banks).
    MonthFirst,
    /// dd/mm/yyyy (Intuit's recommendation; most of the world).
    DayFirst,
}

/// Parse errors.
#[derive(Debug, Error, PartialEq)]
pub enum BankCsvError {
    /// The CSV has neither 3 nor 4 columns.
    #[error("expected 3 or 4 columns, found {0}")]
    BadColumnCount(usize),
    /// The headings do not establish a supported positional layout.
    #[error(
        "these headings do not identify Date, Description, Amount or Date, Description, Money out, Money in. Pass columns to books.preview_bank_csv to map a signed amount or both directions explicitly"
    )]
    MapColumns,
    /// A date did not parse.
    #[error("bad date {0:?}")]
    BadDate(String),
    /// An amount did not parse, or isn't whole cents.
    #[error("bad amount {0:?}: expected a number of dollars and cents")]
    BadAmount(String),
    /// A negative magnitude contradicts the direction column.
    #[error(
        "row {0}: money out and money in must not be negative. Use positive amounts in the appropriate column."
    )]
    NegativeColumn(u64),
    /// The file's slash dates read month-first in one place and day-first
    /// in another.
    #[error("the dates disagree: {0:?} must be day first, {1:?} month first")]
    DatesDisagree(String, String),
    /// The file's slash dates read either way, and no order was given.
    #[error(
        "the dates read either way (month or day first, e.g. {0:?}); say which order the bank uses"
    )]
    DateOrderUnknown(String),
    /// The CSV itself is malformed.
    #[error("csv error: {0}")]
    Csv(String),
}

/// A bank's description cell that held a number reading as a tax id (a
/// nine-digit reference, say), kept masked to its last four digits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MaskedCell {
    /// The file's line the transaction is on (the first line is 1).
    pub line: u64,
    /// The column: always "Description".
    pub column: &'static str,
    /// How many numbers in the cell were masked.
    pub numbers: usize,
}

/// A parsed bank CSV whose descriptions are safe to keep.
#[derive(Clone, Debug, PartialEq)]
pub struct MaskedBankImport {
    /// The transactions in file order, a description that held a number
    /// reading as a tax id masked to its last four digits.
    pub transactions: Vec<BankTransaction>,
    /// Which cells were masked, in file order.
    pub masked: Vec<MaskedCell>,
    /// Each transaction's description exactly as the bank wrote it, in the
    /// same order as `transactions`: for matching a categorizing rule
    /// against (a rule keyed on a reference of nine digits still matches),
    /// never to be kept or shown.
    pub as_written: Vec<String>,
}

/// [`parse_bank_csv_with`] for a file that is to be kept: a description a
/// bank wrote is not typed by a person and commonly carries a nine-digit
/// reference, so the file is not refused for one. A number in it that
/// reads as a tax id (`ledger_core::settings::holds_printed_tin`: nine
/// digits standing alone, an SSN's 3-2-4, an EIN's 2-7) is masked to its
/// last four digits (`•••-••-1234`) in the description, and the cell is
/// named in [`MaskedBankImport::masked`] (BS-partner-2; the owner's choice,
/// 2026-11-21).
///
/// ```text
/// GOAL: a bank file is journaled whole, and no full tax id is.
/// SOURCE: BS-partner-2; WB-partner-15 (the CHOICE: masking
///         on bank imports).
/// INVARIANTS:
///   1. No kept description holds a number the detector finds.
///   2. Every cell that was masked is named with its line; every other
///      cell is as the bank wrote it, and the transactions are
///      parse_bank_csv_with's, amounts and dates unchanged.
/// SCENARIOS:
///   1. IF a description says `ACH 000-00-0000 payroll`: SHOULD keep
///      `ACH •••-••-0000 payroll` and name its line.
///   2. IF it says `CHECK 1234567890`: SHOULD keep it as written.
/// ```
pub fn parse_bank_csv_masked(
    text: &str,
    order: Option<DateOrder>,
) -> Result<MaskedBankImport, BankCsvError> {
    let mut masked = Vec::new();
    let mut as_written = Vec::new();
    let transactions = parse_rows(text, order)?
        .into_iter()
        .map(|(line, mut txn)| {
            as_written.push(txn.description.clone());
            let numbers = ledger_core::settings::count_printed_tins(&txn.description);
            if numbers > 0 {
                txn.description =
                    ledger_core::settings::mask_printed_tins(&txn.description).into_owned();
                masked.push(MaskedCell {
                    line,
                    column: "Description",
                    numbers,
                });
            }
            txn
        })
        .collect();
    Ok(MaskedBankImport {
        transactions,
        masked,
        as_written,
    })
}

/// Parse a QBO bank CSV, reading slash dates in the order the file itself
/// settles. Returns transactions in file order.
pub fn parse_bank_csv(text: &str) -> Result<Vec<BankTransaction>, BankCsvError> {
    parse_bank_csv_with(text, None)
}

/// [`parse_bank_csv`], with the caller's date order for a file whose dates
/// read either way. A file that settles its own order must agree with it.
pub fn parse_bank_csv_with(
    text: &str,
    order: Option<DateOrder>,
) -> Result<Vec<BankTransaction>, BankCsvError> {
    Ok(parse_rows(text, order)?
        .into_iter()
        .map(|(_, txn)| txn)
        .collect())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Header {
    Standard,
    Swapped,
}

/// Both readers rely on the same positional contract. The review can
/// explain reversed directions, while a plain read must refuse them.
pub(crate) fn positional_header(fields: &[impl AsRef<str>]) -> Result<Header, BankCsvError> {
    if !matches!(fields.len(), 3 | 4) {
        return Err(BankCsvError::BadColumnCount(fields.len()));
    }
    let description = fields[1].as_ref().to_ascii_lowercase();
    if !matches!(
        description.as_str(),
        "description" | "merchant" | "memo" | "details" | "payee" | "name"
    ) {
        return Err(BankCsvError::MapColumns);
    }
    let third = fields[2].as_ref().to_ascii_lowercase();
    let Some(fourth) = fields.get(3) else {
        return match third.as_str() {
            "amount" | "amount (usd)" | "transaction amount" => Ok(Header::Standard),
            _ => Err(BankCsvError::MapColumns),
        };
    };
    let fourth = fourth.as_ref().to_ascii_lowercase();
    match (third.as_str(), fourth.as_str()) {
        // The Intuit example and the bank's perspective respectively.
        ("credit", "debit") | ("debit", "credit") => Ok(Header::Standard),
        (a, b) if looks_like_outflow_header(a) && looks_like_inflow_header(b) => {
            Ok(Header::Standard)
        }
        (a, b) if looks_like_inflow_header(a) && looks_like_outflow_header(b) => {
            Ok(Header::Swapped)
        }
        _ => Err(BankCsvError::MapColumns),
    }
}

fn looks_like_inflow_header(h: &str) -> bool {
    matches!(
        h,
        "deposit" | "deposits" | "money in" | "inflow" | "inflows" | "payments in" | "amount in"
    )
}

fn looks_like_outflow_header(h: &str) -> bool {
    matches!(
        h,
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

/// The transactions with the file line each came from.
fn parse_rows(
    text: &str,
    order: Option<DateOrder>,
) -> Result<Vec<(u64, BankTransaction)>, BankCsvError> {
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .trim(csv::Trim::All)
        .from_reader(text.as_bytes());
    let mut rows: Vec<(u64, String, String, Decimal)> = Vec::new();
    let mut seen_row = false;
    let mut line_of = crate::record_lines(text);
    for (idx, record) in reader.records().enumerate() {
        let record = record.map_err(|e| BankCsvError::Csv(e.to_string()))?;
        let fields: Vec<&str> = record.iter().collect();
        if fields.iter().all(|f| f.is_empty()) {
            continue; // skip blank lines
        }
        let first = !seen_row;
        seen_row = true;
        if first && fields[0].eq_ignore_ascii_case("date") {
            if positional_header(&fields)? == Header::Swapped {
                return Err(BankCsvError::MapColumns);
            }
            continue; // a header row
        }
        let line = line_of(&record, idx + 1);
        let amount = match fields.len() {
            3 => signed(fields[2])?,
            4 => split(line, fields[2], fields[3])?,
            n => return Err(BankCsvError::BadColumnCount(n)),
        };
        if amount.is_zero() {
            continue; // zero-amount rows carry no money
        }
        rows.push((line, fields[0].to_string(), fields[1].to_string(), amount));
    }
    let order = date_order(rows.iter().map(|r| r.1.as_str()), order)?;
    rows.into_iter()
        .map(|(line, date, description, amount)| {
            Ok((
                line,
                BankTransaction {
                    date: parse_date(&date, order)?,
                    description,
                    amount,
                },
            ))
        })
        .collect()
}

/// The (month-or-day, day-or-month) parts of a slash date, if it is one.
fn slash_parts(s: &str) -> Option<(u32, u32)> {
    let mut it = s.trim().split('/');
    let a = it.next()?.parse().ok()?;
    let b = it.next()?.parse().ok()?;
    it.next()?; // a year
    Some((a, b))
}

/// The order the file's slash dates settle, or the caller's (INVARIANT 3).
pub(crate) fn date_order<'a>(
    dates: impl Iterator<Item = &'a str>,
    given: Option<DateOrder>,
) -> Result<DateOrder, BankCsvError> {
    let (mut day_first, mut month_first, mut ambiguous) = (None, None, None);
    for d in dates {
        match slash_parts(d) {
            Some((a, _)) if a > 12 => day_first = day_first.or(Some(d.to_string())),
            Some((_, b)) if b > 12 => month_first = month_first.or(Some(d.to_string())),
            Some((a, b)) if a != b => ambiguous = ambiguous.or(Some(d.to_string())),
            _ => {}
        }
    }
    let settled = match (day_first, month_first) {
        (Some(d), Some(m)) => return Err(BankCsvError::DatesDisagree(d, m)),
        (Some(_), None) => Some(DateOrder::DayFirst),
        (None, Some(_)) => Some(DateOrder::MonthFirst),
        (None, None) => None,
    };
    match (settled, given, ambiguous) {
        (Some(s), Some(g), _) if s != g => Err(BankCsvError::DatesDisagree(
            format!("the file reads {s:?}"),
            format!("the caller said {g:?}"),
        )),
        (Some(s), _, _) => Ok(s),
        (None, Some(g), _) => Ok(g),
        // Nothing to disambiguate (ISO dates, or day equals month).
        (None, None, None) => Ok(DateOrder::MonthFirst),
        (None, None, Some(example)) => Err(BankCsvError::DateOrderUnknown(example)),
    }
}

pub(crate) fn parse_date(s: &str, order: DateOrder) -> Result<NaiveDate, BankCsvError> {
    let s = s.trim();
    if let Ok(d) = NaiveDate::parse_from_str(s, "%Y-%m-%d") {
        return Ok(d);
    }
    let four = match order {
        DateOrder::MonthFirst => "%m/%d/%Y",
        DateOrder::DayFirst => "%d/%m/%Y",
    };
    let bad = || BankCsvError::BadDate(s.to_string());
    let (rest, year) = s.rsplit_once('/').ok_or_else(bad)?;
    if year.len() != 2 {
        return NaiveDate::parse_from_str(s, four).map_err(|_| bad());
    }
    // A two-digit year follows POSIX strptime %y: 69-99 are 1900s, 00-68
    // 2000s. (chrono's %y puts the cutoff at 70; found by the spec-blind
    // suite, 2026-10-13.)
    let yy: i32 = year.parse().map_err(|_| bad())?;
    let full = if yy >= 69 { 1900 + yy } else { 2000 + yy };
    NaiveDate::parse_from_str(&format!("{rest}/{full}"), four).map_err(|_| bad())
}

/// A signed amount, with withdrawals negative and deposits positive.
pub(crate) fn signed(cell: &str) -> Result<Decimal, BankCsvError> {
    let (neg, amount) = parse_amount(cell)?;
    Ok(if neg {
        ledger_core::money::neg(amount)
    } else {
        amount
    })
}

/// A direction column supplies the sign. Refuse even a written negative
/// zero before extracting the magnitude (BS-entry-7).
pub(crate) fn split(line: u64, out: &str, incoming: &str) -> Result<Decimal, BankCsvError> {
    let magnitude = |cell: &str| {
        if cell.is_empty() {
            return Ok(Decimal::ZERO);
        }
        match parse_amount(cell)? {
            (false, amount) => Ok(amount),
            (true, _) => Err(BankCsvError::NegativeColumn(line)),
        }
    };
    let out = magnitude(out)?;
    let incoming = magnitude(incoming)?;
    match (out.is_zero(), incoming.is_zero()) {
        (true, _) => Ok(incoming),
        (false, true) => Ok(ledger_core::money::neg(out)),
        (false, false) => Err(BankCsvError::Csv(format!(
            "row {line} has both money out and money in"
        ))),
    }
}

/// Preserve the written sign even for zero.
fn parse_amount(s: &str) -> Result<(bool, Decimal), BankCsvError> {
    let (neg, amount) = decimal_cell(s)?;
    if amount.normalize().scale() > 2 {
        return Err(BankCsvError::BadAmount(s.to_string()));
    }
    Ok((neg, amount))
}

/// Parse one displayed decimal exactly, returning its written minus sign
/// and unsigned magnitude. Bank rows separately require whole cents.
/// The clipboard can also carry a more precise displayed figure.
pub fn decimal_cell(s: &str) -> Result<(bool, Decimal), BankCsvError> {
    let bad = || BankCsvError::BadAmount(s.to_string());
    let s = s.trim();
    // Parentheses mean negative: (123.45). Inside them, no sign.
    let (mut neg, inner) = match s.strip_prefix('(').and_then(|t| t.strip_suffix(')')) {
        Some(inner) if inner.starts_with(['-', '+']) => return Err(bad()),
        Some(inner) => (true, inner),
        None => (false, s),
    };
    // At most one sign (none inside parentheses) and one dollar sign, in
    // either order, ahead of the digits.
    let (mut body, mut signed, mut dollar) = (inner, neg, false);
    while let Some(c) = body.chars().next() {
        match c {
            '-' | '+' if !signed => {
                neg = c == '-';
                signed = true;
            }
            '$' if !dollar => dollar = true,
            _ => break,
        }
        body = &body[1..];
    }
    // Commas only group thousands: one to three digits, then groups of three.
    let (whole, frac) = body
        .split_once('.')
        .map_or((body, None), |(w, f)| (w, Some(f)));
    let grouped = match whole.split(',').collect::<Vec<_>>().as_slice() {
        [only] => !only.is_empty() || frac.is_some(),
        [first, rest @ ..] => (1..=3).contains(&first.len()) && rest.iter().all(|g| g.len() == 3),
        [] => false,
    };
    if !grouped || !whole.bytes().all(|b| b.is_ascii_digit() || b == b',') {
        return Err(bad());
    }
    let plain = whole.replace(',', "");
    let digits = match frac {
        Some(f) => format!("{}.{f}", if plain.is_empty() { "0" } else { &plain }),
        None => plain,
    };
    let amount = ledger_core::settings::decimal(&digits).ok_or_else(bad)?;
    Ok((neg, amount))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_column_with_header() {
        let csv =
            "Date,Description,Amount\n2026-01-15,Whole Foods,-84.32\n01/16/2026,Paycheck,2500.00\n";
        let txns = parse_bank_csv(csv).unwrap();
        assert_eq!(txns.len(), 2);
        assert_eq!(txns[0].description, "Whole Foods");
        assert_eq!(txns[0].amount, Decimal::new(-8432, 2));
        assert_eq!(txns[1].amount, Decimal::new(250000, 2));
    }

    #[test]
    fn four_column_money_out_then_in() {
        let csv =
            "Date,Description,Credit,Debit\n2026-01-15,Coffee,4.50,\n2026-01-16,Refund,,12.00\n";
        let txns = parse_bank_csv(csv).unwrap();
        assert_eq!(txns.len(), 2);
        assert_eq!(txns[0].amount, Decimal::new(-450, 2));
        assert_eq!(txns[1].amount, Decimal::new(1200, 2));
    }

    #[test]
    fn parenthesized_negatives_and_dollar_signs() {
        let csv = "01/15/2026,Store,\"($1,234.56)\"\n";
        let txns = parse_bank_csv(csv).unwrap();
        assert_eq!(txns[0].amount, Decimal::new(-123456, 2));
    }

    /// parse_bank_csv_masked SCENARIOS 1 and 2, INVARIANTS 1 and 2: a bank's
    /// reference is masked to its last four and named by line; a long
    /// reference stays; amounts and dates are unchanged.
    #[test]
    fn a_tax_id_shape_in_a_description_is_masked_and_named() {
        let csv = "Date,Description,Amount\n\
                   2026-01-02,ACH 000-00-0000 payroll,-12.50\n\
                   2026-01-03,CHECK 1234567890,-3.25\n\
                   \n\
                   2026-01-04,\"WIRE 000000000, REF 00-0000000\",40.00\n";
        let got = parse_bank_csv_masked(csv, None).unwrap();
        let plain = parse_bank_csv_with(csv, None).unwrap();
        assert_eq!(got.transactions.len(), 3);
        assert_eq!(
            got.transactions[0].description,
            "ACH \u{2022}\u{2022}\u{2022}-\u{2022}\u{2022}-0000 payroll"
        );
        assert_eq!(got.transactions[1].description, "CHECK 1234567890");
        assert_eq!(
            got.transactions[2].description,
            "WIRE \u{2022}\u{2022}\u{2022}\u{2022}\u{2022}0000, REF \u{2022}\u{2022}-\u{2022}\u{2022}\u{2022}0000"
        );
        for (m, p) in got.transactions.iter().zip(&plain) {
            assert_eq!((m.date, m.amount), (p.date, p.amount));
        }
        // The file's lines, the blank one counted: 2, and 5.
        assert_eq!(
            got.masked,
            vec![
                MaskedCell {
                    line: 2,
                    column: "Description",
                    numbers: 1
                },
                MaskedCell {
                    line: 5,
                    column: "Description",
                    numbers: 2
                },
            ]
        );
        assert!(
            got.transactions
                .iter()
                .all(|t| { !ledger_core::settings::holds_printed_tin(&t.description) })
        );
        // A file with none masks none.
        let clean = parse_bank_csv_masked("2026-01-02,Rent,-1.00\n", None).unwrap();
        assert!(clean.masked.is_empty());
        assert_eq!(clean.as_written, ["Rent"]);
    }

    /// `as_written` is each description as the bank wrote it, in order,
    /// for matching a rule against: a rule keyed on a nine-digit reference
    /// still finds it, while the kept description is masked.
    #[test]
    fn the_bank_s_own_words_are_kept_for_matching_rules() {
        let csv = "2026-01-02,ACH 000000000 payroll,-1.00\n2026-01-03,Rent,-2.00\n";
        let got = parse_bank_csv_masked(csv, None).unwrap();
        assert_eq!(got.as_written, ["ACH 000000000 payroll", "Rent"]);
        assert_eq!(
            got.transactions[0].description,
            "ACH \u{2022}\u{2022}\u{2022}\u{2022}\u{2022}0000 payroll"
        );
        assert_eq!(got.transactions.len(), got.as_written.len());
    }

    #[test]
    fn bad_column_count_rejected() {
        let csv = "a,b\n";
        assert_eq!(parse_bank_csv(csv), Err(BankCsvError::BadColumnCount(2)));
    }
}
