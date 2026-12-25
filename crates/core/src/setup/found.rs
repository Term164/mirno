//! The tables and columns a check found, as the setup window offers them for hiding.

use crate::restricted::RestrictedColumns;
use mirno_contracts::{CatalogTable, FoundColumn, FoundTable};

/// The words of a name, lower case: `apiKey`, `API_KEY` and `api-key` are all `api key`.
fn words(name: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut before = ' ';
    for c in name.chars() {
        let starts = !before.is_alphanumeric() || (c.is_uppercase() && before.is_lowercase());
        if c.is_alphanumeric() {
            if starts {
                words.push(String::new());
            }
            if let Some(word) = words.last_mut() {
                word.extend(c.to_lowercase());
            }
        }
        before = c;
    }
    words
}

fn is_word(found: &str, wanted: &str) -> bool {
    found == wanted || found.strip_suffix('s') == Some(wanted)
}

/// Only a suggestion: a name says nothing certain about what a column holds.
fn looks_sensitive(column: &str, sensitive: &[String]) -> bool {
    let name = words(column);
    sensitive.iter().map(|entry| words(entry)).any(|entry| {
        !entry.is_empty()
            && name
                .windows(entry.len())
                .any(|part| part.iter().zip(&entry).all(|(a, b)| is_word(a, b)))
    })
}

/// A column is hidden by the name of its table in every schema, so tables of one name are one here.
pub(super) fn found_tables(catalog: &[CatalogTable], sensitive: &[String]) -> Vec<FoundTable> {
    let mut found: Vec<FoundTable> = Vec::new();
    let mut at = std::collections::HashMap::new();
    for table in catalog {
        let index = *at.entry(table.name.to_lowercase()).or_insert_with(|| {
            found.push(FoundTable {
                name: table.name.clone(),
                columns: Vec::new(),
            });
            found.len() - 1
        });
        let columns = &mut found[index].columns;
        for column in &table.columns {
            if !columns
                .iter()
                .any(|known| RestrictedColumns::same_name(&known.name, &column.name))
            {
                columns.push(FoundColumn {
                    name: column.name.clone(),
                    looks_sensitive: looks_sensitive(&column.name, sensitive),
                });
            }
        }
    }
    found
}
