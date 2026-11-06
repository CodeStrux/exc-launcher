//! Output-side defense against terminal escape injection: text that comes
//! from a config file or a helper process is passed through [`term_safe`]
//! before it is printed, so an embedded ESC/CSI/OSC sequence shows up as
//! inert text instead of being interpreted by the terminal.

use std::borrow::Cow;

/// Replaces every control character (C0, DEL and C1) with its `\u{..}`
/// escape. Borrows when there is nothing to replace.
pub fn term_safe(s: &str) -> Cow<'_, str> {
    if !s.chars().any(char::is_control) {
        return s.into();
    }
    s.chars()
        .map(|c| if c.is_control() { c.escape_unicode().to_string() } else { c.to_string() })
        .collect::<String>()
        .into()
}

/// Bidirectional-override and isolate characters (U+202A–U+202E,
/// U+2066–U+2069), which can make displayed text read differently from
/// what it is.
pub fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_control_characters() {
        assert_eq!(term_safe("a\u{1b}b"), "a\\u{1b}b");
        assert_eq!(term_safe("x\u{9b}y\u{7f}"), "x\\u{9b}y\\u{7f}");
    }

    #[test]
    fn borrows_clean_text() {
        assert!(matches!(term_safe("plain text"), Cow::Borrowed(_)));
    }
}
