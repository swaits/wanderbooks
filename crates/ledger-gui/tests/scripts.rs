//! Names in other scripts show as written (P3 review round 2): the viewer
//! bundles the PDFs' own Noto fonts (`ledger_import::fonts`), so an
//! account named in Chinese, Arabic, Hebrew, Thai or Hindi is drawn with
//! its own letters, never as empty boxes.
//!
//! ```text
//! GOAL: the owner reads every name the books hold, in any script.
//! SOURCE: DECISION (lead, P3 review round 2, 2026-10-20).
//! ```
//!
//! Set `SHOT_DIR` when running `gpui_screenshot` to save the Accounts page
//! as `scripts.png` there, to look at.

use ledger_core::{AccountType, Currency, Money, Side};
use ledger_gui::books::Books;
use ledger_gui::pages::accounts::chart_groups;
use ledger_gui::{Source, data};
use ledger_store::Store;
use rust_decimal::Decimal;
use std::path::PathBuf;

/// A test's dir, removed when the test ends, pass or panic.
struct TestDir(PathBuf);

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The names, each its own script.
const NAMES: [&str; 5] = ["北京 办公室", "مكتب الرياض", "שכר דירה", "ค่าเช่า", "किराया"];

fn build_script_books(tag: &str) -> (TestDir, Books) {
    let dir = TestDir(
        std::env::temp_dir().join(format!("ledger-gui-scripts-{tag}-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&dir.0);
    let data_dir = dir.0.join("books-data");
    let mut s = Store::create(&data_dir, Currency::USD).unwrap();
    let cash = s
        .add_account("1000", "Checking", AccountType::Asset, None, false)
        .unwrap();
    // Each account with a payment on it, so the page lists it.
    for (i, name) in NAMES.iter().enumerate() {
        let id = s
            .add_account(&format!("6{i}00"), name, AccountType::Expense, None, false)
            .unwrap();
        let day = chrono::NaiveDate::from_ymd_opt(2026, 10, 1 + i as u32).unwrap();
        let e = s.create_entry(day, name).unwrap();
        let m = Money::new(Decimal::new(10_000 * (i as i64 + 1), 2), Currency::USD);
        s.add_line(e, id, Side::Debit, m).unwrap();
        s.add_line(e, cash, Side::Credit, m).unwrap();
        s.attach_receipt(Some(e), "r.pdf", "application/pdf", b"%PDF r", None)
            .unwrap();
        s.post_entry(e).unwrap();
    }
    drop(s);
    let books = data::load_once(&Source {
        data_dir,
        today: Some(chrono::NaiveDate::from_ymd_opt(2026, 10, 20).unwrap()),
    })
    .unwrap();
    (dir, books)
}

#[test]
fn account_names_in_other_scripts_load_into_chart() {
    let (_dir, books) = build_script_books("pure");
    let listed: Vec<String> = chart_groups(&books, false)
        .into_iter()
        .flat_map(|(_, rows)| rows.into_iter().map(|r| r.name))
        .collect();
    for name in NAMES {
        assert!(
            listed.iter().any(|n| n == name),
            "{name} missing from chart_groups: {listed:?}"
        );
    }
}

#[test]
fn bundled_fonts_cover_every_script_name_with_nonzero_glyphs() {
    let primary_bytes: [&[u8]; 4] = [
        include_bytes!("../assets/fonts/InterTab-Regular.ttf"),
        include_bytes!("../assets/fonts/InterTab-SemiBold.ttf"),
        include_bytes!("../assets/fonts/InterTab-Bold.ttf"),
        include_bytes!("../assets/fonts/Hack-Regular.ttf"),
    ];
    use skrifa::prelude::*;
    let primary_faces: Vec<FontRef<'_>> = primary_bytes
        .iter()
        .map(|b| FontRef::new(b).expect("valid primary font"))
        .collect();
    let fallback_faces: Vec<(&str, FontRef<'_>)> = ledger_import::fonts::FALLBACKS
        .iter()
        .map(|(name, bytes)| (*name, FontRef::new(bytes).expect("valid fallback font")))
        .collect();

    for name in NAMES {
        for ch in name.chars().filter(|c| !c.is_whitespace()) {
            assert!(
                primary_faces
                    .iter()
                    .all(|face| face.charmap().map(ch).is_none()),
                "expected primary UI/mono fonts to lack {ch:?} of {name}"
            );
            let covered = fallback_faces.iter().any(|(_, face)| {
                face.charmap().map(ch).is_some_and(|gid| {
                    gid.to_u32() != 0
                        && face
                            .glyph_metrics(Size::unscaled(), LocationRef::default())
                            .bounds(gid)
                            .is_some_and(|bb| bb.x_max > bb.x_min && bb.y_max > bb.y_min)
                })
            });
            assert!(
                covered,
                "{ch:?} of {name} missing nonzero glyph in bundled FALLBACKS"
            );
        }
    }
}

#[cfg(feature = "gpui-tests")]
#[path = "support/gpui.rs"]
mod gpui_support;

#[cfg(feature = "gpui-tests")]
#[gpui::test]
fn gpui_accounts_page_lists_all_five_script_names(cx: &mut gpui::TestAppContext) {
    use gpui::{px, size};
    use ledger_gui::nav::Route;
    use std::sync::Arc;

    let (_dir, books) = build_script_books("gpui");
    let (_view, cx) = gpui_support::open_route(
        cx,
        Arc::new(books),
        Route::Accounts,
        size(px(1100.0), px(640.0)),
    );
    gpui_support::require_bounds(cx, "accounts");
    for i in 0..NAMES.len() {
        gpui_support::require_bounds(cx, &format!("account-6{i}00"));
    }
    let tree = gpui_support::a11y_tree(cx);
    for name in NAMES {
        assert!(
            tree.has_label_containing(name),
            "{name} missing from GPUI Accounts page a11y tree: {:?}",
            tree.all_labels()
        );
    }
}

#[cfg(all(feature = "gpui-tests", target_os = "linux"))]
#[test]
fn gpui_text_system_shapes_all_five_scripts_with_nonzero_bundled_glyphs() {
    use gpui::{FontWeight, HeadlessAppContext, SharedString, TextRun, black, px};
    use ledger_gui::ui::theme;

    let bundled = theme::bundled_fonts();
    for (family, bytes) in &ledger_import::fonts::FALLBACKS {
        assert!(
            bundled.iter().any(|b| std::ptr::eq(b.as_ref(), *bytes)),
            "theme::bundled_fonts() missing {family} pointer from ledger_import::fonts::FALLBACKS"
        );
    }

    let text_system = gpui_platform::current_platform(true).text_system();
    let mut cx = HeadlessAppContext::new(text_system);
    cx.update(|app| {
        theme::install_fonts(app).expect("bundled fonts register on GPUI text system");
        let registered = app.text_system().all_font_names();
        for (family, _) in &ledger_import::fonts::FALLBACKS {
            assert!(
                registered.iter().any(|name| name == family),
                "GPUI text system missing registered fallback `{family}`: {registered:?}"
            );
        }

        let wts = gpui::WindowTextSystem::new(app.text_system().clone());
        for font in [
            theme::ui_font(FontWeight::NORMAL),
            theme::ui_font(FontWeight::SEMIBOLD),
            theme::ui_font(FontWeight::BOLD),
            theme::mono_font(),
        ] {
            for name in NAMES {
                let run = TextRun {
                    len: name.len(),
                    font: font.clone(),
                    color: black(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let shaped = wts.layout_line(SharedString::from(name), px(14.0), &[run], None);
                assert!(
                    shaped.width > px(0.0),
                    "`{name}` shaped to zero width in {:?}",
                    font.family
                );
                assert!(
                    !shaped.runs.is_empty(),
                    "`{name}` produced no shaped runs in {:?}",
                    font.family
                );
                for srun in &shaped.runs {
                    for glyph in &srun.glyphs {
                        assert_ne!(
                            glyph.id.0, 0,
                            "empty box (.notdef) glyph for `{name}` in {:?}",
                            font.family
                        );
                    }
                }
            }
        }
    });
}
