//! Identifier handling shared by the walker, the grant checks and messages.

use sqlparser::ast::{Ident, ObjectName, ObjectNamePart};

use crate::limits::MAX_ECHOED_NAME;

/// Unquoted identifiers fold to lower case. Quoted identifiers keep their spelling.
pub(crate) fn ident_name(ident: &Ident) -> String {
    if ident.quote_style.is_some() {
        ident.value.clone()
    } else {
        ident.value.to_lowercase()
    }
}

/// Plain identifier parts of a name, or `None` when any part is not a simple identifier.
pub(crate) fn plain_parts(name: &ObjectName) -> Option<Vec<&Ident>> {
    name.0
        .iter()
        .map(|part| match part {
            ObjectNamePart::Identifier(ident) => Some(ident),
            ObjectNamePart::Function(_) => None,
        })
        .collect()
}

/// Makes user text safe to put in a sentence: printable name characters only, bounded length.
pub(crate) fn echo(text: &str) -> String {
    let mut shown: String = text
        .chars()
        .take(MAX_ECHOED_NAME)
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '_' | '.' | '$') {
                c
            } else {
                '?'
            }
        })
        .collect();
    if text.chars().count() > MAX_ECHOED_NAME {
        shown.push_str("...");
    }
    shown
}
