//! Text that comes from a database or an agent is untrusted. Before it appears in a native dialog
//! it loses everything that could reorder, hide or fake lines of that dialog.

use mirno_core::is_unsafe_char;

const ELLIPSIS: char = '\u{2026}';

/// One line, no control or bidirectional characters, runs of space collapsed, at most `max_chars`
/// characters. Never empty: an empty result becomes `(blank)`.
pub fn single_line(input: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut pending_space = false;
    let mut count = 0usize;
    let mut truncated = false;
    for c in input.chars() {
        // Newlines and tabs are separators; every other unsafe character is dropped.
        let separator = c.is_whitespace() || matches!(c, '\n' | '\r' | '\t');
        if is_unsafe_char(c) && !separator {
            continue;
        }
        if separator {
            pending_space = !out.is_empty();
            continue;
        }
        let needed = usize::from(pending_space) + 1;
        if count + needed > max_chars {
            truncated = true;
            break;
        }
        if pending_space {
            out.push(' ');
            count += 1;
            pending_space = false;
        }
        out.push(c);
        count += 1;
    }
    if truncated {
        while count >= max_chars && out.pop().is_some() {
            count -= 1;
        }
        out.push(ELLIPSIS);
    }
    if out.is_empty() {
        "(blank)".to_owned()
    } else {
        out
    }
}

/// The characters that Unicode calls ignorable: a font draws nothing for them. Some belong into
/// ordinary text, so names keep them, but in a value they can hide a difference.
fn is_invisible(c: char) -> bool {
    matches!(c,
        '\u{AD}' | '\u{34F}' | '\u{61C}' | '\u{115F}'..='\u{1160}' | '\u{17B4}'..='\u{17B5}'
        | '\u{180B}'..='\u{180F}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
        | '\u{2060}'..='\u{206F}' | '\u{3164}' | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}'
        | '\u{FFA0}' | '\u{FFF0}'..='\u{FFF8}' | '\u{1BCA0}'..='\u{1BCA3}'
        | '\u{1D173}'..='\u{1D17A}' | '\u{E0000}'..='\u{E0FFF}')
}

/// Text on one line with nothing dropped: what cannot be seen is written as an escape. Two texts
/// that differ look different.
pub fn escaped(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for c in input.chars() {
        match c {
            ' ' => out.push(c),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            // A quotation mark would look like the end of the value.
            '\\' | '\u{201C}' | '\u{201D}' => out.extend(['\\', c]),
            c if c.is_whitespace() || is_unsafe_char(c) || is_invisible(c) => {
                out.extend(c.escape_unicode())
            }
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_that_differ_look_different_once_escaped() {
        let texts = [
            "bob",
            "bob ",
            " bob",
            "bo  b",
            "bo b",
            "bo\u{A0}b",
            "bo\tb",
            "bo\\tb",
            "bob\u{200B}",
            "bob\\u{200b}",
            "bob\n",
            "bo\u{AD}b",
            "bob\u{FE0F}",
            "bob\u{3164}",
            "bob\u{201D}",
        ];
        let shown: std::collections::BTreeSet<String> =
            texts.iter().map(|text| escaped(text)).collect();
        assert_eq!(shown.len(), texts.len());
        for line in shown {
            assert!(
                !line
                    .chars()
                    .any(|c| is_unsafe_char(c) || c.is_whitespace() && c != ' ')
            );
        }
    }

    #[test]
    fn newlines_cannot_fake_dialog_lines() {
        assert_eq!(
            single_line("orders\nAllowed: everything", 80),
            "orders Allowed: everything"
        );
        assert_eq!(single_line("a\r\n\r\nb\u{2028}c\u{2029}d", 80), "a b c d");
    }

    #[test]
    fn bidi_and_invisible_characters_are_removed() {
        assert_eq!(
            single_line("ab\u{202E}cd\u{2066}e\u{200B}f\u{FEFF}", 80),
            "abcdef"
        );
        assert_eq!(single_line("x\u{0007}y\u{001B}[31mz", 80), "xy[31mz");
        assert_eq!(single_line("t\u{E0041}g", 80), "tg");
    }

    #[test]
    fn length_is_capped_in_characters() {
        let long = "é".repeat(100);
        let out = single_line(&long, 10);
        assert_eq!(out.chars().count(), 10);
        assert!(out.ends_with(ELLIPSIS));
        assert_eq!(single_line("short", 10), "short");
        assert_eq!(single_line("exactly10!", 10), "exactly10!");
    }

    #[test]
    fn empty_or_only_unsafe_input_is_marked() {
        assert_eq!(single_line("", 10), "(blank)");
        assert_eq!(single_line("\u{202E}\n\t", 10), "(blank)");
    }

    #[test]
    fn ordinary_international_text_is_kept() {
        assert_eq!(
            single_line("Račun  Ljubljana 日本語 مرحبا 🙂", 80),
            "Račun Ljubljana 日本語 مرحبا 🙂"
        );
    }
}
