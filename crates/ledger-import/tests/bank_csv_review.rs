//! Adversarial tests for bank/card CSV mapping, inversion, split fields,
//! TIN masking, and exact kernel totals (`ledger_import::bank_csv_review`).

use chrono::NaiveDate;
use ledger_import::{
    AmountColumns, BankCsvColumns, BankCsvDirection, BankCsvError, BankCsvMapError, BankCsvOptions,
    DateOrder, ResolvedAmountMode, compute_totals, parse_bank_csv_mapped,
};
use rust_decimal::Decimal;
use std::str::FromStr;

fn dec(s: &str) -> Decimal {
    Decimal::from_str(s).unwrap()
}

fn d(y: i32, m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, day).unwrap()
}

#[test]
fn scenario_01_explicit_header_mapping_with_extra_columns_and_blank_lines() {
    let csv = "\u{FEFF}Transaction Date,Post Date,Description,Category,Type,Amount,Memo\n\
               03/15/2026,03/16/2026,Blue Bottle Coffee,Food & Drink,Sale,-6.75,Morning latte\n\
               \n\
               03/18/2026,03/19/2026,Stripe Payout,Income,Deposit,1250.00,March batch\n\
               03/20/2026,03/21/2026,Zero adjustment,Other,Fee,0.00,Ignored\n";
    let opts = BankCsvOptions {
        date_order: None,
        columns: Some(BankCsvColumns {
            date: "Transaction Date".into(),
            description: "Description".into(),
            amount: AmountColumns::Signed {
                column: "Amount".into(),
                positive_purchases: false,
            },
            has_header: None,
            extra_columns: vec!["Category".into(), "Memo".into()],
        }),
        positive_purchases: None,
    };
    let got = parse_bank_csv_mapped(csv, &opts).unwrap();
    assert_eq!(got.column_count, 7);
    assert_eq!(got.headers[0], "Transaction Date");
    assert!(got.mapping.has_header);
    assert!(got.mapping.explicit_columns);
    assert_eq!(got.mapping.date_order, DateOrder::MonthFirst);
    assert_eq!(got.skipped_zero_rows, vec![5]);
    assert_eq!(got.rows.len(), 2);

    assert_eq!(got.rows[0].source_row, 2);
    assert_eq!(got.rows[0].date, d(2026, 3, 15));
    assert_eq!(got.rows[0].description, "Blue Bottle Coffee");
    assert_eq!(got.rows[0].amount, dec("-6.75"));
    assert_eq!(got.rows[0].direction, BankCsvDirection::Out);
    assert_eq!(got.rows[0].extra["Category"], "Food & Drink");
    assert_eq!(got.rows[0].extra["Memo"], "Morning latte");

    assert_eq!(got.rows[1].source_row, 4);
    assert_eq!(got.rows[1].date, d(2026, 3, 18));
    assert_eq!(got.rows[1].amount, dec("1250.00"));
    assert_eq!(got.rows[1].direction, BankCsvDirection::In);

    assert_eq!(got.totals.money_in, dec("1250.00"));
    assert_eq!(got.totals.money_out, dec("6.75"));
    assert_eq!(got.totals.net, dec("1243.25"));
}

#[test]
fn scenario_02_headerless_one_based_column_indices_and_bounds() {
    let csv = "2026-04-01,REF-1,Whole Foods,Austin,-84.32,Card\n\
               2026-04-02,REF-2,Client Wire,NYC,500.00,ACH\n";
    let opts = BankCsvOptions {
        date_order: None,
        columns: Some(BankCsvColumns {
            date: "1".into(),
            description: "3".into(),
            amount: AmountColumns::Signed {
                column: "5".into(),
                positive_purchases: false,
            },
            has_header: Some(false),
            extra_columns: vec!["2".into(), "6".into()],
        }),
        positive_purchases: None,
    };
    let got = parse_bank_csv_mapped(csv, &opts).unwrap();
    assert!(!got.mapping.has_header);
    assert!(got.headers.is_empty());
    assert_eq!(got.rows.len(), 2);
    assert_eq!(got.rows[0].source_row, 1);
    assert_eq!(got.rows[0].description, "Whole Foods");
    assert_eq!(got.rows[0].extra["Column 2"], "REF-1");
    assert_eq!(got.rows[0].extra["Column 6"], "Card");

    // Header name with has_header=false is refused.
    let bad_name = BankCsvOptions {
        columns: Some(BankCsvColumns {
            date: "Date".into(),
            description: "3".into(),
            amount: AmountColumns::Signed {
                column: "5".into(),
                positive_purchases: false,
            },
            has_header: Some(false),
            extra_columns: vec![],
        }),
        ..Default::default()
    };
    assert!(matches!(
        parse_bank_csv_mapped(csv, &bad_name),
        Err(BankCsvMapError::Mapping(_))
    ));

    // Zero or out-of-range column index is refused.
    for bad in ["0", "7"] {
        let opts = BankCsvOptions {
            columns: Some(BankCsvColumns {
                date: bad.into(),
                description: "3".into(),
                amount: AmountColumns::Signed {
                    column: "5".into(),
                    positive_purchases: false,
                },
                has_header: Some(false),
                extra_columns: vec![],
            }),
            ..Default::default()
        };
        assert!(matches!(
            parse_bank_csv_mapped(csv, &opts),
            Err(BankCsvMapError::Mapping(_))
        ));
    }
}

#[test]
fn scenario_03_duplicate_headers_refused_by_name_accepted_by_number() {
    let csv = "Date,Description,Amount,Amount\n\
               2026-04-01,Office Depot,-45.00,999.00\n";
    let by_name = BankCsvOptions {
        columns: Some(BankCsvColumns {
            date: "Date".into(),
            description: "Description".into(),
            amount: AmountColumns::Signed {
                column: "Amount".into(),
                positive_purchases: false,
            },
            has_header: Some(true),
            extra_columns: vec![],
        }),
        ..Default::default()
    };
    let err = parse_bank_csv_mapped(csv, &by_name)
        .unwrap_err()
        .to_string();
    assert!(err.contains("more than one header"), "{err}");
    assert!(err.contains("3, 4"), "{err}");

    let by_num = BankCsvOptions {
        columns: Some(BankCsvColumns {
            date: "Date".into(),
            description: "Description".into(),
            amount: AmountColumns::Signed {
                column: "3".into(),
                positive_purchases: false,
            },
            has_header: Some(true),
            extra_columns: vec![],
        }),
        ..Default::default()
    };
    let got = parse_bank_csv_mapped(csv, &by_num).unwrap();
    assert_eq!(got.rows[0].amount, dec("-45.00"));
}

#[test]
fn scenario_04_distinct_column_roles_and_positive_purchases_split_refusal() {
    let csv = "Date,Description,Withdrawal,Deposit\n2026-04-01,Coffee,4.50,\n";
    // Overlapping role: date == description.
    let overlap = BankCsvOptions {
        columns: Some(BankCsvColumns {
            date: "Date".into(),
            description: "Date".into(),
            amount: AmountColumns::Split {
                money_out: "Withdrawal".into(),
                money_in: "Deposit".into(),
            },
            has_header: Some(true),
            extra_columns: vec![],
        }),
        ..Default::default()
    };
    assert!(matches!(
        parse_bank_csv_mapped(csv, &overlap),
        Err(BankCsvMapError::Mapping(_))
    ));

    // money_out == money_in refused.
    let same_split = BankCsvOptions {
        columns: Some(BankCsvColumns {
            date: "Date".into(),
            description: "Description".into(),
            amount: AmountColumns::Split {
                money_out: "Withdrawal".into(),
                money_in: "Withdrawal".into(),
            },
            has_header: Some(true),
            extra_columns: vec![],
        }),
        ..Default::default()
    };
    assert!(matches!(
        parse_bank_csv_mapped(csv, &same_split),
        Err(BankCsvMapError::Mapping(_))
    ));

    // positive_purchases=true on explicit split columns refused.
    let inv_split = BankCsvOptions {
        columns: Some(BankCsvColumns {
            date: "Date".into(),
            description: "Description".into(),
            amount: AmountColumns::Split {
                money_out: "Withdrawal".into(),
                money_in: "Deposit".into(),
            },
            has_header: Some(true),
            extra_columns: vec![],
        }),
        positive_purchases: Some(true),
        date_order: None,
    };
    assert!(matches!(
        parse_bank_csv_mapped(csv, &inv_split),
        Err(BankCsvMapError::Mapping(_))
    ));

    // positive_purchases=true on legacy 4-column split CSV also refused.
    let inv_legacy_split = BankCsvOptions {
        positive_purchases: Some(true),
        ..Default::default()
    };
    assert!(matches!(
        parse_bank_csv_mapped(csv, &inv_legacy_split),
        Err(BankCsvMapError::Mapping(_))
    ));
}

#[test]
fn scenario_05_split_columns_zero_tolerance_vs_negative_and_both_nonzero_refusal() {
    let csv = "Posted,Merchant,Card,Debit,Credit\n\
               2026-04-01,Airline,1234,320.00,0.00\n\
               2026-04-02,Refund,1234,0.00,45.50\n\
               2026-04-03,Zero Row,1234,0.00,0.00\n";
    let opts = BankCsvOptions {
        columns: Some(BankCsvColumns {
            date: "Posted".into(),
            description: "Merchant".into(),
            amount: AmountColumns::Split {
                money_out: "Debit".into(),
                money_in: "Credit".into(),
            },
            has_header: Some(true),
            extra_columns: vec![],
        }),
        ..Default::default()
    };
    let got = parse_bank_csv_mapped(csv, &opts).unwrap();
    assert_eq!(got.rows.len(), 2);
    assert_eq!(got.rows[0].amount, dec("-320.00"));
    assert_eq!(got.rows[1].amount, dec("45.50"));
    assert_eq!(got.skipped_zero_rows, vec![4]);
    assert_eq!(got.totals.money_in, dec("45.50"));
    assert_eq!(got.totals.money_out, dec("320.00"));
    assert_eq!(got.totals.net, dec("-274.50"));

    // Negative value in explicit money_out column refused.
    let neg_out = "Posted,Merchant,Card,Debit,Credit\n2026-04-01,Airline,1234,-10.00,\n";
    assert!(matches!(
        parse_bank_csv_mapped(neg_out, &opts),
        Err(BankCsvMapError::Mapping(_))
    ));

    // Both split columns nonzero refused.
    let both = "Posted,Merchant,Card,Debit,Credit\n2026-04-01,Airline,1234,10.00,5.00\n";
    assert!(matches!(
        parse_bank_csv_mapped(both, &opts),
        Err(BankCsvMapError::Csv(BankCsvError::Csv(_)))
    ));
}

#[test]
fn scenario_06_positive_purchases_inversion_for_credit_card_exports() {
    // Amex-style export: purchases are positive, payments/refunds are negative.
    let csv = "Date,Description,Card Member,Amount\n\
               2026-04-01,AWS Cloud Services,Alice,149.99\n\
               2026-04-03,Autopay Payment - Thank You,Alice,-500.00\n\
               2026-04-05,Hotel Credit,Alice,-25.00\n";
    let opts = BankCsvOptions {
        columns: Some(BankCsvColumns {
            date: "Date".into(),
            description: "Description".into(),
            amount: AmountColumns::Signed {
                column: "Amount".into(),
                positive_purchases: true,
            },
            has_header: Some(true),
            extra_columns: vec!["Card Member".into()],
        }),
        positive_purchases: Some(true),
        date_order: None,
    };
    let got = parse_bank_csv_mapped(csv, &opts).unwrap();
    assert!(matches!(
        got.mapping.amount,
        ResolvedAmountMode::Signed {
            positive_purchases: true,
            ..
        }
    ));
    assert_eq!(got.rows[0].amount, dec("-149.99"));
    assert_eq!(got.rows[0].direction, BankCsvDirection::Out);
    assert_eq!(got.rows[1].amount, dec("500.00"));
    assert_eq!(got.rows[1].direction, BankCsvDirection::In);
    assert_eq!(got.rows[2].amount, dec("25.00"));
    assert_eq!(got.rows[2].direction, BankCsvDirection::In);
    assert_eq!(got.totals.money_in, dec("525.00"));
    assert_eq!(got.totals.money_out, dec("149.99"));
    assert_eq!(got.totals.net, dec("375.01"));
}

#[test]
fn scenario_07_legacy_4col_swapped_headers_and_over_4_cols_hint() {
    let swapped = "Date,Description,Deposit,Withdrawal\n2026-04-01,Coffee,4.50,\n";
    let got = parse_bank_csv_mapped(swapped, &BankCsvOptions::default()).unwrap();
    assert!(got.suspected_swapped_split_headers);

    let five_cols = "Date,Description,Category,Amount,Memo\n2026-04-01,Coffee,Food,-4.50,x\n";
    let err = parse_bank_csv_mapped(five_cols, &BankCsvOptions::default())
        .unwrap_err()
        .to_string();
    assert!(err.contains("expected 3 or 4 columns, found 5"), "{err}");
    assert!(err.contains("books.preview_bank_csv"), "{err}");
}

#[test]
fn scenario_08_date_order_ambiguity_and_tin_masking_in_extra_columns() {
    let csv = "Date,Description,Amount,Memo\n\
               03/04/2026,ACH 000-00-0000 payroll,-100.00,Ref 12-3456789\n";
    let cols = BankCsvColumns {
        date: "Date".into(),
        description: "Description".into(),
        amount: AmountColumns::Signed {
            column: "Amount".into(),
            positive_purchases: false,
        },
        has_header: Some(true),
        extra_columns: vec!["Memo".into()],
    };
    // Ambiguous slash date refused without date_order.
    assert!(matches!(
        parse_bank_csv_mapped(
            csv,
            &BankCsvOptions {
                columns: Some(cols.clone()),
                date_order: None,
                positive_purchases: None,
            }
        ),
        Err(BankCsvMapError::Csv(BankCsvError::DateOrderUnknown(_)))
    ));

    let got = parse_bank_csv_mapped(
        csv,
        &BankCsvOptions {
            columns: Some(cols),
            date_order: Some(DateOrder::DayFirst),
            positive_purchases: None,
        },
    )
    .unwrap();
    assert_eq!(got.rows[0].date, d(2026, 4, 3));
    assert_eq!(got.rows[0].as_written, "ACH 000-00-0000 payroll");
    assert!(!ledger_core::settings::holds_printed_tin(
        &got.rows[0].description
    ));
    assert!(!ledger_core::settings::holds_printed_tin(
        &got.rows[0].extra["Memo"]
    ));
    assert_eq!(got.masked.len(), 1);
    assert_eq!(got.extra_masked.len(), 1);
}

#[test]
fn scenario_09_exact_totals_refuse_overflow_without_panicking() {
    let err = compute_totals([Decimal::MAX, Decimal::ONE]).unwrap_err();
    assert!(matches!(err, BankCsvMapError::AmountOverflow(_)), "{err:?}");

    let exact = compute_totals([dec("100.01"), dec("-40.02"), dec("0.01"), dec("-60.00")]).unwrap();
    assert_eq!(exact.money_in, dec("100.02"));
    assert_eq!(exact.money_out, dec("100.02"));
    assert_eq!(exact.net, dec("0.00"));
}

#[test]
fn physical_lines_are_distinct_even_in_cr_only_files() {
    // One blank line, a quoted multiline description, a zero, then the
    // second nonzero bank row. A row decision must never name both.
    for end in ["\n", "\r\n", "\r"] {
        let csv = [
            "Date,Description,Amount",
            "",
            "2026-02-01,\"Cafe",
            "visit\",-5.00",
            "2026-02-02,Balance,0.00",
            "2026-02-03,Store 000-00-0000,-7.00",
            "",
        ]
        .join(end);
        let got = parse_bank_csv_mapped(&csv, &BankCsvOptions::default()).unwrap();
        assert_eq!(
            got.rows.iter().map(|r| r.source_row).collect::<Vec<_>>(),
            [3, 6],
            "{end:?}"
        );
        assert_eq!(got.skipped_zero_rows, [5]);
        let old = ledger_import::parse_bank_csv_masked(&csv, None).unwrap();
        assert_eq!(old.masked[0].line, 6);
        let chart = [
            "code,name,type,parent_code",
            "",
            "1000,Bank,asset,",
            "2100,Due 000-00-0000,liability,",
        ]
        .join(end);
        let msg = ledger_import::parse_chart_csv(&chart)
            .unwrap_err()
            .to_string();
        assert!(msg.contains("name cell of row 4"), "{msg}");
    }
}

#[test]
fn nonstandard_headings_do_not_establish_the_direction_or_the_amount() {
    for (head, row) in [
        ("Description,Amount,Memo", "Sale,75.00,"),
        ("Description,Amount,Balance", "Sale,75.00,0.00"),
        ("Description,Amount,Balance", "None,0.00,2000.00"),
        ("Description,Deposit,Debit", "Sale,75.00,"),
        ("Description,Amount,Amount", "Sale,75.00,"),
        ("Description,Balance", "Sale,2000.00"),
        ("Amount,Description", "75.00,1001"),
        ("Description,Withdrawal", "Coffee,4.50"),
        ("Description,In,Out", "Sale,75.00,"),
    ] {
        let csv = format!("Date,{head}\n2026-04-01,{row}\n");
        assert!(ledger_import::parse_bank_csv(&csv).is_err(), "{head}");
        assert!(
            ledger_import::parse_bank_csv_masked(&csv, None).is_err(),
            "{head}"
        );
        assert!(
            parse_bank_csv_mapped(&csv, &BankCsvOptions::default()).is_err(),
            "{head}"
        );
    }
}

#[test]
fn a_remapping_request_names_the_columns_but_masks_sensitive_headings() {
    let raw = "Date,Description,Amount,Ref 123-45-6789\n2026-04-01,Sale,75.00,\n";
    let why = parse_bank_csv_mapped(raw, &BankCsvOptions::default())
        .unwrap_err()
        .to_string();
    assert!(why.contains("Amount") && why.contains("Ref") && why.contains("6789"));
    assert!(!why.contains("123-45-6789"));
}
