//! Writes names and texts as SQL that the check of this crate and the server read the same way.

use mirno_contracts::Dialect;
use std::fmt::Write as _;

pub(crate) fn quoted_name(dialect: Dialect, name: &str) -> String {
    match dialect {
        Dialect::Mysql => format!("`{}`", name.replace('`', "``")),
        Dialect::Sqlite | Dialect::Postgres => format!("\"{}\"", name.replace('"', "\"\"")),
    }
}

/// The parser keeps a text without saying how its quotes were written. Where two quotes stand
/// together, or one after a backslash, it takes them for one quote when it writes the text again.
fn is_kept_by_the_parser(text: &str) -> bool {
    !text.contains("''") && !text.contains("\\'")
}

pub(crate) fn text_literal(dialect: Dialect, text: &str) -> Option<String> {
    if text.contains('\0') {
        return None;
    }
    let plain = || format!("'{}'", text.replace('\'', "''"));
    Some(match dialect {
        // What a backslash means there depends on the settings of the server.
        Dialect::Mysql if text.contains('\\') || !is_kept_by_the_parser(text) => {
            let hex = text.bytes().fold(String::new(), |mut hex, byte| {
                let _ = write!(hex, "{byte:02X}");
                hex
            });
            format!("CONVERT(X'{hex}' USING utf8mb4)")
        }
        _ if is_kept_by_the_parser(text) => plain(),
        Dialect::Postgres => format!("E'{}'", text.replace('\\', "\\\\").replace('\'', "\\'")),
        // Each quote ends one part, so no two of them stand together in a part.
        Dialect::Sqlite | Dialect::Mysql => {
            let parts: Vec<String> = text
                .split_inclusive('\'')
                .flat_map(|part| match part.strip_suffix("\\'") {
                    Some(before) => vec![format!("{before}\\"), "'".to_owned()],
                    None => vec![part.to_owned()],
                })
                .map(|part| format!("'{}'", part.replace('\'', "''")))
                .collect();
            format!("({})", parts.join(" || "))
        }
    })
}
