//! Plain text helpers that know nothing about syntax.

/// Whether text is only ASCII whitespace.
pub fn is_blank(text: &str) -> bool {
    // `trim_ascii` would keep a vertical tab.
    text.bytes().all(|byte| matches!(byte, b' ' | b'\t'..=b'\r'))
}
