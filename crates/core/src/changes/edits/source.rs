//! The table behind a result: where each column of the result stands in it, and its key.

use crate::util::plain_name;
use mirno_contracts::{
    CatalogColumn, CatalogTable, ColumnType, NewRowColumn, ResultColumn, TableRef,
};
use mirno_policy::{RowOrigin, ShownColumn};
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

/// A column of the result, with its place in the table when it shows a column of it.
pub(super) struct Place<'a> {
    shown: &'a ResultColumn,
    at: Option<usize>,
}

/// Matches the columns of the result with those of the table. `None` when the definition that is
/// known does not fit the result, so that nothing about it is certain.
pub(super) fn places<'a>(
    origin: &RowOrigin,
    table: &CatalogTable,
    shown: &'a [ResultColumn],
    same_name: impl Fn(&str, &str) -> bool,
) -> Option<Vec<Place<'a>>> {
    let mut ats: Vec<Option<usize>> = Vec::with_capacity(shown.len());
    for column in &origin.columns {
        match column {
            ShownColumn::Computed => ats.push(None),
            ShownColumn::Named(name) => ats.push(
                table
                    .columns
                    .iter()
                    .position(|column| same_name(&column.name, name)),
            ),
            ShownColumn::Every => {
                for (at, column) in table.columns.iter().enumerate() {
                    // The result says itself which columns it holds. They have to be these.
                    if shown.get(ats.len())?.name != column.name {
                        return None;
                    }
                    ats.push(Some(at));
                }
            }
        }
    }
    (ats.len() == shown.len()).then(|| {
        shown
            .iter()
            .zip(ats)
            .map(|(shown, at)| Place { shown, at })
            .collect()
    })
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
    pub fn new(table: &CatalogTable, places: &[Place<'_>]) -> Result<Self, String> {
        let mut key: Vec<(u32, usize)> = table
            .columns
            .iter()
            .enumerate()
            .filter_map(|(at, column)| Some((column.primary_key_position?, at)))
            .collect();
        key.sort_unstable();
        let name = plain_name(&table.name);
        if key.is_empty() {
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
        let find = |at: usize| places.iter().position(|place| place.at == Some(at));
        if key.iter().any(|&(_, at)| table.columns[at].restricted) {
            return Err(format!(
                "The primary key of {name} is restricted, so Mirno cannot tell its rows apart."
            ));
        }
        let missing: Vec<String> = key
            .iter()
            .filter(|(_, at)| find(*at).is_none())
            .map(|(_, at)| plain_name(&table.columns[*at].name))
            .collect();
        if !missing.is_empty() {
            return Err(format!(
                "Add {} to the query to edit its rows. The primary key of {name} says which row is which.",
                missing.join(" and ")
            ));
        }
        let mut seen = HashSet::new();
        let columns = places
            .iter()
            .map(|place| {
                let column = place.at.map(|at| &table.columns[at]);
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
                    Some(_) if place.shown.column_type == ColumnType::Bytes => {
                        Some("Binary values cannot be edited here.")
                    }
                    Some(_) if !seen.insert(place.at) => {
                        Some("The result shows this column twice. Edit the first one.")
                    }
                    Some(_) => None,
                };
                Placed {
                    name: column
                        .map_or(&place.shown.name, |column| &column.name)
                        .clone(),
                    nullable: column.is_some_and(|column| column.nullable),
                    choices: match column {
                        Some(column) if read_only.is_none() => {
                            choices(place.shown.column_type, column)
                        }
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
            key: key.iter().filter_map(|(_, at)| find(*at)).collect(),
        })
    }
}
