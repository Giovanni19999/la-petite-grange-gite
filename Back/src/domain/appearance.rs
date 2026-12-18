//! Themes of the site (F020, ADR-0028): a closed list of light themes, blue first.
//!
//! The colours themselves live in the catalogue of the Front; the API only knows their codes.

/// Codes of the offered themes; the first one is the original theme.
pub const THEMES: [&str; 6] = [
    "blue",
    "green",
    "terracotta",
    "raspberry",
    "violet",
    "stone",
];

/// The original theme, applied when nothing else is published.
pub const ORIGINAL_THEME: &str = THEMES[0];

/// Whether a code is an offered theme.
#[must_use]
pub fn is_offered(code: &str) -> bool {
    THEMES.contains(&code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f020_s01_blue_is_the_original_theme() {
        assert_eq!(ORIGINAL_THEME, "blue");
    }

    #[test]
    fn f020_s07_only_offered_themes() {
        assert!(is_offered("green"));
        assert!(!is_offered("dark"));
        assert!(!is_offered("Blue"));
        assert!(!is_offered(""));
    }
}
