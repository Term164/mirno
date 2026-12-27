//! What about the rows of a result can be edited, once the table behind it is known.

use crate::{
    rows::{KeyMissing, Origin},
    util::plain_name,
};
use mirno_contracts::{CatalogColumn, ColumnType, NewRowColumn, ResultColumn, TableRef};
use std::collections::HashSet;

/// One column of a result.
pub(super) struct Placed {
    /// As the table spells it. Of a value the query works out, the name in the result.
    pub name: String,
    pub nullable: bool,
    /// Why its cells cannot be edited, if so.
    pub read_only: Option<String>,
    /// The only values it takes besides NULL. Empty when it takes others.
    pub choices: Vec<String>,
}

pub(super) struct Source {
    pub table: TableRef,
    /// In the order of the result.
    pub columns: Vec<Placed>,
    /// Where the result shows the columns of the primary key, in the order of the key.
    pub key: Vec<usize>,
    /// Every column of the table, also those that the result leaves out.
    pub new_row: Vec<NewRowColumn>,
}

/// What a person can pick for a column. A boolean is one in every engine, also where the database
/// keeps it as a number.
fn choices(kind: ColumnType, column: &CatalogColumn) -> Vec<String> {
    if kind == ColumnType::Bool {
        ["true", "false"].map(ToOwned::to_owned).to_vec()
    } else {
        column.choices.clone()
    }
}

impl Source {
    /// # Errors
    /// Says why the rows of the result cannot be told apart.
    pub fn new(origin: &Origin, shown: &[ResultColumn]) -> Result<Self, String> {
        let table = &origin.table;
        let name = plain_name(&table.name);
        let key = origin.key();
        if matches!(key, Err(KeyMissing::None)) {
            return Err(format!(
                "{name} has no primary key, so its rows cannot be told apart."
            ));
        }
        // The review of every engine refuses such a table. Better said before anything is typed.
        if table.columns.iter().any(|column| column.generated) {
            return Err(format!(
                "{name} has a generated column, which would change along with the others."
            ));
        }
        let key = key.map_err(|missing| match missing {
            KeyMissing::None => format!("{name} has no primary key."),
            KeyMissing::Restricted => format!(
                "The primary key of {name} is restricted, so Mirno cannot tell its rows apart."
            ),
            KeyMissing::NotShown(columns) => {
                let columns: Vec<String> = columns.iter().map(|name| plain_name(name)).collect();
                format!(
                    "Add {} to the query to edit its rows. The primary key of {name} says which row is which.",
                    columns.join(" and ")
                )
            }
        })?;
        let mut seen = HashSet::new();
        let columns = shown
            .iter()
            .zip(&origin.places)
            .map(|(shown, at)| {
                let column = at.map(|at| &table.columns[at]);
                let read_only = match column {
                    None => {
                        Some("The query works this value out, so it is not a column of the table.")
                    }
                    Some(column) if column.primary_key_position.is_some() => {
                        Some("This is the key. It says which row this is, so it cannot be changed.")
                    }
                    Some(column) if column.restricted => {
                        Some("This is a restricted column. Mirno does not change it.")
                    }
                    Some(_) if shown.column_type == ColumnType::Bytes => {
                        Some("Binary values cannot be edited here.")
                    }
                    Some(_) if !seen.insert(*at) => {
                        Some("The result shows this column twice. Edit the first one.")
                    }
                    Some(_) => None,
                };
                Placed {
                    name: column.map_or(&shown.name, |column| &column.name).clone(),
                    nullable: column.is_some_and(|column| column.nullable),
                    choices: match column {
                        Some(column) if read_only.is_none() => choices(shown.column_type, column),
                        _ => Vec::new(),
                    },
                    read_only: read_only.map(ToOwned::to_owned),
                }
            })
            .collect();
        Ok(Self {
            table: table.reference(),
            columns,
            new_row: table
                .columns
                .iter()
                .map(|column| NewRowColumn {
                    name: column.name.clone(),
                    column_type: column.column_type,
                    database_type: column.database_type.clone(),
                    nullable: column.nullable && column.primary_key_position.is_none(),
                    has_default: column.has_default,
                    choices: choices(column.column_type, column),
                })
                .collect(),
            key,
        })
    }
}
