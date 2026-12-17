//! Human stderr rendering only. Structured and raw protocol data stays unchanged.
use std::fmt;

fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        if character.is_control() {
            out.extend(character.escape_debug());
        } else if matches!(character, '\u{061c}' | '\u{200e}' | '\u{200f}'
            | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        {
            // Direction/line controls can spoof diagnostics without an ESC byte.
            out.extend(character.escape_unicode());
        } else {
            out.push(character);
        }
    }
    out
}

pub(crate) fn emit(message: fmt::Arguments<'_>) {
    // Only this trusted final newline is written as a terminal control byte.
    eprintln!("{}", escaped(&message.to_string()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_readable_unicode_and_escapes_terminal_and_direction_controls() {
        assert_eq!(escaped("café 雪 😀"), "café 雪 😀");
        assert_eq!(escaped("a\nb\rc\td"), "a\\nb\\rc\\td");
        let text = escaped("\u{1b}[2J\u{7}\u{9b}2J\u{202e}abc\u{2028}");
        assert_eq!(text, "\\u{1b}[2J\\u{7}\\u{9b}2J\\u{202e}abc\\u{2028}");
        assert!(!text.chars().any(char::is_control));
    }
}
