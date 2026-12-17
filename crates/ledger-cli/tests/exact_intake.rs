//! Exact intake through the real server as an agent reaches it (BS-entry-7:
//! an amount the books cannot take exactly is refused, never rounded first).
//!
//! The law: an amount typed into `books.add_line` or read from a bank file
//! is taken to the cent it says or the call is refused and the journal is
//! byte for byte what it was; a bank file with one bad cell is refused
//! whole, with no draft made from the rows before it; a sign in a separate
//! money out or money in column is a contradiction, not a flip of direction.
//! The oracle is written here in strings and integers: it never asks a
//! `Decimal` what an amount means.

use common::{Books, Wire, answer_of};
use serde_json::json;

mod common;

fn setup(w: &mut Wire) {
    for (code, name, kind) in [("1000", "Bank", "asset"), ("6000", "Supplies", "expense")] {
        answer_of(&w.call(
            "books.add_account",
            json!({"code": code, "name": name, "account_type": kind}),
        ))
        .unwrap();
    }
}

fn draft(w: &mut Wire) -> u64 {
    answer_of(&w.call(
        "books.draft_entry",
        json!({"date": "2026-03-01", "description": "exact", "no_party_reason": "test"}),
    ))
    .unwrap()["entry_id"]
        .as_u64()
        .unwrap()
}

fn add(w: &mut Wire, entry: u64, amount: &str) -> Result<serde_json::Value, String> {
    answer_of(&w.call(
        "books.add_line",
        json!({"entry_id": entry, "account": "6000", "side": "debit", "amount": amount}),
    ))
}

fn import(w: &mut Wire, csv: &str) -> Result<serde_json::Value, String> {
    let up = w.upload(csv.as_bytes(), "bank.csv", "text/csv", "import");
    answer_of(&w.call(
        "books.import_bank_csv",
        json!({"upload_id": up, "bank_account_code": "1000", "default_offset_code": "6000"}),
    ))
}

/// A number that rounds to 12.50 is not 12.50: the line is refused, the entry
/// keeps no line, and the journal does not change by a byte.
#[test]
fn an_amount_that_would_be_rounded_is_refused_by_add_line() {
    let books = Books::new("exact-add-line");
    let mut w = books.session("test");
    setup(&mut w);
    let entry = draft(&mut w);
    let before = books.journal();
    for amount in [
        "12.49999999999999999999999999999",
        "12.50000000000000000000000000001",
        "0.00000000000000000000000000001",
        "79228162514264337593543950336",
        "99999999999999999999999999999999999999",
    ] {
        let why = add(&mut w, entry, amount).unwrap_err();
        assert!(why.contains("bad amount"), "{amount}: {why}");
        assert_eq!(
            books.journal(),
            before,
            "{amount}: a refusal writes nothing"
        );
    }
    // The foreign amount and the rate take the same reading.
    for (foreign, rate) in [
        ("12.49999999999999999999999999999", "1.5"),
        ("10.00", "1.49999999999999999999999999999"),
    ] {
        let why = answer_of(&w.call(
            "books.add_line",
            json!({"entry_id": entry, "account": "6000", "side": "debit", "amount": "0",
                   "foreign_currency": "EUR", "foreign_amount": foreign, "fx_rate": rate}),
        ))
        .unwrap_err();
        assert!(why.contains("bad amount"), "{foreign} x {rate}: {why}");
        assert_eq!(books.journal(), before);
    }
    // What is exact is taken, trailing zeros and all.
    add(&mut w, entry, "12.50").unwrap();
    add(&mut w, entry, "12.5000000000000000000000000000000").unwrap();
    let got = answer_of(&w.call("books.get_entry", json!({"entry_id": entry}))).unwrap();
    assert_eq!(got["lines"].as_array().unwrap().len(), 2, "{got}");
}

/// A bank file is read whole or not at all: one cell that cannot be taken
/// exactly refuses the file and no draft is made, though good rows come first.
#[test]
fn a_bank_file_with_one_inexact_or_contradictory_cell_makes_no_draft() {
    let books = Books::new("exact-import");
    let mut w = books.session("test");
    setup(&mut w);
    let before = books.journal();
    for (file, why) in [
        (
            "Date,Description,Amount\n2026-01-02,Good,-3.25\n2026-01-03,Vanishes,-0.00000000000000000000000000001\n",
            "bad amount",
        ),
        (
            "Date,Description,Amount\n2026-01-02,Good,-3.25\n2026-01-03,Rounds,12.49999999999999999999999999999\n",
            "bad amount",
        ),
        (
            "Date,Description,Amount\n2026-01-02,Good,-3.25\n2026-01-03,Comma,\"-12,50\"\n",
            "bad amount",
        ),
        (
            "Date,Description,Amount\n2026-01-02,Good,-3.25\n2026-01-03,Dollar,-12$50\n",
            "bad amount",
        ),
        (
            "Date,Description,Money out,Money in\n2026-01-02,Good,3.25,\n2026-01-03,Flip,-12.50,\n",
            "positive",
        ),
        (
            "Date,Description,Money out,Money in\n2026-01-02,Good,3.25,\n2026-01-03,Flip,,(12.50)\n",
            "positive",
        ),
    ] {
        let got = import(&mut w, file).unwrap_err();
        assert!(got.contains(why), "{file}: {got}");
        assert_eq!(
            books.journal(),
            before,
            "{file}: a refused file writes nothing"
        );
    }
}

/// The supported spellings still import, each to the cent it says and on
/// the side its sign (or its column) says.
#[test]
fn the_supported_bank_spellings_import_to_the_cent() {
    let books = Books::new("exact-import-good");
    let mut w = books.session("test");
    setup(&mut w);
    let csv = "Date,Description,Amount\n2026-01-02,A,\"-1,234.50\"\n2026-01-03,B,\"($12.50)\"\n2026-01-04,C,$7.00\n";
    let out = import(&mut w, csv).unwrap();
    assert_eq!(out["count"], 3, "{out}");
    let amounts: Vec<&str> = out["imported"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["amount"].as_str().unwrap())
        .collect();
    assert_eq!(amounts, ["-1234.50", "-12.50", "7.00"]);
    let csv =
        "Date,Description,Money out,Money in\n2026-02-02,D,\"1,000.00\",\n2026-02-03,E,,4.25\n";
    let out = import(&mut w, csv).unwrap();
    let amounts: Vec<&str> = out["imported"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["amount"].as_str().unwrap())
        .collect();
    assert_eq!(amounts, ["-1000.00", "4.25"]);
}

/// A small deterministic generator: the cases are the same on every run.
struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }
    fn digits(&mut self, n: usize) -> String {
        (0..n)
            .map(|_| char::from(b'0' + (self.next() % 10) as u8))
            .collect()
    }
}

/// 300 random decimals through the real server (the 2,000-case oracle run
/// is in `ledger-import`). The oracle: an amount of
/// at most two places is the cent it spells, and a draft keeps exactly that;
/// an amount with a nonzero digit past the 28th place is refused, whatever
/// it would round to, and writes nothing.
#[test]
fn random_decimals_are_exact_or_refused_at_the_protocol() {
    let books = Books::new("exact-random");
    let mut w = books.session("test");
    setup(&mut w);
    let mut rng = Lcg(0x5eed_0007);
    let (mut refused, mut taken) = (0usize, 0usize);

    // Refused: 29 to 40 places, a nonzero digit past the 28th.
    let entry = draft(&mut w);
    let before = books.journal();
    for _ in 0..150 {
        let n = 1 + (rng.next() % 9) as usize;
        let whole = rng.digits(n);
        let n = 29 + (rng.next() % 12) as usize;
        let mut frac = rng.digits(n);
        let last = frac.len() - 1 - (rng.next() as usize % (frac.len() - 28));
        frac.replace_range(
            last..=last,
            &char::from(b'1' + (rng.next() % 9) as u8).to_string(),
        );
        let amount = format!("{whole}.{frac}");
        let why = add(&mut w, entry, &amount).unwrap_err();
        assert!(why.contains("bad amount"), "{amount}: {why}");
        refused += 1;
    }
    assert_eq!(books.journal(), before, "every refusal wrote nothing");

    // Taken: up to two places, spelled with the places given.
    let mut entry = draft(&mut w);
    let mut in_entry = Vec::new();
    for i in 0..150 {
        let n = 1 + (rng.next() % 12) as usize;
        let whole = rng.digits(n);
        let whole_trim = whole.trim_start_matches('0');
        let places = (rng.next() % 3) as usize;
        let frac = rng.digits(places);
        let amount = if places == 0 {
            whole.clone()
        } else {
            format!("{whole}.{frac}")
        };
        // The oracle's cents, spelled: whole (no leading zeros) and two places.
        let spelled = format!(
            "{}.{}",
            if whole_trim.is_empty() {
                "0"
            } else {
                whole_trim
            },
            format!("{frac}00").get(..2).unwrap()
        );
        if spelled == "0.00" {
            // zero is no line
            assert!(add(&mut w, entry, &amount).is_err(), "{amount}");
            refused += 1;
            continue;
        }
        add(&mut w, entry, &amount).unwrap_or_else(|e| panic!("{amount}: {e}"));
        taken += 1;
        in_entry.push(spelled);
        if i % 30 == 29 {
            let got = answer_of(&w.call("books.get_entry", json!({"entry_id": entry}))).unwrap();
            let kept: Vec<&str> = got["lines"]
                .as_array()
                .unwrap()
                .iter()
                .map(|l| l["amount"].as_str().unwrap())
                .collect();
            assert_eq!(
                kept, in_entry,
                "the draft keeps the cents the oracle spelled"
            );
            in_entry.clear();
            entry = draft(&mut w);
        }
    }
    assert!(refused + taken >= 280, "reach: {refused} + {taken}");
}
