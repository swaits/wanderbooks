//! Exact intake of bank-file amounts and the shared decimal string (BS-entry-7:
//! refuse what cannot be taken exactly, never round it first).
//!
//! The expected values come from an oracle written here, in integers and
//! strings: it never calls the parser's own `Decimal` reading to decide what a
//! cell means. A cell is a sign, a whole part and a fraction; the books take it
//! only when its value is whole cents (bank files) or fits a `Decimal`
//! without losing a digit (the shared parser), and then the value read back
//! is exactly that integer over that power of ten.

use ledger_import::{BankCsvError, parse_bank_csv};
use proptest::prelude::*;
use rust_decimal::Decimal;

/// The most digits a `Decimal` holds is 28 places; its coefficient is 96 bits.
const MAX_COEFFICIENT: u128 = 79_228_162_514_264_337_593_543_950_335;

fn three(cell: &str) -> Result<Decimal, BankCsvError> {
    let text = format!("2026-01-05,x,\"{cell}\"\n");
    parse_bank_csv(&text).map(|t| t.first().map_or(Decimal::ZERO, |t| t.amount))
}

fn four(out: &str, inn: &str) -> Result<Vec<Decimal>, BankCsvError> {
    let text = format!("2026-01-05,x,\"{out}\",\"{inn}\"\n");
    parse_bank_csv(&text).map(|t| t.into_iter().map(|t| t.amount).collect())
}

fn cents(mantissa: i64) -> Decimal {
    Decimal::new(mantissa, 2)
}

/// Contradictory signs in the separate columns: each holds a positive
/// magnitude, so a sign is refused, never read as a flip of direction.
#[test]
fn a_signed_cell_in_a_separate_money_column_is_refused() {
    for cell in [
        "-12.50", "(12.50)", "($12.50)", "-$12.50", "$-12.50", "-0.00",
    ] {
        assert!(four(cell, "").is_err(), "money out accepted {cell:?}");
        assert!(four("", cell).is_err(), "money in accepted {cell:?}");
    }
    // The positive spellings stay.
    assert_eq!(four("12.50", "").unwrap(), [cents(-1250)]);
    assert_eq!(four("", "$1,012.50").unwrap(), [cents(101_250)]);
    assert_eq!(four("+12.50", "").unwrap(), [cents(-1250)]);
}

/// A separator is a thousands comma between groups of three, or it is
/// nothing: "-12,50" is not -1250.00.
#[test]
fn a_malformed_separator_or_dollar_sign_is_refused() {
    for cell in [
        "-12,50",
        "12,50",
        "-12$50",
        "12$50",
        "1,23",
        "1,2345",
        "1234,567",
        ",123",
        "123,",
        "1,,234",
        "1,234,56",
        "$$5",
        "5$",
        "1,234.5,6",
        "12.50.1",
        "5.",
        "-",
        "$",
        "()",
        "(",
        ")5",
        "--5",
        "(-5)",
        "-(5)",
        "1 234.56",
        "1.23e3",
        "1_000",
        "0x10",
        "٣.٥٠",
    ] {
        assert!(three(cell).is_err(), "accepted {cell:?}");
    }
}

/// Every good spelling keeps its value: grouping, dollar sign, parentheses,
/// minus, plus, a bare fraction, and trailing zeros of a whole-cent value.
#[test]
fn the_supported_spellings_keep_their_value() {
    for (cell, want) in [
        ("12.50", cents(1250)),
        ("-12.50", cents(-1250)),
        ("(12.50)", cents(-1250)),
        ("$12.50", cents(1250)),
        ("-$12.50", cents(-1250)),
        ("$-12.50", cents(-1250)),
        ("($1,234.56)", cents(-123_456)),
        ("1,234,567.89", cents(123_456_789)),
        ("999", Decimal::new(999, 0)),
        ("1,000", Decimal::new(1000, 0)),
        ("0,500.25", cents(50_025)),
        ("12.5", Decimal::new(125, 1)),
        ("12.500", Decimal::new(12_500, 3)),
        (".50", cents(50)),
        ("+7.00", cents(700)),
    ] {
        assert_eq!(three(cell).unwrap(), want, "{cell:?}");
    }
}

/// Inexact input is refused before any rounding: a value past 28 places
/// does not round to zero (and vanish as a zero row) or to a cent, and a
/// number too large for a `Decimal` is refused, not saturated.
#[test]
fn an_inexact_amount_is_refused_not_rounded() {
    for cell in [
        "-0.00000000000000000000000000001",
        "0.00000000000000000000000000001",
        "12.49999999999999999999999999999",
        "12.50000000000000000000000000001",
        "-0.001",
        "1.005",
        "79228162514264337593543950336",
        "-79228162514264337593543950336",
        "999999999999999999999999999999999999",
        "1,000,000,000,000,000,000,000,000,000,000,000",
    ] {
        assert!(three(cell).is_err(), "accepted {cell:?}");
    }
    // A whole file with one inexact row is refused whole.
    let text = "2026-01-01,a,1.00\n2026-01-02,b,-0.00000000000000000000000000001\n";
    assert!(matches!(
        parse_bank_csv(text),
        Err(BankCsvError::BadAmount(_))
    ));
    // Zeros past 28 places are exact: the value is whole cents.
    assert_eq!(
        three("12.5000000000000000000000000000000").unwrap(),
        Decimal::new(125, 1)
    );
}

// --- the shared decimal string: ledger_core::settings::decimal ---------------

/// The books' decimal string, as the oracle sees it: sign, whole digits and
/// fraction digits, spelled exactly.
#[derive(Clone, Debug)]
struct Spelled {
    negative: bool,
    whole: String,
    frac: String,
}

impl Spelled {
    fn text(&self) -> String {
        let sign = if self.negative { "-" } else { "" };
        if self.frac.is_empty() {
            format!("{sign}{}", self.whole)
        } else {
            format!("{sign}{}.{}", self.whole, self.frac)
        }
    }

    /// The oracle: the value's digits with no trailing zero of its own
    /// (coefficient, places), or none when a digit would be lost: more than
    /// 28 places, or a coefficient past 96 bits.
    fn exact(&self) -> Option<(u128, u32)> {
        let kept = self.frac.trim_end_matches('0');
        if kept.len() > 28 {
            return None;
        }
        Self::coefficient(&self.whole, kept).map(|c| (c, kept.len() as u32))
    }

    /// The whole and fraction digits read as one integer, if it fits a
    /// `Decimal`'s coefficient.
    fn coefficient(whole: &str, frac: &str) -> Option<u128> {
        let digits = format!("{whole}{frac}");
        let digits = digits.trim_start_matches('0');
        if digits.len() > 29 {
            return None;
        }
        let c: u128 = if digits.is_empty() {
            0
        } else {
            digits.parse().ok()?
        };
        (c <= MAX_COEFFICIENT).then_some(c)
    }
}

fn spelled() -> impl Strategy<Value = Spelled> {
    let digits = |lo: usize, hi: usize| {
        proptest::collection::vec(proptest::char::range('0', '9'), lo..=hi)
            .prop_map(|v| v.into_iter().collect::<String>())
    };
    (
        any::<bool>(),
        prop_oneof![digits(1, 3), digits(1, 12), digits(25, 31)],
        prop_oneof![
            Just(String::new()),
            digits(1, 2),
            digits(1, 10),
            digits(26, 34),
            // a long fraction of zeros after a few digits
            (digits(1, 3), 0usize..40).prop_map(|(d, z)| format!("{d}{}", "0".repeat(z))),
        ],
    )
        .prop_map(|(negative, whole, frac)| Spelled {
            negative,
            whole,
            frac,
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    /// The shared decimal parser takes a string exactly or not at all: what
    /// it takes reads back as the oracle's integer and scale (the sign kept,
    /// "-0" included), and what the oracle says would lose a digit is refused.
    #[test]
    fn the_decimal_string_is_exact_or_refused(s in spelled()) {
        let got = ledger_core::settings::decimal(&s.text());
        match s.exact() {
            None => prop_assert_eq!(got, None, "{}", s.text()),
            Some((coefficient, scale)) => {
                let d = got.unwrap_or_else(|| panic!("refused {}", s.text()));
                // The value, trailing zeros aside.
                let n = d.normalize();
                prop_assert_eq!(n.scale(), scale, "{}", s.text());
                if scale > 0 || coefficient == 0 {
                    prop_assert_eq!(n.mantissa().unsigned_abs(), coefficient, "{}", s.text());
                }
                if coefficient != 0 {
                    prop_assert_eq!(d.is_sign_negative(), s.negative, "{}", s.text());
                }
                // A fraction of up to 28 places keeps the zeros it was
                // written with, when the digits all fit.
                if s.frac.len() <= 28
                    && Spelled::coefficient(&s.whole, &s.frac).is_some()
                {
                    prop_assert_eq!(d.scale() as usize, s.frac.len(), "{}", s.text());
                }
            }
        }
    }

    /// A bank cell of whole cents, spelled any supported way, reads back as
    /// the integer it was made from; a cell with a third place that is not
    /// zero is refused, as is every cell with a sign in a money column.
    #[test]
    fn a_bank_cell_round_trips_through_the_oracle(
        cents_in in -100_000_000_000_000i64..100_000_000_000_000,
        style in 0u8..6,
        extra in 1u8..10,
        position in 0u8..3,
    ) {
        let magnitude = cents_in.unsigned_abs();
        let (whole, frac) = (magnitude / 100, magnitude % 100);
        let grouped = {
            let plain = whole.to_string();
            let mut out = String::new();
            for (i, c) in plain.chars().enumerate() {
                if i > 0 && (plain.len() - i) % 3 == 0 {
                    out.push(',');
                }
                out.push(c);
            }
            out
        };
        let body = match style % 3 {
            0 => format!("{whole}.{frac:02}"),
            1 => format!("{grouped}.{frac:02}"),
            _ => format!("${grouped}.{frac:02}"),
        };
        let cell = if cents_in < 0 {
            if style >= 3 || body.starts_with('$') { format!("({body})") } else { format!("-{body}") }
        } else {
            body.clone()
        };
        if cents_in == 0 {
            prop_assert_eq!(parse_bank_csv(&format!("2026-01-05,x,\"{cell}\"\n")).unwrap().len(), 0);
        } else {
            prop_assert_eq!(three(&cell).unwrap(), Decimal::new(cents_in, 2), "{}", cell);
            // Money out / money in: only the positive spelling is a column cell.
            let column = four(&body, "").unwrap();
            prop_assert_eq!(column, [Decimal::new(-(magnitude as i64), 2)]);
            let column = four("", &body).unwrap();
            prop_assert_eq!(column, [Decimal::new(magnitude as i64, 2)]);
            let minus = format!("-{body}");
            let parens = format!("({body})");
            prop_assert!(four("", &minus).is_err());
            prop_assert!(four(&parens, "").is_err());
        }
        // A third place that is not zero is a fraction of a cent.
        let third = format!("{whole}.{frac:02}{extra}");
        prop_assert!(three(&third).is_err(), "{}", third);
        // A comma in the wrong place is never a thousands separator.
        let bad = match position {
            0 => format!("{whole},{frac:02}"),
            1 => format!("{whole}${frac:02}"),
            _ => format!("{whole},{extra}"),
        };
        prop_assert!(three(&bad).is_err(), "{}", bad);
    }
}
