//! Financial statements and the accountant's reports, over any range,
//! split into months, quarters, or years, compared with a prior period.
//! Every amount drills down to the account's transactions for exactly the
//! dates behind it. Statements come from `ledger-core`; this module lays
//! them out.

pub mod model;
#[cfg(test)]
use crate::{books::Books, nav::ReportKind};
#[cfg(test)]
use model::*;
pub use model::{Columns, Compare, Range, Setup, decision_text};

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;
    use ledger_core::AccountType;
    use ledger_core::reports::general_ledger;
    use rust_decimal::Decimal;

    /// A report shows the range and split chosen: last year's P&L by
    /// month has a column for each of last year's months, not this year's.
    #[test]
    fn a_report_shows_the_range_and_split_chosen() {
        use crate::test_support::{Build, d};
        let mut b = Build::new("report-range");
        let (cash, capital, rent) = (b.cash, b.capital, b.rent);
        b.post(d(2025, 1, 2), cash, capital, 1_000_000);
        b.post(d(2025, 3, 2), rent, cash, 10_000);
        let (_dir, books) = b.books();
        let setup = Setup {
            range: Range::Custom(d(2025, 1, 1), d(2025, 12, 31)),
            columns: Columns::Month,
            ..Setup::default()
        };
        let built = build(&books, ReportKind::ProfitAndLoss, &setup);
        let columns = &built.table().unwrap().columns;
        assert!(columns.iter().any(|c| c == "Mar 2025"), "{columns:?}");
        assert!(!columns.iter().any(|c| c == "Mar 2026"), "{columns:?}");
    }

    /// prior: the period before, as long as the range in days, ending the
    /// day before it starts; or the same days a year before; none before
    /// chrono's first day.
    #[test]
    fn the_prior_period_is_as_long_and_just_before() {
        let d = |y, m, day| NaiveDate::from_ymd_opt(y, m, day).unwrap();
        let mut st = Setup::default();
        assert_eq!(prior(&st, d(2026, 4, 1), d(2026, 6, 30)), None);
        st.compare = Compare::PriorPeriod;
        // 91 days: the 91 days through March 31.
        assert_eq!(
            prior(&st, d(2026, 4, 1), d(2026, 6, 30)),
            Some((d(2025, 12, 31), d(2026, 3, 31)))
        );
        assert_eq!(
            prior(&st, d(2026, 3, 1), d(2026, 3, 1)),
            Some((d(2026, 2, 28), d(2026, 2, 28)))
        );
        assert_eq!(prior(&st, NaiveDate::MIN, d(2026, 1, 1)), None);
        st.compare = Compare::PriorYear;
        assert_eq!(
            prior(&st, d(2026, 4, 1), d(2026, 6, 30)),
            Some((d(2025, 4, 1), d(2025, 6, 30)))
        );
        assert_eq!(prior(&st, NaiveDate::MIN, d(2026, 1, 1)), None);
    }

    /// The change column: no percent of a zero or negative base.
    #[test]
    fn a_change_from_a_negative_base_has_no_percent() {
        let table = |now: i64, prior: i64| {
            let mut t = Table::new(vec!["Now".into(), "Prior".into()]);
            t.row(
                Kind::Line,
                "Rent",
                vec![Cell::of(Decimal::from(now)), Cell::of(Decimal::from(prior))],
            );
            t.add_change();
            t
        };
        // From a positive base: (150 - 100) / 100 = 50.0%.
        assert_eq!(
            table(150, 100).rows[0].cells[3].value,
            Some(Decimal::new(500, 1))
        );
        // From a negative or zero base: a change, but no percent.
        assert_eq!(table(-50, -100).rows[0].cells[3].value, None);
        assert_eq!(table(50, 0).rows[0].cells[3].value, None);
        // A share of negative income adds no column at all.
        let mut t = Table::new(vec!["Now".into()]);
        t.row(
            Kind::Subtotal,
            "Total income",
            vec![Cell::of(Decimal::from(-100))],
        );
        t.add_share_of_income();
        assert_eq!(t.columns.len(), 1);
    }

    /// too_many_columns: a split's column count, counted from the months
    /// (each started interval a column), only when past MAX_COLUMNS.
    #[test]
    fn too_many_columns_counts_the_columns_only_past_the_limit() {
        let d = |y, m, day| NaiveDate::from_ymd_opt(y, m, day).unwrap();
        assert_eq!(
            too_many_columns(d(2006, 1, 1), d(2026, 12, 31), Columns::Total),
            None
        );
        // 240 months, January 2007 through December 2026: at the limit.
        assert_eq!(
            too_many_columns(d(2007, 1, 15), d(2026, 12, 1), Columns::Month),
            None
        );
        // 241 months.
        assert_eq!(
            too_many_columns(d(2006, 12, 31), d(2026, 12, 1), Columns::Month),
            Some(241)
        );
        // 3,000 years by quarter, and by year.
        assert_eq!(
            too_many_columns(d(-500, 2, 1), d(2499, 11, 30), Columns::Quarter),
            Some((2999 * 12 + 9) / 3 + 1)
        );
        assert_eq!(
            too_many_columns(d(-500, 2, 1), d(2499, 11, 30), Columns::Year),
            Some((2999 * 12 + 9) / 12 + 1)
        );
        assert_eq!(
            too_many_columns(d(2000, 1, 1), d(2239, 12, 31), Columns::Year),
            None
        );
    }
    use super::*;

    /// A test's dir, removed when the test ends, pass or panic.
    struct TestDir(std::path::PathBuf);

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// The fixed asset register report's columns are the register's: each
    /// held asset's cost, depreciation scheduled and posted, book value,
    /// §723 basis, depreciable basis and built-in gain (ledger-core's
    /// Asset::basis_figures), the totals its totals, and its rule (cited)
    /// in the detail.
    #[test]
    fn asset_register_report_carries_tax_basis() {
        let today = NaiveDate::from_ymd_opt(2026, 10, 12).unwrap();
        let dir = std::env::temp_dir().join(format!("ledger-gui-tax-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _cleanup = TestDir(dir.clone());
        crate::demo::build(&dir, today).unwrap();
        let b = crate::data::load_once(&crate::data::Source {
            data_dir: dir.join("books-data"),
            today: Some(today),
        })
        .unwrap();
        let r = ledger_core::fixed_asset_register(&b.ledger, today).unwrap();
        assert!(!r.rows.is_empty(), "the demo has an asset");
        assert_eq!(r.missing_basis, 0, "the demo's asset has a tax basis");
        let t = asset_register(&b, today);
        assert_eq!(
            t.columns,
            [
                "Cost",
                "Posted",
                "Book value",
                "Scheduled",
                "§723 basis",
                "Depr. basis",
                "Built-in gain"
            ]
        );
        for x in &r.rows {
            let a = b.ledger.get_asset(x.asset_id).unwrap();
            let f = a.basis_figures().unwrap().unwrap();
            let row = t
                .rows
                .iter()
                .find(|row| row.kind == Kind::Line && row.label.contains(&x.description))
                .expect("a line per asset");
            let v: Vec<Option<Decimal>> = row.cells.iter().map(|c| c.value).collect();
            assert_eq!(
                v,
                [
                    Some(x.cost),
                    Some(x.accumulated_posted),
                    Some(x.book_value),
                    Some(x.accumulated_scheduled),
                    f.tax_basis_723,
                    Some(f.depreciable_basis),
                    f.built_in_gain_704c,
                ]
            );
            assert_eq!(x.book_value, x.cost - x.accumulated_posted);
            assert!(row.detail.contains("tax basis: Purchase"), "{}", row.detail);
        }
        let total = t.rows.iter().find(|row| row.label == "Total held").unwrap();
        assert_eq!(total.cells[5].value, Some(r.total_depreciable_basis));
        assert_eq!(total.cells[5].value, r.rows[0].depreciable_basis);
        assert_eq!(total.cells[1].value, Some(r.total_accumulated_posted));
        assert_eq!(total.cells[2].value, Some(r.total_book_value));
        assert_eq!(total.cells[3].value, Some(r.total_accumulated_scheduled));
        assert!(
            t.rows
                .iter()
                .all(|row| row.cells.is_empty() || row.cells.len() == 7)
        );
        assert!(
            t.rows
                .iter()
                .any(|row| row.kind == Kind::Note && row.label.contains("fair market value"))
        );
    }

    /// A two-member LLC's first weeks (Member A and Member B, generic
    /// vendors, every amount and date made up): cash contributions,
    /// expenses the members paid personally (borrowed and spent, D-42) and
    /// their reimbursement, property contributed (one contribution
    /// reversed), a card, and a bank loan left out of the financing
    /// setting. Settings journaled: cash 1000, financing 2100, the members
    /// on 3000 and 3001.
    fn two_member_llc_shape(tag: &str) -> (crate::test_support::TempDir, Books) {
        use crate::test_support::{Build, d};
        let mut b = Build::new(tag);
        let mut add =
            |code: &str, name: &str, ty| b.s.add_account(code, name, ty, None, false).unwrap();
        let equipment = add("1500", "Equipment", AccountType::Asset);
        let accum = add("1510", "Accumulated Depreciation", AccountType::Asset);
        let card = add("2050", "Business Card", AccountType::Liability);
        let due = add("2100", "Due to Members", AccountType::Liability);
        let loan = add("2500", "Bank Loan", AccountType::Liability);
        let member_b = add("3001", "Capital — Member B", AccountType::Equity);
        let depr = add("6500", "Depreciation Expense", AccountType::Expense);
        let toml = "[company]\nname = \"Acme LLC\"\n\
            [[company.members]]\nname = \"Member A\"\nshare = \"50%\"\ncapital_account = \"3000\"\n\
            [[company.members]]\nname = \"Member B\"\nshare = \"50%\"\ncapital_account = \"3001\"\n\
            [books]\ncash_accounts = [\"1000\"]\nfinancing_accounts = [\"2100\"]\n";
        let import =
            ledger_config::codec::import(toml, None, b.s.ledger().settings(), "USD").unwrap();
        b.s.adopt_settings(
            &import.changes,
            &ledger_core::settings::Source {
                decided_by: "the test".into(),
                decided_on: d(2026, 1, 1),
                citation: None,
                note: None,
            },
        )
        .unwrap();
        let (cash, capital, rent) = (b.cash, b.capital, b.rent);
        b.post_as("Formation filing fee", d(2026, 3, 2), rent, due, 8_500);
        b.post_as(
            "Contribution — Member A",
            d(2026, 3, 9),
            cash,
            capital,
            120_000,
        );
        b.post_as(
            "Contribution — Member B",
            d(2026, 3, 10),
            cash,
            member_b,
            80_000,
        );
        b.post_as("Subscription", d(2026, 3, 12), rent, due, 21_640);
        b.post_as("Reimburse members", d(2026, 3, 23), due, cash, 30_140);
        b.post_as("API credits", d(2026, 3, 25), rent, card, 1_420);
        let laptop = b.post_as(
            "Laptop contributed",
            d(2026, 3, 27),
            equipment,
            capital,
            148_000,
        );
        b.post_as(
            "Tablet contributed",
            d(2026, 3, 27),
            equipment,
            member_b,
            63_000,
        );
        b.post_as("Bank loan", d(2026, 3, 27), cash, loan, 250_000);
        b.s.register_asset(ledger_core::NewAsset {
            description: "Tablet".into(),
            in_service_date: d(2026, 3, 27),
            cost: Money::new(Decimal::new(63_000, 2), ledger_core::Currency::USD),
            salvage_value: Money::new(Decimal::ZERO, ledger_core::Currency::USD),
            useful_life_months: 36,
            cost_account: equipment,
            accum_depr_account: accum,
            expense_account: depr,
        })
        .unwrap();
        b.s.reverse_entry(laptop, d(2026, 3, 27), "Contributed jointly instead")
            .unwrap();
        b.books()
    }

    use ledger_core::Money;

    /// The viewer's cash flow is the server's statement (D1-f: no guess
    /// from account names), laid out as printed: operating by class,
    /// investing and financing by kind with each transaction under it,
    /// the reconciliation and the noncash activities. The bank loan the
    /// financing setting leaves out is operating in both.
    #[test]
    fn the_cash_flow_page_is_the_servers_statement() {
        let (_dir, b) = two_member_llc_shape("cf-server");
        let cols = vec![(
            NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(),
            NaiveDate::from_ymd_opt(2026, 3, 27).unwrap(),
            "Total".to_string(),
        )];
        let t = cash_flow_table(&b, &cols, false);
        let settings = ledger_package::Settings {
            company: &b.settings.company,
            cash_accounts: &b.settings.cash_accounts,
            financing_accounts: &b.settings.financing_accounts,
            investing_accounts: &b.settings.investing_accounts,
        };
        let cf = ledger_package::cash_flow_for(
            &b.ledger,
            &settings,
            Some("2026-01-01"),
            Some("2026-03-27"),
            &[],
            &[],
            &[],
            b.today,
        )
        .unwrap();
        let rows: Vec<(String, Option<Decimal>)> = t
            .rows
            .iter()
            .filter(|r| r.kind != Kind::Section)
            .map(|r| (r.label.clone(), r.cells.first().and_then(|c| c.value)))
            .collect();
        let mut want: Vec<(String, Option<Decimal>)> = Vec::new();
        for (c, a) in cf.operating_by_class() {
            want.push((c.label().into(), Some(a)));
        }
        want.push((
            "Net cash from operating activities".into(),
            Some(cf.cash_from_operations),
        ));
        for (sec, sub) in [
            (
                ledger_core::CashFlowSection::Investing,
                "Net cash from investing activities",
            ),
            (
                ledger_core::CashFlowSection::Financing,
                "Net cash from financing activities",
            ),
        ] {
            for k in cf.kinds(sec) {
                want.push((k.kind.clone(), Some(k.amount)));
                for l in cf.lines(sec).iter().filter(|l| l.kind == k.kind) {
                    want.push((l.label.clone(), Some(l.amount)));
                }
            }
            want.push((sub.into(), Some(cf.total(sec))));
        }
        want.push(("Net change in cash".into(), Some(cf.net_change_in_cash)));
        want.push(("Cash at beginning".into(), Some(cf.cash_beginning)));
        want.push(("Cash at end".into(), Some(cf.cash_ending)));
        let r = &cf.operating_reconciliation;
        want.push(("Net income (loss)".into(), Some(r.net_income)));
        for l in &r.lines {
            let label = match l.kind {
                ledger_core::ReconcilingKind::OperatingBalanceChange => {
                    let a = b
                        .ledger
                        .chart()
                        .find_by_code(l.account.as_deref().unwrap())
                        .unwrap();
                    if a.account_type == AccountType::Asset {
                        format!("(Increase) decrease in {} {}", a.code, a.name)
                    } else {
                        format!("Increase (decrease) in {} {}", a.code, a.name)
                    }
                }
                _ => l.label.clone(),
            };
            want.push((label, Some(l.amount)));
        }
        want.push((
            "Net cash from operating activities".into(),
            Some(r.net_cash_from_operating),
        ));
        for n in &cf.noncash_disclosures {
            want.push((n.label.clone(), Some(n.amount)));
        }
        want.push(("Cash accounts: 1000 Cash.".into(), None));
        assert_eq!(rows, want);
        // Each investing and financing kind is a line with its total; its
        // transactions are details under it, never summed into the section.
        let kind_of = |label: &str| t.rows.iter().find(|r| r.label == label).map(|r| r.kind);
        for sec in [
            ledger_core::CashFlowSection::Investing,
            ledger_core::CashFlowSection::Financing,
        ] {
            for k in cf.kinds(sec) {
                assert!(kind_of(&k.kind) == Some(Kind::Line), "{}", k.kind);
            }
            for l in cf.lines(sec) {
                assert!(kind_of(&l.label) == Some(Kind::Detail), "{}", l.label);
            }
        }
        // The figures, by hand: the loan (not a financing setting) is an
        // operating receipt, 2,500.00; what the members paid personally
        // (85.00 and 216.40, 301.40) is borrowed from them through 2100
        // and spent (D-42, BS-statement-3 statement 16); the members'
        // contributions are financing, each named (1,200.00 and 800.00);
        // the reimbursement repays 2100 (301.40); the tablet is disclosed
        // (630.00), the reversed laptop gone.
        assert_eq!(
            cf.operating_by_class(),
            [
                (
                    ledger_core::OperatingClass::OtherReceipts,
                    Decimal::new(250_000, 2)
                ),
                (
                    ledger_core::OperatingClass::ToSuppliersAndEmployees,
                    Decimal::new(-30_140, 2)
                ),
            ]
        );
        let kinds: Vec<(String, Decimal)> = cf
            .kinds(ledger_core::CashFlowSection::Financing)
            .into_iter()
            .map(|k| (k.kind, k.amount))
            .collect();
        assert_eq!(
            kinds,
            [
                (
                    "Contributions from members — Member A".to_string(),
                    Decimal::new(120_000, 2)
                ),
                (
                    "Contributions from members — Member B".to_string(),
                    Decimal::new(80_000, 2)
                ),
                (
                    "Proceeds from borrowing — 2100 Due to Members".to_string(),
                    Decimal::new(30_140, 2)
                ),
                (
                    "Repayments of borrowing — 2100 Due to Members".to_string(),
                    Decimal::new(-30_140, 2)
                ),
            ]
        );
        let disclosed: Vec<Decimal> = cf.noncash_disclosures.iter().map(|n| n.amount).collect();
        assert_eq!(disclosed, [Decimal::new(63_000, 2)]);
        assert!(
            !t.rows
                .iter()
                .any(|r| r.label.contains("Bank Loan") && r.label.contains("borrowing"))
        );
    }

    /// A statement the server refuses is refused here too: blank cells
    /// and the reason, never a number.
    #[test]
    fn a_refused_cash_flow_shows_why_and_no_number() {
        use crate::test_support::{Build, d};
        let mut b = Build::new("cf-refused");
        let (cash, capital) = (b.cash, b.capital);
        b.post(d(2026, 10, 7), cash, capital, 50_000);
        let (_dir, books) = b.books();
        let cols = vec![(d(2026, 1, 1), d(2026, 10, 15), "Total".to_string())];
        let t = cash_flow_table(&books, &cols, false);
        assert!(
            t.rows
                .iter()
                .flat_map(|r| &r.cells)
                .all(|c| c.value.is_none())
        );
        assert!(
            t.rows
                .iter()
                .any(|r| r.kind == Kind::Note && r.label.contains("cash_accounts is required")),
            "{:?}",
            t.rows.iter().map(|r| &r.label).collect::<Vec<_>>()
        );
    }

    /// The cash flow report names its schedules and their lines.
    #[test]
    fn the_cash_flow_report_lists_its_schedules() {
        let (_dir, b) = two_member_llc_shape("cf-schedules");
        let setup = Setup {
            range: Range::Custom(
                NaiveDate::from_ymd_opt(2026, 3, 1).unwrap(),
                NaiveDate::from_ymd_opt(2026, 3, 27).unwrap(),
            ),
            ..Setup::default()
        };
        let built = build(&b, ReportKind::CashFlow, &setup);
        let t = built.table().unwrap();
        for text in [
            "Operating activities",
            "Other operating cash receipts",
            "Cash paid to suppliers and employees",
            "Contributions from members — Member A",
            "Proceeds from borrowing — 2100 Due to Members",
            "Repayments of borrowing — 2100 Due to Members",
            "Reconciliation of net income to operating cash",
            "Noncash investing and financing activities",
            "Tablet contributed (#8)",
        ] {
            assert!(
                t.rows.iter().any(|r| r.label.contains(text)),
                "{text}: {:?}",
                t.rows.iter().map(|r| &r.label).collect::<Vec<_>>()
            );
        }
    }

    /// Every table-backed report typesets as a PDF, in its plain, by-month,
    /// and compared layouts. Set `PDF_DIR` to keep the files for eyes.
    #[test]
    fn reports_typeset_as_pdf() {
        let today = NaiveDate::from_ymd_opt(2026, 10, 12).unwrap();
        let dir = std::env::temp_dir().join(format!("ledger-gui-pdf-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _cleanup = TestDir(dir.clone());
        crate::demo::build(&dir, today).unwrap();
        let b = crate::data::load_once(&crate::data::Source {
            data_dir: dir.join("books-data"),
            today: Some(today),
        })
        .unwrap();
        let ytd = |columns, compare| Setup {
            range: Range::YearToDate,
            columns,
            compare,
        };
        let (s, e) = Range::YearToDate.dates(&b);
        let mut tables: Vec<(&str, Table)> = Vec::new();
        let mut t = pnl(
            &b,
            &column_ranges(&ytd(Columns::Total, Compare::None), &b),
            false,
        );
        t.add_share_of_income();
        tables.push(("pnl", t));
        let cols = column_ranges(&ytd(Columns::Month, Compare::None), &b);
        tables.push(("pnl-months", pnl(&b, &cols, true)));
        let mut t = pnl(
            &b,
            &column_ranges(&ytd(Columns::Total, Compare::PriorYear), &b),
            false,
        );
        t.add_change();
        tables.push(("pnl-vs-prior-year", t));
        tables.push(("balance", balance_sheet(&b, &[(e, "Total".into())])));
        let cols = column_ranges(&ytd(Columns::Total, Compare::None), &b);
        tables.push(("cashflow", cash_flow_table(&b, &cols, false)));
        tables.push(("trial", trial_balance(&b, e)));
        tables.push(("equity", owners_equity(&b, s, e)));
        tables.push(("tax", tax(&b, s, e)));
        tables.push(("ar", aging(b.ledger.ar_aging(e), e)));
        tables.push(("assets", asset_register(&b, e)));
        tables.push(("gl", gl_table(&general_ledger(&b.ledger, s, e).unwrap())));
        let keep = std::env::var_os("PDF_DIR").map(std::path::PathBuf::from);
        for (name, t) in tables {
            let info = PdfInfo::new(&b, name, "Jan 1 – Oct 12, 2026");
            let bytes =
                ledger_import::statement_pdf(&t.statement(&info.title, &info.period), &info.meta)
                    .unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(bytes.starts_with(b"%PDF"), "{name}");
            if let Some(d) = &keep {
                std::fs::create_dir_all(d).unwrap();
                std::fs::write(d.join(format!("{name}.pdf")), bytes).unwrap();
            }
        }
    }
}
