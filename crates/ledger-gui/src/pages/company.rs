//! The company: who it is, who owns it, and the standing machinery of the
//! books — periods, fixed assets, amortization schedules, recurring
//! entries, vendors and customers.

use super::{columns, page};
use crate::app::Shell;
use crate::books::Books;
use crate::fmt;
use crate::nav::Route;
use crate::theme::{self, pal};
use crate::widgets;
use chrono::NaiveDate;
use egui::{CornerRadius, RichText, Sense, Ui, vec2};
use egui_phosphor::regular as icon;
use ledger_core::assets::accumulated_scheduled_through;
use ledger_core::kernel::Amount;
use ledger_core::money::sub_in_range;
use ledger_core::{
    AccountType, AssetId, AssetStatus, ClassId, Decision1099, PeriodStatus, RecurringId,
    ScheduleConvention, ScheduleId, Side,
};
use ledger_store::Subject;
use rust_decimal::Decimal;

/// One row of the Profile card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileRow {
    pub key: String,
    pub label: String,
    pub value: String,
    pub provenance: Option<(String, NaiveDate)>,
}

/// Pure view model for the Profile card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileData {
    pub only_base_currency: bool,
    pub rows: Vec<ProfileRow>,
}

pub fn profile_data(b: &Books) -> ProfileData {
    let c = &b.settings.company;
    let kept = b.ledger.settings();
    let only_base_currency = c.profile.iter().all(|(k, _)| k == "base_currency");
    let mut rows = Vec::with_capacity(c.profile.len() + 4);
    for (k, v) in &c.profile {
        rows.push(ProfileRow {
            key: format!("profile-{k}"),
            label: fmt::label(k),
            value: v.clone(),
            provenance: kept
                .get(&format!("company.{k}"))
                .map(|r| (r.source.decided_by.clone(), r.source.decided_on)),
        });
    }
    rows.push(ProfileRow {
        key: "accounting-basis".into(),
        label: "Accounting basis".into(),
        value: c.basis.clone(),
        provenance: None,
    });
    rows.push(ProfileRow {
        key: "tax-return".into(),
        label: "Tax return".into(),
        value: c.tax_form.map(fmt::tax_form).unwrap_or("not set").into(),
        provenance: None,
    });
    rows.push(ProfileRow {
        key: "receipt-threshold".into(),
        label: "Receipt threshold".into(),
        value: fmt::dollars(b.receipt_threshold),
        provenance: None,
    });
    if let Some(z) = &b.settings.timezone {
        rows.push(ProfileRow {
            key: "timezone".into(),
            label: "Time zone".into(),
            value: z.clone(),
            provenance: None,
        });
    }
    ProfileData {
        only_base_currency,
        rows,
    }
}

/// Active convention for "How the books are kept".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConventionRow {
    pub id: String,
    pub title: String,
    pub kind_label: String,
    pub summary: String,
    pub body_md: String,
    pub decided_by: String,
    pub decided_on: NaiveDate,
}

/// Standing decision for the Decisions card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecisionRow {
    pub id: u64,
    pub subject: String,
    pub decision_md: String,
    pub projects: Vec<(ClassId, String)>,
    pub decided_by: String,
    pub decided_on: NaiveDate,
}

/// Open item for the Open items card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenItemRow {
    pub id: u64,
    pub title: String,
    pub due: Option<(NaiveDate, bool)>,
}

/// Active conventions, standing decisions, and unresolved open items.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptData {
    pub conventions: Vec<ConventionRow>,
    pub decisions: Vec<DecisionRow>,
    pub open_items: Vec<OpenItemRow>,
}

pub fn kept_data(b: &Books) -> KeptData {
    let kept = b.ledger.conventions();
    let conventions = kept
        .conventions()
        .filter(|c| c.retired.is_none())
        .map(|c| ConventionRow {
            id: c.id.clone(),
            title: c.title.clone(),
            kind_label: c.kind.key().replace('_', " "),
            summary: c.summary().to_string(),
            body_md: c.body_md.clone(),
            decided_by: c.source.decided_by.clone(),
            decided_on: c.source.decided_on,
        })
        .collect();
    let mut decisions: Vec<_> = kept
        .decisions()
        .filter(|d| d.superseded_by.is_none())
        .collect();
    decisions.reverse();
    let decisions = decisions
        .into_iter()
        .map(|d| DecisionRow {
            id: d.id,
            subject: d.new.subject.clone(),
            decision_md: d.new.decision_md.clone(),
            projects: d
                .new
                .projects
                .iter()
                .map(|&c| (c, b.project_label(c)))
                .collect(),
            decided_by: d.new.decided_by.join(" and "),
            decided_on: d.new.decided_on,
        })
        .collect();
    let open_items = kept
        .open_items()
        .filter(|i| i.resolved.is_none())
        .map(|i| OpenItemRow {
            id: i.id,
            title: i.new.title.clone(),
            due: i.new.due.map(|due| (due, due < b.today)),
        })
        .collect();
    KeptData {
        conventions,
        decisions,
        open_items,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberRow {
    pub name: String,
    pub share_pct: String,
    pub capital_account: Option<String>,
    pub balance: Decimal,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EquityRow {
    pub label: String,
    pub balance: Decimal,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OwnersData {
    Equity(Vec<EquityRow>),
    Members(Vec<MemberRow>),
}

pub fn owners_data(b: &Books) -> OwnersData {
    let c = &b.settings.company;
    if c.members.is_empty() {
        let rows = b
            .ledger
            .chart()
            .all()
            .filter(|a| a.account_type == AccountType::Equity)
            .map(|a| EquityRow {
                label: format!("{} {}", a.code, a.name),
                balance: b.balance_on(a.id, b.today),
            })
            .collect();
        return OwnersData::Equity(rows);
    }
    let rows = c
        .members
        .iter()
        .map(|m| {
            let cap = b.ledger.chart().find_by_code(&m.capital_account);
            let bal = cap.map(|a| b.balance_on(a.id, b.today)).unwrap_or_default();
            let share = Amount::checked_mul_rounded(m.share, Decimal::from(100))
                .expect("a member's share is at most one, so a hundred times it fits")
                .normalize();
            MemberRow {
                name: m.name.clone(),
                share_pct: format!("{share}%"),
                capital_account: cap.map(|a| format!("Capital account {} {}", a.code, a.name)),
                balance: bal,
            }
        })
        .collect();
    OwnersData::Members(rows)
}

/// Subjects shown in the Company documents card: the company itself, its periods, and its schedules.
pub fn company_document_subjects(b: &Books) -> Vec<Subject> {
    let mut subjects = vec![Subject::Company];
    subjects.extend(
        b.ledger
            .list_periods()
            .iter()
            .map(|x| Subject::Period(x.id)),
    );
    subjects.extend(b.ledger.schedules().map(|x| Subject::Schedule(x.id)));
    subjects
}

#[derive(Clone, Debug, PartialEq)]
pub struct AssetRow {
    pub id: AssetId,
    pub label: String,
    pub status_line: String,
    pub book_value_text: String,
    pub progress: Option<(f32, String)>,
}

pub fn asset_rows(b: &Books) -> Vec<AssetRow> {
    b.ledger
        .registered_assets()
        .map(|a| {
            // What the books carry (its runs, less reversals:
            // Ledger::accumulated_posted; zero once disposed, when the
            // asset left the books), so this ties to the balance
            // sheet; the schedule may run ahead of the books.
            let disposed = match &a.status {
                AssetStatus::Disposed { date, .. } if *date <= b.today => Some(*date),
                _ => None,
            };
            // Not on the books until its acquired date: no book value
            // yet (the register leaves it out the same way).
            let later = b.ledger.asset_acquired_date(a.id).filter(|d| *d > b.today);
            let acc = b.ledger.accumulated_posted(a.id, b.today);
            let scheduled = accumulated_scheduled_through(a, b.today);
            let dep = sub_in_range(a.cost.amount, a.salvage_value.amount);
            let status_line = format!(
                "in service {} · {} months · {}",
                fmt::date(a.in_service_date),
                a.useful_life_months,
                match &a.status {
                    AssetStatus::Active => "active".to_string(),
                    AssetStatus::Disposed { date, .. } => format!("disposed {}", fmt::date(*date)),
                }
            );
            let book_value_text = match (&acc, disposed) {
                _ if later.is_some() => {
                    format!(
                        "not on the books until {}",
                        fmt::date(later.expect("checked"))
                    )
                }
                (_, Some(_)) => format!("book value {}", fmt::dollars(Decimal::ZERO)),
                (Ok(acc), None) => {
                    format!(
                        "book value {}",
                        fmt::dollars(sub_in_range(a.cost.amount, *acc))
                    )
                }
                (Err(e), None) => format!("book value can't be computed: {e}"),
            };
            let progress = match (&acc, disposed) {
                (_, Some(date)) => Some((
                    1.0,
                    format!("disposed {}: it left the books", fmt::date(date)),
                )),
                (Ok(acc), None) => {
                    let frac: f32 = if dep.is_zero() {
                        1.0
                    } else {
                        Amount::checked_div(*acc, dep)
                            .and_then(|x| x.try_into().ok())
                            .unwrap_or(0.0)
                    };
                    let note = match scheduled {
                        Ok(s) if s > *acc => {
                            format!(
                                " · {} more scheduled through today",
                                fmt::dollars(sub_in_range(s, *acc))
                            )
                        }
                        Ok(_) => String::new(),
                        // An earlier version's asset: said, never guessed.
                        Err(_) => " · its schedule can't be computed".to_string(),
                    };
                    Some((
                        frac,
                        format!(
                            "{} of {} depreciated{note}",
                            fmt::dollars(*acc),
                            fmt::dollars(dep)
                        ),
                    ))
                }
                (Err(_), None) => None,
            };
            AssetRow {
                id: a.id,
                label: b.asset_label(a.id),
                status_line,
                book_value_text,
                progress,
            }
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScheduleMeta {
    pub subtitle: String,
    pub due_count: usize,
    pub frac: f32,
    pub progress_label: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScheduleRow {
    pub id: ScheduleId,
    pub description: String,
    pub plan: Result<ScheduleMeta, String>,
}

pub fn schedule_rows(b: &Books) -> Vec<ScheduleRow> {
    b.ledger
        .schedules()
        .map(|s| {
            let total = s.total.amount;
            // A schedule an earlier version journaled may not compute
            // (months past chrono's last day): said, never guessed.
            let plan = match (s.remaining(), s.due(b.today)) {
                (Ok(remaining), Ok(due)) => {
                    let recognized = Amount::checked_sub(total, remaining);
                    let frac: f32 = match recognized {
                        _ if total.is_zero() => 1.0,
                        Some(r) => Amount::checked_div(r, total)
                            .and_then(|x| x.try_into().ok())
                            .unwrap_or(0.0),
                        None => 0.0,
                    };
                    let subtitle = match s.convention {
                        ScheduleConvention::Daily => format!(
                            "{} · {} months from {}, by the day",
                            fmt::words(&format!("{:?}", s.kind)),
                            s.months,
                            fmt::date(s.start)
                        ),
                        ScheduleConvention::MonthlyEven => format!(
                            "{} · {} months from {}",
                            fmt::words(&format!("{:?}", s.kind)),
                            s.months,
                            fmt::month(s.start)
                        ),
                    };
                    let progress_label = format!(
                        "{} of {} recognized · {} left",
                        fmt::dollars_or(recognized),
                        fmt::dollars(total),
                        fmt::dollars(remaining)
                    );
                    Ok(ScheduleMeta {
                        subtitle,
                        due_count: due.len(),
                        frac,
                        progress_label,
                    })
                }
                (Err(e), _) | (_, Err(e)) => Err(format!("Its plan can't be computed: {e}.")),
            };
            ScheduleRow {
                id: s.id,
                description: s.description.clone(),
                plan,
            }
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecurringRow {
    pub id: RecurringId,
    pub description: String,
    pub subtitle: String,
    pub status_text: String,
    pub due_now: bool,
    pub generated_note: String,
}

pub fn recurring_rows(b: &Books) -> Vec<RecurringRow> {
    b.ledger
        .recurring_entries()
        .map(|r| {
            let amount = r
                .lines
                .iter()
                .filter(|(_, s, _)| *s == Side::Debit)
                .try_fold(Decimal::ZERO, |t, (_, _, m)| {
                    Amount::checked_add(t, m.amount)
                });
            let next = (0..)
                .map_while(|k| {
                    r.frequency
                        .nth(r.start, k)
                        .filter(|d| r.end.is_none_or(|e| *d <= e))
                })
                .find(|d| !r.generated.contains(d));
            let (status_text, due_now) = match next {
                Some(d) if d <= b.today => (format!("due {}", fmt::date(d)), true),
                Some(d) => (format!("next {}", fmt::date(d)), false),
                None => ("ended".into(), false),
            };
            RecurringRow {
                id: r.id,
                description: r.description.clone(),
                subtitle: format!(
                    "{} · {}",
                    fmt::words(&format!("{:?}", r.frequency)),
                    fmt::dollars_or(amount)
                ),
                status_text,
                due_now,
                generated_note: format!(
                    "{} generated so far · drafts only; each one is posted with its receipt",
                    r.generated.len()
                ),
            }
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vendor1099Badge {
    Files {
        form_label: &'static str,
        tin_on_file: bool,
    },
    NotReportable,
    Undecided,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VendorRow {
    pub id: u64,
    pub name: String,
    pub party: Option<u64>,
    pub badge: Vendor1099Badge,
    pub paid_text: Option<String>,
}

pub fn vendor_rows(b: &Books) -> Vec<VendorRow> {
    let year = chrono::Datelike::year(&b.today);
    let r1099 = b.vendor_1099(year).ok();
    b.ledger
        .list_vendors()
        .into_iter()
        .map(|v| {
            let paid = r1099
                .iter()
                .flat_map(|r| &r.vendors)
                .find(|x| x.vendor_id == v.id)
                .map(|x| x.paid)
                .unwrap_or_default();
            let badge = match v.decision_on(b.today) {
                Some(Decision1099::Files(f)) => Vendor1099Badge::Files {
                    form_label: f.label(),
                    tin_on_file: v.tin_on_file,
                },
                Some(Decision1099::NotReportable { .. }) => Vendor1099Badge::NotReportable,
                _ => Vendor1099Badge::Undecided,
            };
            VendorRow {
                id: v.id,
                name: v.name.clone(),
                party: b.ledger.party_of_vendor(v.id),
                badge,
                paid_text: (!paid.is_zero())
                    .then(|| format!("{} paid in {year}", fmt::dollars(paid))),
            }
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomerRow {
    pub id: u64,
    pub name: String,
    pub party: Option<u64>,
    pub owed_text: Option<String>,
}

pub fn customer_rows(b: &Books) -> Vec<CustomerRow> {
    b.ledger
        .list_customers()
        .into_iter()
        .map(|c| {
            // None: a balance, or their sum, can't be computed.
            let owed = (1..b.ledger.next_invoice_id())
                .filter_map(|i| b.ledger.get_invoice(i))
                .filter(|i| i.customer_id == c.id)
                .try_fold(Decimal::ZERO, |t, i| {
                    Amount::checked_add(t, b.owed_today(ledger_core::DocRef::Invoice(i.id)).ok()?)
                });
            CustomerRow {
                id: c.id,
                name: c.name.clone(),
                party: b.ledger.party_of_customer(c.id),
                owed_text: (!owed.is_some_and(|o| o.is_zero()))
                    .then(|| format!("owes {}", fmt::dollars_or(owed))),
            }
        })
        .collect()
}

fn kv(ui: &mut Ui, k: &str, v: &str) {
    let p = pal(ui.ctx());
    // Narrow, the label goes above its value.
    if ui.available_width() < 360.0 {
        ui.label(RichText::new(k).font(theme::regular(12.0)).color(p.muted));
        widgets::copyable(ui, RichText::new(v).font(theme::regular(13.0)), v);
        ui.add_space(4.0);
        return;
    }
    ui.horizontal(|ui| {
        let kw = (ui.available_width() * 0.4).min(180.0);
        let (r, _) = ui.allocate_exact_size(vec2(kw, 20.0), Sense::hover());
        ui.painter().text(
            r.left_center(),
            egui::Align2::LEFT_CENTER,
            k,
            theme::regular(13.0),
            p.muted,
        );
        widgets::copyable(ui, RichText::new(v).font(theme::regular(13.0)), v);
    });
}

/// Who decided a setting and when, under its value.
fn provenance(ui: &mut Ui, by: &str, on: chrono::NaiveDate) {
    let p = pal(ui.ctx());
    ui.label(
        RichText::new(format!("{by} · {}", fmt::date(on)))
            .font(theme::regular(11.0))
            .color(p.muted),
    );
}

/// How the books are kept, as the owners decided: conventions, decisions,
/// and what is open (each only when there is something to show).
fn kept_cards(ui: &mut Ui, b: &Books, go: &mut Option<Route>) {
    let p = pal(ui.ctx());
    let kept = kept_data(b);
    if !kept.conventions.is_empty() {
        ui.add_space(12.0);
        widgets::titled_card(
            ui,
            "How the books are kept",
            |_| {},
            |ui| {
                for c in &kept.conventions {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(&c.title).font(theme::semibold(13.0)));
                        widgets::pill(ui, &c.kind_label, p.accent, p.accent_soft);
                    });
                    widgets::copyable(
                        ui,
                        RichText::new(&c.summary).font(theme::regular(12.5)),
                        &c.body_md,
                    );
                    provenance(ui, &c.decided_by, c.decided_on);
                    ui.add_space(6.0);
                }
            },
        );
    }
    if !kept.decisions.is_empty() {
        ui.add_space(12.0);
        widgets::titled_card(
            ui,
            "Decisions",
            |_| {},
            |ui| {
                for d in &kept.decisions {
                    ui.label(RichText::new(&d.subject).font(theme::semibold(13.0)));
                    widgets::copyable(
                        ui,
                        RichText::new(&d.decision_md).font(theme::regular(12.5)),
                        &d.decision_md,
                    );
                    if !d.projects.is_empty() {
                        ui.horizontal_wrapped(|ui| {
                            for (c, label) in &d.projects {
                                if widgets::link(
                                    ui,
                                    RichText::new(format!("{} {label}", icon::BRIEFCASE))
                                        .font(theme::regular(12.0))
                                        .color(p.accent),
                                )
                                .on_hover_text("Open this project")
                                .clicked()
                                {
                                    *go = Some(Route::Project(*c));
                                }
                            }
                        });
                    }
                    provenance(ui, &d.decided_by, d.decided_on);
                    ui.add_space(6.0);
                }
            },
        );
    }
    if !kept.open_items.is_empty() {
        ui.add_space(12.0);
        widgets::titled_card(
            ui,
            "Open items",
            |_| {},
            |ui| {
                for i in &kept.open_items {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(icon::FLAG).color(p.warning));
                        ui.label(RichText::new(&i.title).font(theme::regular(13.0)));
                        if let Some((due, late)) = i.due {
                            // Late says so in words, not only in colour.
                            let when = if late { "overdue since" } else { "due" };
                            ui.label(
                                RichText::new(format!("{when} {}", fmt::date(due)))
                                    .font(theme::regular(12.0))
                                    .color(if late { p.warning } else { p.muted }),
                            );
                        }
                    });
                }
            },
        );
    }
}

pub fn show(ui: &mut Ui, b: &Books, shell: &mut Shell<'_>) {
    let p = pal(ui.ctx());
    let mut kept_go: Option<Route> = None;
    page(ui, "company", |ui| {
        let c = &b.settings.company;
        widgets::page_header_ask(
            ui,
            &c.name,
            "The company's profile and the standing parts of its books.",
            "change a company setting",
        );
        columns(ui, 980.0, &[1.0, 1.0], |i, ui| match i {
            0 => {
                widgets::titled_card(
                    ui,
                    "Profile",
                    |_| {},
                    |ui| {
                        let profile = profile_data(b);
                        // The currency is always known: facts are the rest.
                        if profile.only_base_currency {
                            ui.label(
                                RichText::new(
                                    "No company facts set yet: your assistant records them as you give them.",
                                )
                                .color(p.muted),
                            );
                        }
                        for row in &profile.rows {
                            kv(ui, &row.label, &row.value);
                            // Who set it, and when (settings kept in the
                            // books carry their source).
                            if let Some((by, on)) = &row.provenance {
                                provenance(ui, by, *on);
                            }
                        }
                        ui.label(
                            RichText::new(
                                "Kept in the books: your assistant changes settings, with who decided and when.",
                            )
                            .font(theme::regular(12.0))
                            .color(p.muted),
                        );
                    },
                );
                kept_cards(ui, b, &mut kept_go);
            }
            _ => {
                widgets::titled_card(
                    ui,
                    "Owners",
                    |_| {},
                    |ui| match owners_data(b) {
                        OwnersData::Equity(rows) => {
                            for row in rows {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new(&row.label).font(theme::regular(13.0)));
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.label(
                                                RichText::new(fmt::accounting(row.balance))
                                                    .font(theme::semibold(13.0)),
                                            );
                                        },
                                    );
                                });
                            }
                        }
                        OwnersData::Members(rows) => {
                            for m in rows {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new(&m.name).font(theme::semibold(13.5)));
                                    widgets::pill(ui, &m.share_pct, p.accent, p.accent_soft);
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.label(
                                                RichText::new(fmt::dollars(m.balance))
                                                    .font(theme::semibold(13.5)),
                                            );
                                        },
                                    );
                                });
                                if let Some(cap) = &m.capital_account {
                                    ui.label(
                                        RichText::new(cap)
                                            .font(theme::regular(12.0))
                                            .color(p.muted),
                                    );
                                }
                                ui.add_space(6.0);
                            }
                        }
                    },
                );
                ui.add_space(12.0);
                widgets::titled_card(
                    ui,
                    "Periods",
                    |_| {},
                    |ui| {
                        let periods = b.ledger.list_periods();
                        if periods.is_empty() {
                            ui.label(RichText::new("No periods yet. Closing a period locks it and moves its earnings into equity.").color(p.muted));
                        }
                        for per in periods {
                            ui.horizontal_wrapped(|ui| {
                                let (g, color) = match per.status {
                                    PeriodStatus::Closed => (icon::LOCK, p.muted),
                                    PeriodStatus::Open => (icon::LOCK_OPEN, p.warning),
                                };
                                ui.label(RichText::new(g).color(color));
                                ui.label(RichText::new(&per.name).font(theme::semibold(13.0)));
                                ui.label(
                                    RichText::new(format!(
                                        "{} – {}",
                                        fmt::date(per.start),
                                        fmt::date(per.end)
                                    ))
                                    .color(p.muted),
                                );
                                if let Some(e) = per.closing_entry
                                    && widgets::link(
                                        ui,
                                        RichText::new(format!("closing entry #{e}"))
                                            .color(p.accent),
                                    )
                                    .clicked()
                                {
                                    shell.go(Route::Entry(e));
                                }
                            });
                        }
                    },
                );
            }
        });
        let subjects = company_document_subjects(b);
        let mut go = None;
        super::documents::documents_card_with(
            ui,
            b,
            "Company documents",
            &subjects,
            &[Subject::Company],
            "No documents linked to the company, its periods, or its schedules yet (formation papers, the operating agreement, tax filings).",
            &mut go,
        );
        ui.add_space(16.0);
        if let Some(r) = go {
            shell.go(r);
        }
        assets(ui, b, shell);
        schedules(ui, b);
        recurring(ui, b);
        parties(ui, b, shell);
    });
    if let Some(r) = kept_go {
        shell.go(r);
    }
}

fn assets(ui: &mut Ui, b: &Books, shell: &mut Shell<'_>) {
    let p = pal(ui.ctx());
    let rows = asset_rows(b);
    if rows.is_empty() {
        return;
    }
    let mut go = None;
    let (register, _) = widgets::titled_card(
        ui,
        "Fixed assets",
        |ui| {
            widgets::link(
                ui,
                RichText::new(format!("Asset register {}", icon::ARROW_RIGHT))
                    .font(theme::regular(12.5))
                    .color(p.accent),
            )
            .clicked()
        },
        |ui| {
            for a in &rows {
                ui.horizontal_wrapped(|ui| {
                    if widgets::link(ui, RichText::new(&a.label).font(theme::semibold(13.5)))
                        .clicked()
                    {
                        go = Some(a.id);
                    }
                    ui.label(
                        RichText::new(&a.status_line)
                            .font(theme::regular(12.0))
                            .color(p.muted),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(&a.book_value_text).font(theme::semibold(13.0)));
                    });
                });
                if let Some((frac, label)) = &a.progress {
                    progress(ui, *frac, label);
                }
                ui.add_space(8.0);
            }
        },
    );
    if let Some(id) = go {
        shell.go(Route::Asset(id));
    }
    if register {
        shell.go(Route::Assets);
    }
    ui.add_space(16.0);
}

fn progress(ui: &mut Ui, frac: f32, label: &str) {
    let p = pal(ui.ctx());
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 8.0), Sense::hover());
    ui.painter().rect_filled(r, CornerRadius::same(4), p.hover);
    let mut done = r;
    done.set_width(r.width() * frac.clamp(0.0, 1.0));
    ui.painter()
        .rect_filled(done, CornerRadius::same(4), p.accent);
    ui.label(
        RichText::new(label)
            .font(theme::regular(11.5))
            .color(p.faint),
    );
}

fn schedules(ui: &mut Ui, b: &Books) {
    let p = pal(ui.ctx());
    let list = schedule_rows(b);
    if list.is_empty() {
        return;
    }
    widgets::titled_card(
        ui,
        "Amortization schedules",
        |_| {},
        |ui| {
            for s in list {
                match s.plan {
                    Err(e) => {
                        ui.label(RichText::new(&s.description).font(theme::semibold(13.5)));
                        ui.label(
                            RichText::new(e)
                                .font(theme::regular(12.0))
                                .color(p.negative),
                        );
                        ui.add_space(8.0);
                    }
                    Ok(m) => {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(&s.description).font(theme::semibold(13.5)));
                            ui.label(
                                RichText::new(&m.subtitle)
                                    .font(theme::regular(12.0))
                                    .color(p.muted),
                            );
                            if m.due_count > 0 {
                                widgets::pill(
                                    ui,
                                    &format!("{} due", m.due_count),
                                    p.warning,
                                    p.warning_soft,
                                );
                            }
                        });
                        progress(ui, m.frac, &m.progress_label);
                        ui.add_space(8.0);
                    }
                }
            }
        },
    );
    ui.add_space(16.0);
}

fn recurring(ui: &mut Ui, b: &Books) {
    let p = pal(ui.ctx());
    let list = recurring_rows(b);
    if list.is_empty() {
        return;
    }
    widgets::titled_card(
        ui,
        "Recurring entries",
        |_| {},
        |ui| {
            for r in list {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(&r.description).font(theme::semibold(13.5)));
                    ui.label(
                        RichText::new(&r.subtitle)
                            .font(theme::regular(12.0))
                            .color(p.muted),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(&r.status_text)
                                .font(theme::regular(12.5))
                                .color(if r.due_now { p.warning } else { p.muted }),
                        );
                    });
                });
                ui.label(
                    RichText::new(&r.generated_note)
                        .font(theme::regular(11.5))
                        .color(p.faint),
                );
                ui.add_space(6.0);
            }
        },
    );
    ui.add_space(16.0);
}

fn parties(ui: &mut Ui, b: &Books, shell: &mut Shell<'_>) {
    let p = pal(ui.ctx());
    let mut go: Option<Route> = None;
    // A record's name opens its party.
    let mut name = |ui: &mut Ui, text: &str, party: Option<u64>| {
        let r = widgets::link(ui, RichText::new(text).font(theme::semibold(13.0)));
        if let Some(id) = party
            && r.on_hover_text("Open this party").clicked()
        {
            go = Some(Route::Party(id));
        }
    };
    let vendors = vendor_rows(b);
    let customers = customer_rows(b);
    columns(ui, 980.0, &[1.0, 1.0], |i, ui| match i {
        0 => {
            widgets::titled_card(
                ui,
                "Vendors",
                |_| {},
                |ui| {
                    if vendors.is_empty() {
                        ui.label(RichText::new("No vendors yet.").color(p.muted));
                    }
                    for v in &vendors {
                        ui.horizontal_wrapped(|ui| {
                            name(ui, &v.name, v.party);
                            match v.badge {
                                Vendor1099Badge::Files {
                                    form_label,
                                    tin_on_file,
                                } => {
                                    widgets::pill(ui, form_label, p.accent, p.accent_soft);
                                    if tin_on_file {
                                        widgets::pill(ui, "W-9", p.positive, p.positive_soft);
                                    } else {
                                        widgets::pill(ui, "no W-9", p.negative, p.negative_soft);
                                    }
                                }
                                Vendor1099Badge::NotReportable => {
                                    widgets::pill(ui, "No 1099", p.muted, p.hover);
                                }
                                // Undecided: nothing to show (the 1099
                                // worksheet and Needs attention ask).
                                Vendor1099Badge::Undecided => {}
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if let Some(paid) = &v.paid_text {
                                        ui.label(
                                            RichText::new(paid)
                                                .font(theme::regular(12.5))
                                                .color(p.muted),
                                        );
                                    }
                                },
                            );
                        });
                    }
                },
            );
        }
        _ => {
            widgets::titled_card(
                ui,
                "Customers",
                |_| {},
                |ui| {
                    if customers.is_empty() {
                        ui.label(RichText::new("No customers yet.").color(p.muted));
                    }
                    for c in &customers {
                        ui.horizontal_wrapped(|ui| {
                            name(ui, &c.name, c.party);
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if let Some(owed) = &c.owed_text {
                                        ui.label(
                                            RichText::new(owed)
                                                .font(theme::regular(12.5))
                                                .color(p.muted),
                                        );
                                    }
                                },
                            );
                        });
                    }
                },
            );
        }
    });
    if let Some(r) = go {
        shell.go(r);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{Build, beside, cents, d, find, has, render_all};
    use ledger_core::arap::DocumentLine;
    use ledger_core::{AccountType, Currency, Frequency, Money, NewRecurring, NewSchedule, Side};

    /// The company page: each amortization schedule's recognized share as
    /// a bar (three of twelve months posted: a quarter), each recurring
    /// entry, and each customer with what they owe, theirs alone.
    #[test]
    fn the_company_page_says_what_each_record_holds() {
        let mut b = Build::new("company");
        let (cash, capital, rent) = (b.cash, b.capital, b.rent);
        let prepaid =
            b.s.add_account("1300", "Prepaid", AccountType::Asset, None, false)
                .unwrap();
        let insurance =
            b.s.add_account("6300", "Insurance", AccountType::Expense, None, false)
                .unwrap();
        b.post(d(2026, 1, 2), cash, capital, 1_000_000);
        b.post(d(2026, 1, 2), prepaid, cash, 120_000);
        let usd = |c: i64| Money::new(cents(c), Currency::USD);
        b.s.register_schedule(NewSchedule {
            description: "Insurance plan".into(),
            kind: ledger_core::ScheduleKind::PrepaidExpense,
            total: usd(120_000),
            start: d(2026, 1, 1),
            months: 12,
            balance_account: prepaid,
            pl_account: insurance,
            convention: ledger_core::ScheduleConvention::MonthlyEven,
        })
        .unwrap();
        b.s.run_schedules(d(2026, 3, 31)).unwrap();
        b.s.register_recurring(NewRecurring {
            description: "Office rent".into(),
            lines: vec![
                (rent, Side::Debit, usd(50_000)),
                (cash, Side::Credit, usd(50_000)),
            ],
            frequency: Frequency::Monthly,
            start: d(2026, 1, 20),
            end: None,
        })
        .unwrap();
        let line = |c: i64| {
            vec![DocumentLine {
                description: "work".into(),
                amount: cents(c),
                class_id: None,
                account: None,
                quantity: None,
                unit_price: None,
            }]
        };
        let acme = b.s.add_customer("Acme").unwrap();
        let beta = b.s.add_customer("Beta").unwrap();
        b.s.add_customer("Gamma").unwrap();
        b.s.create_invoice(acme, d(2026, 9, 1), d(2026, 10, 1), line(120_000))
            .unwrap();
        b.s.create_invoice(beta, d(2026, 9, 1), d(2026, 10, 1), line(20_000))
            .unwrap();
        let (_dir, books) = b.books();
        let (texts, rects, p) = render_all(books, Route::Company, |_| {});
        find(&texts, "Amortization schedules");
        let label = find(
            &texts,
            "$300.00 of $1,200.00 recognized \u{b7} $900.00 left",
        );
        // The bar just above it: the track, and the part done.
        let near = |fill: egui::Color32| {
            rects
                .iter()
                .filter(|(r, f)| {
                    *f == fill
                        && r.height() <= 8.5
                        && (label.pos.y - r.max.y) >= 0.0
                        && (label.pos.y - r.max.y) < 12.0
                })
                .map(|(r, _)| r.width())
                .fold(0.0f32, f32::max)
        };
        let (track, done) = (near(p.hover), near(p.accent));
        assert!(track > 100.0, "track {track}");
        assert!((done / track - 0.25).abs() < 0.01, "{done} of {track}");
        find(&texts, "Recurring entries");
        find(&texts, "Office rent");
        find(&texts, "Vendors");
        find(&texts, "Customers");
        assert_eq!(beside(&texts, "Acme").text, "owes $1,200.00");
        assert_eq!(beside(&texts, "Beta").text, "owes $200.00");
        assert!(!has(&texts, "owes $0.00"));
    }
}
