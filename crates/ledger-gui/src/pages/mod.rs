//! One module per screen: its model, the facts and words the page shows
//! (ui/ draws them).

pub mod accounts;
pub mod assets;
pub mod capital;
pub mod cash;
pub mod company;
pub mod documents;
pub mod entry;
pub mod invoices;
pub mod journal;
pub mod overview;
pub mod parties;
pub mod profit;
pub mod projects;
pub mod reconciliation;
pub mod reports;
pub mod transactions;

/// The Phosphor glyphs the page models name: [`crate::icons`]'s, and those
/// it does not list yet (the same codepoints of the same bundled font).
pub(crate) mod icon {
    pub use crate::icons::*;

    pub const ARROW_COUNTER_CLOCKWISE: &str = "\u{E038}";
    pub const BARCODE: &str = "\u{E0B8}";
    pub const BUILDING_OFFICE: &str = "\u{E0FF}";
    pub const CALENDAR: &str = "\u{E108}";
    pub const CALENDAR_PLUS: &str = "\u{E714}";
    pub const CREDIT_CARD: &str = "\u{E1D2}";
    pub const CROWN: &str = "\u{E614}";
    pub const CURRENCY_CIRCLE_DOLLAR: &str = "\u{E54C}";
    pub const DEVICE_MOBILE: &str = "\u{E1E0}";
    pub const DOT: &str = "\u{ECDE}";
    pub const GAVEL: &str = "\u{EA32}";
    pub const GEAR_SIX: &str = "\u{E272}";
    pub const HANDSHAKE: &str = "\u{E582}";
    pub const HAND_COINS: &str = "\u{EA8C}";
    pub const HOUSE_LINE: &str = "\u{E2C4}";
    pub const IDENTIFICATION_BADGE: &str = "\u{E6F6}";
    pub const IDENTIFICATION_CARD: &str = "\u{E2C8}";
    pub const INVOICE: &str = "\u{EE42}";
    pub const LINK: &str = "\u{E2E2}";
    pub const LINK_BREAK: &str = "\u{E2E4}";
    pub const MONEY: &str = "\u{E588}";
    pub const PENCIL_SIMPLE: &str = "\u{E3B4}";
    pub const PLUS_CIRCLE: &str = "\u{E3D6}";
    pub const PROHIBIT: &str = "\u{E3DE}";
    pub const REPEAT: &str = "\u{E3F6}";
    pub const SCALES: &str = "\u{E750}";
    pub const STOREFRONT: &str = "\u{E470}";
    pub const TAG: &str = "\u{E478}";
    pub const TRASH: &str = "\u{E4A6}";
    pub const TREND_DOWN: &str = "\u{E4AC}";
    pub const USER: &str = "\u{E4C2}";
    pub const USER_GEAR: &str = "\u{E4CC}";
    pub const USER_MINUS: &str = "\u{E4CE}";
    pub const USER_PLUS: &str = "\u{E4D0}";
}
