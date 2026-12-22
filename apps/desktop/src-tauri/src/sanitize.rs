//! Text that comes from a database or an agent is untrusted. Before it appears in a native dialog
//! it loses everything that could reorder, hide or fake lines of that dialog.

const ELLIPSIS: char = '\u{2026}';

/// True for characters that can reorder text, hide it or break a line.
fn is_unsafe(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{061C}'                  // Arabic letter mark
            | '\u{200B}'..='\u{200F}'   // zero width and direction marks
            | '\u{2028}'..='\u{202E}'   // line and paragraph separators, embeddings, overrides
            | '\u{2060}'..='\u{2069}'   // word joiner, invisibles, isolates
            | '\u{FEFF}'                // byte order mark
            | '\u{FFF9}'..='\u{FFFB}'   // interlinear annotation
            | '\u{E0000}'..='\u{E007F}' // tag characters
        )
}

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
        if is_unsafe(c) && !separator {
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

#[cfg(test)]
mod tests {
    use super::*;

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
