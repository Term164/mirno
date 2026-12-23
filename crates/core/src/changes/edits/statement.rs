//! One UPDATE for all edited cells. A person can read it, copy it and run it elsewhere.

use super::source::Source;
use mirno_contracts::Dialect;
use mirno_policy::quoted_name;
use std::collections::BTreeSet;

pub(super) struct NewValue {
    /// Where the column stands in the result.
    pub column: usize,
    pub sql: String,
}

pub(super) struct EditedRow {
    /// The values of the key, in its order.
    pub key: Vec<String>,
    pub values: Vec<NewValue>,
}

impl EditedRow {
    fn value(&self, column: usize) -> Option<&str> {
        let mut values = self.values.iter();
        values
            .find(|value| value.column == column)
            .map(|value| value.sql.as_str())
    }

    /// `"a" = 1 AND "b" = 2`
    fn condition(&self, key: &[String]) -> String {
        let parts: Vec<String> = key
            .iter()
            .zip(&self.key)
            .map(|(name, value)| format!("{name} = {value}"))
            .collect();
        parts.join(" AND ")
    }
}

/// Where the columns that get a new value stand in the result.
pub(super) fn edited_columns(rows: &[EditedRow]) -> BTreeSet<usize> {
    rows.iter()
        .flat_map(|row| row.values.iter().map(|value| value.column))
        .collect()
}

/// The new value of one column in every edited row. A row that gets none keeps its own.
fn assignment(column: &str, at: usize, key: &[String], rows: &[EditedRow]) -> String {
    let distinct: BTreeSet<Option<&str>> = rows.iter().map(|row| row.value(at)).collect();
    if let [Some(same)] = distinct.iter().copied().collect::<Vec<_>>().as_slice() {
        return format!("{column} = {same}");
    }
    let cases: String = rows
        .iter()
        .filter_map(|row| Some((row, row.value(at)?)))
        .map(|(row, value)| format!("\n      WHEN {} THEN {value}", row.condition(key)))
        .collect();
    format!("{column} = CASE{cases}\n      ELSE {column}\n    END")
}

pub(super) fn update(
    dialect: Dialect,
    default_schema: &str,
    source: &Source,
    rows: &[EditedRow],
) -> String {
    let name = |text: &str| quoted_name(dialect, text);
    // Without the schema of the connection, a copy also fits a database of another name.
    let table = if source.table.schema == default_schema {
        name(&source.table.name)
    } else {
        format!(
            "{}.{}",
            name(&source.table.schema),
            name(&source.table.name)
        )
    };
    let key: Vec<String> = source
        .key
        .iter()
        .map(|&at| name(&source.columns[at].name))
        .collect();
    let assignments: Vec<String> = edited_columns(rows)
        .into_iter()
        .map(|at| assignment(&name(&source.columns[at].name), at, &key, rows))
        .collect();
    let condition = match (key.as_slice(), rows) {
        (_, [only]) => only.condition(&key),
        ([column], many) => {
            let values: Vec<&str> = many.iter().map(|row| row.key[0].as_str()).collect();
            format!("{column} IN ({})", values.join(", "))
        }
        (_, many) => {
            let each: Vec<String> = many
                .iter()
                .map(|row| format!("({})", row.condition(&key)))
                .collect();
            each.join("\n   OR ")
        }
    };
    format!(
        "UPDATE {table}\nSET {}\nWHERE {condition}",
        assignments.join(",\n    ")
    )
}
