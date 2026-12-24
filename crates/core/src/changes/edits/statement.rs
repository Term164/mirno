//! One statement for everything a person edited, added or deleted by hand. A person can read it,
//! copy it and run it elsewhere.

use super::source::Source;
use mirno_contracts::Dialect;
use mirno_policy::quoted_name;
use std::collections::BTreeSet;

pub(super) struct Spelled {
    /// Where the column stands in the result.
    pub column: usize,
    pub sql: String,
}

pub(super) struct EditedRow {
    /// The values of the key, in its order.
    pub key: Vec<String>,
    pub values: Vec<Spelled>,
}

impl EditedRow {
    fn value(&self, column: usize) -> Option<&str> {
        let mut values = self.values.iter();
        values
            .find(|value| value.column == column)
            .map(|value| value.sql.as_str())
    }
}

/// `"a" = 1 AND "b" = 2`
fn is_row(names: &[String], key: &[String]) -> String {
    let parts: Vec<String> = names
        .iter()
        .zip(key)
        .map(|(name, value)| format!("{name} = {value}"))
        .collect();
    parts.join(" AND ")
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
        .map(|(row, value)| format!("\n      WHEN {} THEN {value}", is_row(key, &row.key)))
        .collect();
    format!("{column} = CASE{cases}\n      ELSE {column}\n    END")
}

/// The table behind a result, as statements for it name things.
pub(super) struct Writing<'a> {
    pub dialect: Dialect,
    pub default_schema: &'a str,
    pub source: &'a Source,
}

impl Writing<'_> {
    fn name(&self, text: &str) -> String {
        quoted_name(self.dialect, text)
    }

    /// Without the schema of the connection, so a copy also fits a database of another name.
    fn table(&self) -> String {
        let table = &self.source.table;
        if table.schema == self.default_schema {
            self.name(&table.name)
        } else {
            format!("{}.{}", self.name(&table.schema), self.name(&table.name))
        }
    }

    fn key(&self) -> Vec<String> {
        self.source
            .key
            .iter()
            .map(|&at| self.name(&self.source.columns[at].name))
            .collect()
    }

    /// Exactly the rows with these keys.
    fn condition(&self, keys: &[&[String]]) -> String {
        let names = self.key();
        match (names.as_slice(), keys) {
            (_, [only]) => is_row(&names, only),
            ([column], many) => {
                let values: Vec<&str> = many.iter().map(|key| key[0].as_str()).collect();
                format!("{column} IN ({})", values.join(", "))
            }
            (_, many) => {
                let each: Vec<String> = many
                    .iter()
                    .map(|key| format!("({})", is_row(&names, key)))
                    .collect();
                each.join("\n   OR ")
            }
        }
    }

    pub(super) fn update(&self, rows: &[EditedRow]) -> String {
        let key = self.key();
        let assignments: Vec<String> = edited_columns(rows)
            .into_iter()
            .map(|at| assignment(&self.name(&self.source.columns[at].name), at, &key, rows))
            .collect();
        let keys: Vec<&[String]> = rows.iter().map(|row| row.key.as_slice()).collect();
        format!(
            "UPDATE {}\nSET {}\nWHERE {}",
            self.table(),
            assignments.join(",\n    "),
            self.condition(&keys)
        )
    }

    pub(super) fn delete(&self, keys: &[Vec<String>]) -> String {
        let keys: Vec<&[String]> = keys.iter().map(Vec::as_slice).collect();
        format!(
            "DELETE FROM {}\nWHERE {}",
            self.table(),
            self.condition(&keys)
        )
    }

    /// `values` are the names of columns and what each gets, as SQL.
    pub(super) fn insert(&self, values: &[(String, String)]) -> String {
        let columns: Vec<String> = values.iter().map(|(name, _)| self.name(name)).collect();
        let values: Vec<&str> = values.iter().map(|(_, value)| value.as_str()).collect();
        format!(
            "INSERT INTO {} ({})\nVALUES ({})",
            self.table(),
            columns.join(", "),
            values.join(", ")
        )
    }
}
