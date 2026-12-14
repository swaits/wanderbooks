//! A member's capital account statement, on their party page: the partner
//! capital statement (opening balance, contributions of cash and of
//! property, share of net income, distributions, closing balance), their
//! share, and their part of what the company owes the members jointly.
//! Every number is [`crate::books::CapitalStatement`]'s (which reads
//! ledger_core::k1, the CPA package's K-1 worksheet); this module only
//! words it.

use crate::books::{CapitalKind, CapitalStatement};
use ledger_core::kernel::Amount;
use ledger_core::money::{add_in_range, sub_in_range};
use rust_decimal::Decimal;

/// What a capital line is, in words.
pub fn kind_label(k: CapitalKind) -> &'static str {
    match k {
        CapitalKind::CashContribution => "Contribution — cash",
        CapitalKind::PropertyContribution => "Contribution — property",
        CapitalKind::IncomeShare => "Share of net income",
        CapitalKind::Distribution => "Distribution",
    }
}

/// A share as a percent: 0.5 → "50%", 0.3333 → "33.33%". A share is a
/// stored fraction, not a ratio of two amounts, so this is exact
/// decimal multiplication (never a float, never rounded); only a
/// negative zero is dropped.
pub fn percent(share: Decimal) -> String {
    let p = Amount::checked_mul_rounded(share, Decimal::ONE_HUNDRED)
        .expect("a member's share is at most one, so a hundred times it fits");
    let p = if p.is_zero() { Decimal::ZERO } else { p };
    format!("{}%", p.normalize())
}

/// The net change in capital over the span: contributions of cash and
/// property, plus the share of net income, less distributions, plus other
/// changes.
pub fn net_change(st: &CapitalStatement) -> Decimal {
    add_in_range(
        sub_in_range(
            add_in_range(
                add_in_range(st.contributions_cash, st.contributions_property),
                st.income_share,
            ),
            st.distributions_taken,
        ),
        st.other,
    )
}

/// The statement says the income share is earned but not closed in.
pub fn income_not_closed(st: &CapitalStatement) -> bool {
    !st.income_share.is_zero() && !st.lines.iter().any(|l| l.kind == CapitalKind::IncomeShare)
}
