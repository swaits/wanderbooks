//! A journaled amount or share an earlier version read still reads at that
//! value, while new intake takes a number whole or refuses it.
//!
//! ```text
//! GOAL: replay and intake keep their two contracts apart.
//! SOURCE: BS-entry-4 and WB-entry-1 (an old line replays to the same
//!         figures); BS-entry-7 (new intake refuses rather than rounds).
//! INVARIANTS:
//!   1. Replay takes exactly the strings it always took: plain digits the
//!      decimal type holds, rounded to its places when they are too many.
//!   2. The value in use is the one replay read: never a zero threshold,
//!      never dropped members.
//!   3. Intake still refuses every one of those longer strings.
//! ```

use chrono::NaiveDate;
use ledger_core::evidence::Policy;
use ledger_core::settings::{Change, Settings, Source, check, decimal, key, parse_share, shape};
use proptest::prelude::*;
use rust_decimal::Decimal;
use serde_json::{Value, json};

const THRESHOLD: &str = "policy.evidence.threshold";
const MEMBERS: &str = "company.members";

fn src() -> Source {
    Source {
        decided_by: "Owner".into(),
        decided_on: NaiveDate::from_ymd_opt(2026, 10, 17).unwrap(),
        citation: None,
        note: None,
    }
}

fn change(k: &str, v: Value) -> Change {
    Change {
        key: k.into(),
        value: Some(v),
    }
}

/// Settings replayed from one journaled value.
fn replayed(k: &str, v: Value) -> Result<Settings, String> {
    let mut s = Settings::default();
    s.apply(&[change(k, v)], &src(), 7)?;
    Ok(s)
}

fn dec(s: &str) -> Decimal {
    Decimal::from_str_exact(s).unwrap()
}

fn two_members(a: &str, b: &str) -> Value {
    json!([
        {"name": "A", "share": a, "capital_account": "3000"},
        {"name": "B", "share": b, "capital_account": "3001"},
    ])
}

/// Thresholds longer than the decimal type, and the value (worked by hand:
/// half away from zero at the last place it holds) they always had.
const LONG_AMOUNTS: &[(&str, &str)] = &[
    // The 29th place below, at and above the midpoint.
    (
        "25.000000000000000000000000000001",
        "25.000000000000000000000000000",
    ),
    ("0.00000000000000000000000000004", "0"),
    (
        "0.00000000000000000000000000005",
        "0.0000000000000000000000000001",
    ),
    // A carry through every nine.
    ("24.99999999999999999999999999999", "25"),
    // Leading zeros before a number that rounds.
    ("00024.99999999999999999999999999999", "25"),
    // The coefficient fills (96 bits) before the 28th place.
    (
        "79228162514264337593543950.3351",
        "79228162514264337593543950.335",
    ),
    ("-0.00000000000000000000000000001", "0"),
];

#[test]
fn a_long_journaled_threshold_keeps_its_value_in_use() {
    for (text, value) in LONG_AMOUNTS {
        let s = replayed(THRESHOLD, json!(text)).unwrap_or_else(|e| panic!("{text}: {e}"));
        assert_eq!(Policy::from_settings(&s).threshold, dec(value), "{text}");
        // Every reader of the text takes it exactly.
        assert_eq!(decimal(s.receipt_threshold().unwrap()), Some(dec(value)));
        // New intake refuses the same text.
        assert_eq!(decimal(text), None, "{text}");
        assert!(check(key(THRESHOLD).unwrap(), &json!(text)).is_err());
    }
}

#[test]
fn long_journaled_shares_keep_their_members() {
    // 2/3 and 1/3 to 30 places: rounded to 28, they still sum to 1.
    let v = two_members(
        "0.666666666666666666666666666667",
        "0.333333333333333333333333333333",
    );
    let s = replayed(MEMBERS, v.clone()).unwrap();
    let m = s.company("USD").members;
    assert_eq!(m.len(), 2);
    assert_eq!(m[0].share, dec("0.6666666666666666666666666667"));
    assert_eq!(m[1].share, dec("0.3333333333333333333333333333"));
    assert_eq!(m[0].share + m[1].share, Decimal::ONE);
    assert!(check(key(MEMBERS).unwrap(), &v).is_err());
    // What the books hold in use is itself good intake, and no change.
    let held = s.get(MEMBERS).unwrap().value.clone();
    assert!(
        s.check_changes(&[change(MEMBERS, held)], &src())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn text_the_reader_takes_whole_is_kept_as_journaled() {
    for text in [
        "25.00",
        "0.00",
        "025.00",
        "-0",
        "25.000000000000000000000000000000000",
    ] {
        let s = replayed(THRESHOLD, json!(text)).unwrap();
        assert_eq!(s.receipt_threshold(), Some(text));
    }
}

#[test]
fn replay_takes_no_spelling_it_never_took() {
    for text in [
        "",
        " ",
        "25%",
        "+5",
        ".5",
        "5.",
        "1e3",
        "1_000",
        "1,000",
        " 25.00",
        "--1",
        "0.00000000000000000000000000001x",
        "0.0000000000000000000000000000_1",
        "0.00000000000000000000000000001%",
        "1.0.0",
        // Past 96 bits with no place to give up.
        "79228162514264337593543950336",
    ] {
        assert!(replayed(THRESHOLD, json!(text)).is_err(), "{text:?}");
        assert!(
            replayed(MEMBERS, two_members(text, "0.5")).is_err(),
            "{text:?}"
        );
    }
    assert!(replayed(THRESHOLD, json!(25.0)).is_err());
    // A share that rounds to 0, or to more than 1, was never in (0, 1].
    for share in [
        "0.00000000000000000000000000004",
        "1.00000000000000000000000000005",
    ] {
        assert!(replayed(MEMBERS, two_members(share, "0.5")).is_err());
    }
}

/// A percentage is intake text only: every version journaled the share it
/// came to, so replay never sees one.
#[test]
fn a_percentage_is_journaled_as_its_share() {
    let v = check(key(MEMBERS).unwrap(), &two_members("12.5%", "87.5%")).unwrap();
    assert_eq!(v[0]["share"], json!("0.125"));
    assert!(parse_share("A", "33.33333333333333333333333333333%").is_err());
}

#[test]
fn one_bad_value_still_changes_nothing() {
    let mut s = replayed(THRESHOLD, json!("10.00")).unwrap();
    let before = s.clone();
    let changes = [
        change(THRESHOLD, json!("24.99999999999999999999999999999")),
        change(MEMBERS, two_members("+0.5", "0.5")),
    ];
    assert!(s.apply(&changes, &src(), 8).is_err());
    assert_eq!(s, before);
}

proptest! {
    /// The oracle is the reader every earlier version used: the plain-digits
    /// grammar, then the decimal type's own rounding parser.
    #[test]
    fn replay_reads_as_earlier_versions_did(
        text in prop_oneof!["-?[0-9]{1,32}(\\.[0-9]{1,40})?", "0\\.[0-9]{26,32}", "[-+0-9._e]{0,8}"]
    ) {
        let digits = text.strip_prefix('-').unwrap_or(&text);
        let (w, f) = digits.split_once('.').unwrap_or((digits, "0"));
        let plain = [w, f].iter().all(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()));
        let old: Option<Decimal> = if plain { text.parse().ok() } else { None };
        let k = key(THRESHOLD).unwrap();
        prop_assert_eq!(shape(k, &json!(text)).is_ok(), old.is_some());
        if let Some(old) = old {
            let s = replayed(THRESHOLD, json!(text)).unwrap();
            prop_assert_eq!(Policy::from_settings(&s).threshold, old);
        }
    }

    /// Whatever value a writer held, the text it journaled reads whole, and
    /// replay keeps it letter for letter.
    #[test]
    fn every_string_a_writer_made_reads_whole(m in 0i128..(1i128 << 96), scale in 0u32..=28) {
        let d = Decimal::from_i128_with_scale(m, scale);
        for (text, value) in [(d.to_string(), d), (d.normalize().to_string(), d)] {
            prop_assert_eq!(decimal(&text), Some(value));
            let s = replayed(THRESHOLD, json!(text)).unwrap();
            prop_assert_eq!(s.receipt_threshold(), Some(text.as_str()));
        }
    }
}
