//! Deterministic in-memory demo company (`Juniper Studio LLC`) built strictly
//! through `ledger_core::Ledger` public commands. Zero disk I/O, zero live data.

use chrono::{Datelike, Days, Months, NaiveDate};
use ledger_core::{AccountId, AccountType, Currency, DocumentLine, EntryId, Ledger, Money, Side};
use rust_decimal::Decimal;

/// Default deterministic reference date for the prototype and its tests.
pub fn default_today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 10, 15).expect("valid date")
}

/// Complete in-memory demo books bundle.
pub struct DemoBooks {
    pub company_name: String,
    pub today: NaiveDate,
    pub fiscal_year_start: (u32, u32),
    pub ledger: Ledger,
    pub cash_accounts: Vec<AccountId>,
    pub draft_entries: Vec<EntryId>,
}

fn usd(dollars: i64, cents: i64) -> Money {
    let total_cents = dollars * 100 + cents;
    Money::new(Decimal::new(total_cents, 2), Currency::USD)
}

fn dec(dollars: i64, cents: i64) -> Decimal {
    Decimal::new(dollars * 100 + cents, 2)
}

fn day(month_start: NaiveDate, d: u32) -> NaiveDate {
    let last = (month_start + Months::new(1) - Days::new(1)).day();
    NaiveDate::from_ymd_opt(month_start.year(), month_start.month(), d.min(last))
        .expect("valid day in month")
}

fn post_pair(
    ledger: &mut Ledger,
    date: NaiveDate,
    description: &str,
    debit: AccountId,
    credit: AccountId,
    amount: Money,
) -> EntryId {
    let id = ledger.create_entry(date, description);
    ledger
        .add_line(id, debit, Side::Debit, amount)
        .expect("valid debit line");
    ledger
        .add_line(id, credit, Side::Credit, amount)
        .expect("valid credit line");
    ledger.post_entry(id).expect("balanced entry posts");
    id
}

/// Build 12 months of realistic studio activity purely in memory.
pub fn build_demo_books(today: NaiveDate) -> DemoBooks {
    let mut ledger = Ledger::new(Currency::USD);

    let mut add = |code: &str, name: &str, ty: AccountType| -> AccountId {
        ledger
            .add_account(code, name, ty, None, false)
            .expect("unique demo account")
    };

    let checking = add("1000", "Operating Checking", AccountType::Asset);
    let savings = add("1010", "Savings", AccountType::Asset);
    let equipment = add("1500", "Computer Equipment", AccountType::Asset);
    let card = add("2100", "Business Credit Card", AccountType::Liability);
    let capital = add("3000", "Owner's Capital", AccountType::Equity);
    let services = add("4000", "Design Services", AccountType::Revenue);
    let templates = add("4100", "Template Sales", AccountType::Revenue);
    let fees = add("6000", "Platform Fees", AccountType::Expense);
    let contract = add("6050", "Contract Labor", AccountType::Expense);
    let software = add("6100", "Software & Subscriptions", AccountType::Expense);
    let rent = add("6200", "Studio Rent", AccountType::Expense);
    let insurance = add("6300", "Insurance", AccountType::Expense);
    let advertising = add("6400", "Advertising", AccountType::Expense);
    let meals = add("6500", "Meals", AccountType::Expense);
    let travel = add("6600", "Travel", AccountType::Expense);
    let supplies = add("6700", "Office Supplies", AccountType::Expense);

    let this_month = NaiveDate::from_ymd_opt(today.year(), today.month(), 1).expect("valid");
    let start_month = this_month - Months::new(11);

    // Initial capital contribution and savings transfer.
    post_pair(
        &mut ledger,
        day(start_month, 1),
        "Owner initial capital contribution",
        checking,
        capital,
        usd(28_000, 0),
    );
    post_pair(
        &mut ledger,
        day(start_month, 2),
        "Transfer reserve to Savings",
        savings,
        checking,
        usd(8_000, 0),
    );
    post_pair(
        &mut ledger,
        day(start_month, 5),
        "Studio MacBook Pro purchase",
        equipment,
        checking,
        usd(2_499, 0),
    );

    // Twelve months of recurring revenue and studio expenses so charts,
    // MTD/prev-month deltas, YTD net income, and cash history are all real.
    let monthly_services: [i64; 12] = [
        6_400, 7_200, 6_850, 8_100, 7_600, 8_900, 9_400, 8_250, 9_800, 10_400, 9_150, 10_800,
    ];
    let monthly_templates: [i64; 12] = [
        1_120, 1_340, 1_210, 1_480, 1_590, 1_620, 1_750, 1_690, 1_840, 2_010, 1_920, 2_180,
    ];
    let monthly_contract: [i64; 12] = [
        1_400, 1_800, 1_200, 2_100, 1_650, 2_250, 1_900, 1_750, 2_400, 2_150, 1_850, 2_300,
    ];

    for idx in 0..12usize {
        let m = start_month + Months::new(idx as u32);
        let is_current = m == this_month;

        // Rent on the 1st.
        post_pair(
            &mut ledger,
            day(m, 1),
            "Monthly studio rent — Everett St",
            rent,
            checking,
            usd(1_850, 0),
        );

        // Software subscriptions on the 3rd (charged to credit card).
        post_pair(
            &mut ledger,
            day(m, 3),
            "Figma, Linear & cloud hosting",
            software,
            card,
            usd(342, 50),
        );

        // Design services milestone on the 6th.
        post_pair(
            &mut ledger,
            day(m, 6),
            "Brand & product design retainer",
            checking,
            services,
            usd(monthly_services[idx], 0),
        );

        // Template payout on the 10th (split: revenue + platform fee).
        let gross = monthly_templates[idx];
        let fee = (gross * 8) / 100;
        let net = gross - fee;
        let payout = ledger.create_entry(day(m, 10), "Template store monthly payout");
        ledger
            .add_line(payout, checking, Side::Debit, usd(net, 0))
            .expect("valid");
        ledger
            .add_line(payout, fees, Side::Debit, usd(fee, 0))
            .expect("valid");
        ledger
            .add_line(payout, templates, Side::Credit, usd(gross, 0))
            .expect("valid");
        ledger.post_entry(payout).expect("balanced payout");

        // Contractor invoice payment on the 12th.
        post_pair(
            &mut ledger,
            day(m, 12),
            "Front-end contractor sprint — Maya Lin",
            contract,
            checking,
            usd(monthly_contract[idx], 0),
        );

        // Insurance on the 14th.
        post_pair(
            &mut ledger,
            day(m, 14),
            "Business liability insurance",
            insurance,
            checking,
            usd(185, 0),
        );

        // Smaller operating expenses (dated <= today for current month).
        let meal_day = if is_current { today.day().min(13) } else { 16 };
        post_pair(
            &mut ledger,
            day(m, meal_day),
            "Client workshop lunch",
            meals,
            card,
            usd(118 + (idx as i64 * 9), 40),
        );

        if !is_current {
            post_pair(
                &mut ledger,
                day(m, 18),
                "Design conference & search ads",
                advertising,
                card,
                usd(420 + (idx as i64 * 15), 0),
            );
            if idx % 2 == 0 {
                post_pair(
                    &mut ledger,
                    day(m, 21),
                    "Client onsite rail & hotel",
                    travel,
                    card,
                    usd(540, 0),
                );
            }
            post_pair(
                &mut ledger,
                day(m, 24),
                "Sketchbooks, cables & desk supplies",
                supplies,
                card,
                usd(96, 75),
            );
            // Pay down most of the monthly card balance on the 27th, leaving a
            // small revolving liability balance on the balance sheet.
            post_pair(
                &mut ledger,
                day(m, 27),
                "Credit card statement payment",
                card,
                checking,
                usd(780, 0),
            );
        }
    }

    // Real A/R invoices and A/P bills so "Owed to you", "You owe on bills",
    // and overdue Attention items come straight from `ledger_core::Ledger`.
    let northwind = ledger
        .add_customer("Northwind Roasters")
        .expect("customer added");
    let cedar = ledger
        .add_customer("Cedar & Pine Studio")
        .expect("customer added");

    // Overdue invoice (due 20 days ago).
    ledger
        .create_invoice(
            northwind,
            today - Days::new(50),
            today - Days::new(20),
            vec![DocumentLine {
                description: "Packaging system & storefront refresh".into(),
                amount: dec(4_200, 0),
                class_id: None,
                account: Some(services),
                quantity: None,
                unit_price: None,
            }],
        )
        .expect("overdue invoice created");

    // Current open invoice (due in 15 days).
    ledger
        .create_invoice(
            cedar,
            today - Days::new(5),
            today + Days::new(15),
            vec![DocumentLine {
                description: "Design system tokens & audit".into(),
                amount: dec(2_750, 0),
                class_id: None,
                account: Some(services),
                quantity: None,
                unit_price: None,
            }],
        )
        .expect("open invoice created");

    let printer = ledger.add_vendor("Alder Press Co.").expect("vendor added");
    let accountant = ledger
        .add_vendor("Willamette Tax & CPA")
        .expect("vendor added");

    // Overdue vendor bill (due 4 days ago).
    ledger
        .create_bill(
            printer,
            today - Days::new(34),
            today - Days::new(4),
            vec![DocumentLine {
                description: "Sample lookbook print run".into(),
                amount: dec(680, 0),
                class_id: None,
                account: Some(supplies),
                quantity: None,
                unit_price: None,
            }],
        )
        .expect("overdue bill created");

    // Bill due within 5 days.
    ledger
        .create_bill(
            accountant,
            today - Days::new(10),
            today + Days::new(5),
            vec![DocumentLine {
                description: "Q3 quarterly review & estimated tax prep".into(),
                amount: dec(950, 0),
                class_id: None,
                account: Some(contract),
                quantity: None,
                unit_price: None,
            }],
        )
        .expect("upcoming bill created");

    // Leave two unposted draft entries so Attention surfaces real drafts.
    let draft1 = ledger.create_entry(today - Days::new(2), "Reimburse studio ergonomic chair");
    ledger
        .add_line(draft1, supplies, Side::Debit, usd(465, 0))
        .expect("valid");
    ledger
        .add_line(draft1, checking, Side::Credit, usd(465, 0))
        .expect("valid");

    let draft2 = ledger.create_entry(today - Days::new(1), "Domain renewals (annual)");
    ledger
        .add_line(draft2, software, Side::Debit, usd(128, 0))
        .expect("valid");
    ledger
        .add_line(draft2, card, Side::Credit, usd(128, 0))
        .expect("valid");

    DemoBooks {
        company_name: "Juniper Studio LLC".into(),
        today,
        fiscal_year_start: (1, 1),
        ledger,
        cash_accounts: vec![checking, savings],
        draft_entries: vec![draft1, draft2],
    }
}
