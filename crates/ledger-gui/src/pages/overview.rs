//! Home: the state of the business in one sentence, the numbers behind
//! it, what needs doing, and what just happened.

use crate::books::Books;
use crate::fmt;
use ledger_core::kernel::Amount;
use ledger_core::money::neg;
use rust_decimal::Decimal;

/// The answer, in words.
pub fn headline(b: &Books) -> String {
    let k = &b.kpis;
    let Some(first) = k.first_entry else {
        return "No transactions yet. Once your assistant records some, this page fills in on its own."
            .into();
    };
    let mut s = format!(
        "You have {} in cash and owe {}.",
        fmt::dollars(k.cash),
        fmt::dollars(k.liabilities)
    );
    if let Some(burn) = k.monthly_burn {
        if burn > Decimal::ZERO
            && k.cash > Decimal::ZERO
            && let Some(months) =
                Amount::checked_div(k.cash, burn).map(|m| fmt::round_display(m, 1))
        {
            s.push_str(&format!(
                " Lately you spend {} a month more than you earn: about {} months of runway.",
                fmt::dollars(burn),
                months
            ));
        }
    } else if k.net_ytd > Decimal::ZERO {
        s.push_str(&format!(
            " You've earned {} more than you've spent this year.",
            fmt::dollars(k.net_ytd)
        ));
    } else if k.net_ytd < Decimal::ZERO {
        s.push_str(&format!(
            " You've spent {} more than you've earned this year.",
            fmt::dollars(neg(k.net_ytd))
        ));
    }
    if (b.today - first).num_days() < 60 {
        s.push_str(&format!(
            " Your books start {}; trends fill in as the months go by.",
            fmt::date(first)
        ));
    }
    s
}
