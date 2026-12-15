//! Preferences for the app-wide color scheme and its menu filter.

use crate::schemes::{self, Filter, Scheme};

/// Where the viewer keeps its color scheme ("Family/Variant").
const SCHEME_KEY: &str = "scheme";
/// Where it keeps its scheme menu's filter.
const FILTER_KEY: &str = "scheme_filter";

/// The scheme and menu filter kept from last time (`get` reads the
/// viewer's preferences): the scheme kept; before schemes, the light or
/// dark choice kept as "dark"; else the viewer's own for the system's
/// mode (schemes INVARIANT 4).
pub(crate) fn restored(
    get: impl Fn(&str) -> Option<String>,
    system_dark: bool,
) -> (&'static Scheme, Filter) {
    let dark = get("dark").map_or(system_dark, |v| v == "true");
    let scheme = get(SCHEME_KEY).map_or_else(|| schemes::own(dark), |k| Scheme::from_key(&k, dark));
    let filter = get(FILTER_KEY)
        .and_then(|f| Filter::from_name(&f))
        .unwrap_or_default();
    (scheme, filter)
}

/// Keep the scheme and filter (the keys they have always had).
pub(crate) fn keep(scheme: &Scheme, filter: Filter, set: &mut dyn FnMut(&str, String)) {
    set(SCHEME_KEY, scheme.key());
    set(FILTER_KEY, filter.name().to_string());
    set("dark", scheme.dark.to_string());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn kept(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |k| map.get(k).cloned()
    }

    #[test]
    fn the_kept_scheme_and_filter_come_back() {
        let (s, f) = restored(
            kept(&[
                ("scheme", "Ayu/Mirage"),
                ("scheme_filter", "Dark"),
                ("dark", "false"),
            ]),
            false,
        );
        assert_eq!(s.key(), "Ayu/Mirage", "the scheme wins over the old choice");
        assert_eq!(f, Filter::Dark);
    }

    #[test]
    fn before_schemes_the_light_or_dark_choice_is_kept() {
        let (s, f) = restored(kept(&[("dark", "true")]), false);
        assert!(std::ptr::eq(s, schemes::own(true)));
        assert_eq!(f, Filter::All);
        let (s, _) = restored(kept(&[("dark", "false")]), true);
        assert!(std::ptr::eq(s, schemes::own(false)));
    }

    #[test]
    fn with_nothing_kept_the_systems_mode_decides() {
        for dark in [false, true] {
            let (s, f) = restored(kept(&[]), dark);
            assert!(std::ptr::eq(s, schemes::own(dark)));
            assert_eq!(f, Filter::All);
        }
    }

    #[test]
    fn a_lost_scheme_or_filter_falls_back() {
        let (s, f) = restored(
            kept(&[
                ("scheme", "Gone/Away"),
                ("scheme_filter", "Sepia"),
                ("dark", "true"),
            ]),
            false,
        );
        assert!(std::ptr::eq(s, schemes::own(true)));
        assert_eq!(f, Filter::All);
    }
}
