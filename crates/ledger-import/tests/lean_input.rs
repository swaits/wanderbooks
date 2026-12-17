//! Differential test of the original text, before any decimal rounding.
//! The language shared by all seven paths is canonical signed decimal.
//! CSV-specific adornments and machine overflow have their own tests.
use ledger_core::settings::decimal;
use ledger_import::{BankCsvOptions, parse_bank_csv, parse_bank_csv_mapped};
use rust_decimal::Decimal;
use std::{path::Path, process::Command};

#[test]
#[ignore = "just lean-model builds and runs the pinned Lean package"]
fn the_book_and_all_bank_columns_agree_with_bookspec_in_cents() {
    let output = Command::new("lake")
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../verify/lean"))
        .args(["env", "lean", "--run", "CheckInput.lean"])
        .output()
        .expect("lake is required");
    let table = String::from_utf8(output.stdout).unwrap();
    assert!(
        output.status.success(),
        "{table}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut count = 0;
    for row in table.lines() {
        let [s, signed, out, incoming]: [&str; 4] =
            row.split('\t').collect::<Vec<_>>().try_into().unwrap();
        let expected =
            |v: &str| (v != "refuse").then(|| Decimal::new(v.parse::<i64>().unwrap(), 2));
        let book = decimal(s).filter(|v| v.normalize().scale() <= 2);
        assert_eq!(book, expected(signed), "book input {s}");
        for (columns, answer) in [
            (format!(r#""{s}""#), signed),
            (format!(r#""{s}","#), out),
            (format!(r#","{s}""#), incoming),
        ] {
            let csv = format!("2026-01-01,Test,{columns}\n");
            let mapped = parse_bank_csv_mapped(&csv, &BankCsvOptions::default())
                .ok()
                .map(|r| r.totals.net);
            assert_eq!(mapped, expected(answer), "reviewed bank columns {columns}");
            let actual = parse_bank_csv(&csv).ok().map(|rows| match &rows[..] {
                [] => Decimal::ZERO,
                [transaction] => transaction.amount,
                _ => panic!("one row became several"),
            });
            assert_eq!(actual, expected(answer), "bank columns {columns}");
        }
        count += 1;
    }
    assert_eq!(count, 15 + 128 * 8 * 2);
    println!("{count} input strings agreed across seven paths");
}
