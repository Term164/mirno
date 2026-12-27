//! Whether a table can take part in a change, and what it looks like.

use super::super::{
    catalog::{self, SCHEMA},
    value::column_type,
};
use super::quoted;
use crate::{
    ChangeSet,
    change::{
        common::Unfit,
        hex,
        table::{Looked, Referrer, Table},
    },
    messages::change as say,
};
use mirno_contracts::{ChangeAction, ColumnType, TableRef};
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};
use std::borrow::Cow;

fn unfit<T>(reason: impl Into<String>) -> rusqlite::Result<Result<T, Unfit>> {
    Ok(Err(Unfit(reason.into())))
}

/// What a column does to a value that is written into it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Affinity {
    Integer,
    Text,
    Blob,
    Real,
    Numeric,
}

impl Affinity {
    /// The rules of SQLite, in its order.
    fn of(declared: &str, strict: bool) -> Self {
        let upper = declared.to_ascii_uppercase();
        let has = |part: &str| upper.contains(part);
        if strict && upper == "ANY" {
            Self::Blob
        } else if has("INT") {
            Self::Integer
        } else if has("CHAR") || has("CLOB") || has("TEXT") {
            Self::Text
        } else if has("BLOB") || upper.is_empty() {
            Self::Blob
        } else if has("REAL") || has("FLOA") || has("DOUB") {
            Self::Real
        } else {
            Self::Numeric
        }
    }

    /// A declared type that has this affinity.
    pub(super) const fn declared(self) -> &'static str {
        match self {
            Self::Integer => "INTEGER",
            Self::Text => "TEXT",
            Self::Blob => "BLOB",
            Self::Real => "REAL",
            Self::Numeric => "NUMERIC",
        }
    }
}

struct Column {
    name: String,
    affinity: Affinity,
    boolean: bool,
    not_null: bool,
    /// Whether a new row that leaves it out gets something else than NULL.
    has_default: bool,
}

/// An ordinary table with a primary key and nothing that changes data on its own.
pub(super) struct Shape {
    pub table: TableRef,
    columns: Vec<Column>,
    /// Positions in `columns`, in the order of the key.
    keys: Vec<usize>,
    /// The key column that is another name for the number of a row, and holds nothing else.
    numbered: Option<usize>,
    /// Stands for the text the table was created with.
    pub definition: String,
}

/// The columns of a new row.
pub(super) struct Adding {
    /// Those with a value in the statement, in its order.
    pub given: Chosen,
    /// Those the database fills in, by name.
    pub filled_in: Vec<String>,
}

/// Some columns of a table by position.
pub(super) struct Chosen(Vec<usize>);

impl Shape {
    /// Reads the table as it is now. Call in internal mode.
    pub(super) fn load(
        db: &Connection,
        wanted: &TableRef,
    ) -> rusqlite::Result<Result<Self, Unfit>> {
        if !(wanted.schema.is_empty() || wanted.schema.eq_ignore_ascii_case(SCHEMA)) {
            return unfit("Only tables of the main database file can be changed.");
        }
        let found: Option<(String, String, bool)> = db
            .query_row(
                "SELECT name, type, strict FROM pragma_table_list \
                 WHERE schema = 'main' AND name = ?1 COLLATE NOCASE",
                params![wanted.name],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        let Some((name, kind, strict)) = found else {
            return unfit(say::NOT_FOUND);
        };
        if name.to_ascii_lowercase().starts_with("sqlite_") {
            return unfit(say::system_table("SQLite"));
        }
        match kind.as_str() {
            "table" => {}
            "view" => return unfit(say::is_a_view(&name)),
            _ => {
                return unfit(format!(
                    "{name} is a virtual table. What a change of it does cannot be checked."
                ));
            }
        }
        let triggers: i64 = db.query_row(
            "SELECT count(*) FROM sqlite_schema WHERE type = 'trigger' AND tbl_name = ?1 COLLATE NOCASE",
            params![name],
            |row| row.get(0),
        )?;
        if triggers > 0 {
            return unfit(say::has_trigger(&name));
        }
        let mut columns = Vec::new();
        let mut keys: Vec<(i64, usize)> = Vec::new();
        let mut statement = db.prepare(
            "SELECT name, type, pk, hidden, \"notnull\", dflt_value IS NOT NULL \
                 FROM pragma_table_xinfo(?1) ORDER BY cid",
        )?;
        let mut rows = statement.query(params![name])?;
        while let Some(row) = rows.next()? {
            let (column, declared): (String, String) = (row.get(0)?, row.get(1)?);
            let (key, hidden): (i64, i64) = (row.get(2)?, row.get(3)?);
            if hidden != 0 {
                return unfit(say::has_generated_column(&name));
            }
            if key > 0 {
                keys.push((key, columns.len()));
            }
            columns.push(Column {
                name: column,
                affinity: Affinity::of(&declared, strict),
                boolean: column_type(Some(&declared)) == ColumnType::Bool,
                not_null: row.get(4)?,
                has_default: row.get(5)?,
            });
        }
        let numbered = catalog::numbered_key(db, &name)?;
        if keys.is_empty() {
            return unfit(say::no_key(&name));
        }
        keys.sort_unstable();
        let text: String = db.query_row(
            "SELECT sql FROM sqlite_schema WHERE type = 'table' AND name = ?1",
            params![name],
            |row| row.get(0),
        )?;
        Ok(Ok(Self {
            definition: hex(&Sha256::digest(text.as_bytes())),
            table: TableRef {
                schema: SCHEMA.to_owned(),
                name,
            },
            numbered: numbered.and_then(|key| columns.iter().position(|column| column.name == key)),
            columns,
            keys: keys.into_iter().map(|(_, position)| position).collect(),
        }))
    }

    fn position(&self, name: &str) -> Option<usize> {
        self.columns
            .iter()
            .position(|column| column.name.eq_ignore_ascii_case(name))
    }

    /// Every column besides the key, in the order of the table.
    pub(super) fn rest(&self) -> Chosen {
        Chosen(
            (0..self.columns.len())
                .filter(|position| !self.keys.contains(position))
                .collect(),
        )
    }

    /// Finds the columns of new rows that have values for the columns `names`.
    pub(super) fn adding(&self, names: &[String]) -> Result<Adding, Unfit> {
        let given = names
            .iter()
            .map(|name| self.position(name))
            .collect::<Option<Vec<usize>>>()
            .ok_or_else(|| Unfit(say::NO_SUCH_COLUMN.to_owned()))?;
        let mut filled_in = Vec::new();
        for (position, column) in self.columns.iter().enumerate() {
            if given.contains(&position) {
                continue;
            }
            if column.has_default || self.numbered == Some(position) {
                filled_in.push(column.name.clone());
            } else if column.not_null || self.keys.contains(&position) {
                return Err(Unfit(say::needs_value(&column.name)));
            }
        }
        Ok(Adding {
            given: Chosen(given),
            filled_in,
        })
    }

    /// Whether a new row leaves one of the `chosen` columns empty where the table does not allow it.
    pub(super) fn missing(&self, chosen: &Chosen, is_null: impl Fn(usize) -> bool) -> bool {
        chosen
            .0
            .iter()
            .enumerate()
            .any(|(at, &position)| self.columns[position].not_null && is_null(at))
    }

    /// Whether the key holds only whole numbers, whatever is written into it.
    pub(super) fn is_numbered(&self) -> bool {
        self.numbered.is_some()
    }

    /// The changed columns of a kept set, when the table still has them as it needs.
    pub(super) fn columns_of(
        &self,
        db: &Connection,
        set: &ChangeSet,
    ) -> rusqlite::Result<Option<Chosen>> {
        if set.action == ChangeAction::Update {
            return Ok(self.changeable(db, &set.changed_columns)?.ok());
        }
        let rest = self.rest();
        Ok((self.chosen_names(&rest) == set.changed_columns).then_some(rest))
    }

    /// Every foreign key to this table.
    pub(super) fn referrers(&self, db: &Connection) -> rusqlite::Result<Vec<Referrer>> {
        let mut statement = db.prepare(
            "SELECT t.name, f.id, f.\"from\", f.\"to\" \
             FROM pragma_table_list AS t, pragma_foreign_key_list(t.name) AS f \
             WHERE t.schema = 'main' AND t.type = 'table' AND f.\"table\" = ?1 COLLATE NOCASE \
             ORDER BY t.name, f.id, f.seq",
        )?;
        let mut rows = statement.query(params![self.table.name])?;
        // One entry for each key, with the pairs of columns that belong together.
        type Pairs = Vec<(String, Option<String>)>;
        let mut keys: Vec<((String, i64), Pairs)> = Vec::new();
        while let Some(row) = rows.next()? {
            let key: (String, i64) = (row.get(0)?, row.get(1)?);
            let pair = (row.get(2)?, row.get(3)?);
            match keys.last_mut() {
                Some((last, pairs)) if *last == key => pairs.push(pair),
                _ => keys.push((key, vec![pair])),
            }
        }
        Ok(keys
            .into_iter()
            .map(|((table, _), pairs)| self.referrer(table, &pairs))
            .collect())
    }

    /// `pairs` are the columns there and here. Without one here the key is meant.
    fn referrer(&self, table: String, pairs: &[(String, Option<String>)]) -> Referrer {
        let own = table.eq_ignore_ascii_case(&self.table.name);
        let keys = self.key_names();
        let mut conditions: Vec<String> = keys
            .iter()
            .enumerate()
            .map(|(at, key)| format!("p.{} = ?{}", quoted(key), at + 1))
            .collect();
        for (at, (there, here)) in pairs.iter().enumerate() {
            let here = here.as_ref().or(keys.get(at)).unwrap_or(there);
            conditions.push(format!("p.{} = c.{}", quoted(here), quoted(there)));
        }
        if own {
            // A row that refers to itself goes with itself.
            let same: Vec<String> = keys
                .iter()
                .map(|key| format!("p.{0} IS c.{0}", quoted(key)))
                .collect();
            conditions.push(format!("NOT ({})", same.join(" AND ")));
        }
        Referrer {
            sql: format!(
                "SELECT EXISTS (SELECT 1 FROM {} AS p, {}.{} AS c WHERE {})",
                self.quoted_table(),
                quoted(SCHEMA),
                quoted(&table),
                conditions.join(" AND ")
            ),
            table,
            own,
        }
    }

    /// Every table that foreign keys lead to from this one, over any number of steps. The engine
    /// reads the statement of a delete together with what it would do to their rows.
    pub(super) fn reached(&self, db: &Connection) -> rusqlite::Result<Vec<String>> {
        db.prepare(
            "WITH RECURSIVE reached(name) AS (SELECT ?1 UNION \
               SELECT t.name FROM reached AS r, pragma_table_list AS t, \
                 pragma_foreign_key_list(t.name) AS f \
               WHERE t.schema = 'main' AND t.type = 'table' \
                 AND f.\"table\" = r.name COLLATE NOCASE) \
             SELECT name FROM reached",
        )?
        .query_map(params![self.table.name], |row| row.get(0))?
        .collect()
    }

    /// Finds the columns a change sets, and refuses those that identify rows here or elsewhere.
    pub(super) fn changeable(
        &self,
        db: &Connection,
        names: &[String],
    ) -> rusqlite::Result<Result<Chosen, Unfit>> {
        let mut chosen = Vec::with_capacity(names.len());
        for name in names {
            let Some(position) = self.position(name) else {
                return unfit(say::NO_SUCH_COLUMN);
            };
            let column = &self.columns[position].name;
            if self.keys.contains(&position) {
                return unfit(say::part_of_key(column));
            }
            if let Some(other) = self.referenced_by(db, column)? {
                return unfit(say::referred_to(&other, column));
            }
            chosen.push(position);
        }
        Ok(Ok(Chosen(chosen)))
    }

    /// A table with a foreign key to this column.
    fn referenced_by(&self, db: &Connection, column: &str) -> rusqlite::Result<Option<String>> {
        db.query_row(
            "SELECT t.name FROM pragma_table_list AS t, pragma_foreign_key_list(t.name) AS f \
             WHERE t.schema = 'main' AND t.type = 'table' \
               AND f.\"table\" = ?1 COLLATE NOCASE AND f.\"to\" = ?2 COLLATE NOCASE \
             LIMIT 1",
            params![self.table.name, column],
            |row| row.get(0),
        )
        .optional()
    }

    fn quoted_table(&self) -> String {
        format!(
            "{}.{}",
            quoted(&self.table.schema),
            quoted(&self.table.name)
        )
    }

    /// In the order of the table, as rows are read.
    pub(super) fn all_names(&self) -> Vec<String> {
        self.columns
            .iter()
            .map(|column| column.name.clone())
            .collect()
    }

    fn names(&self, positions: &[usize]) -> Vec<String> {
        positions
            .iter()
            .map(|&position| self.columns[position].name.clone())
            .collect()
    }

    pub(super) fn affinities(&self, chosen: &Chosen) -> Vec<Affinity> {
        chosen
            .0
            .iter()
            .map(|&position| self.columns[position].affinity)
            .collect()
    }

    /// Reads one whole row by its key.
    pub(super) fn select_row(&self) -> String {
        let columns: Vec<String> = self.columns.iter().map(|c| quoted(&c.name)).collect();
        format!(
            "SELECT {} FROM {} WHERE {}",
            columns.join(", "),
            self.quoted_table(),
            self.key_condition(1)
        )
    }

    fn key_condition(&self, first: usize) -> String {
        let parts: Vec<String> = self
            .keys
            .iter()
            .enumerate()
            .map(|(at, &position)| {
                format!("{} = ?{}", quoted(&self.columns[position].name), first + at)
            })
            .collect();
        parts.join(" AND ")
    }

    /// What a review of this table looks at. Its digests stand for every column.
    pub(super) fn looked(&self) -> Looked {
        Looked {
            definition: self.definition.clone(),
            compared: Vec::new(),
        }
    }
}

impl Table for Shape {
    type Chosen = Chosen;

    fn name(&self) -> &TableRef {
        &self.table
    }

    fn key_names(&self) -> Vec<String> {
        self.names(&self.keys)
    }

    fn chosen_names(&self, chosen: &Chosen) -> Vec<String> {
        self.names(&chosen.0)
    }

    fn booleans(&self) -> Vec<String> {
        self.columns
            .iter()
            .filter(|column| column.boolean)
            .map(|column| column.name.clone())
            .collect()
    }

    fn update_row(&self, chosen: &Chosen) -> String {
        let values: Vec<String> = chosen
            .0
            .iter()
            .enumerate()
            .map(|(at, &position)| {
                format!("{} = ?{}", quoted(&self.columns[position].name), at + 1)
            })
            .collect();
        // Named, because a table can say itself that a row that takes a unique value deletes the row
        // that has it. SQLite would not count that one.
        format!(
            "{GUARDED_UPDATE}{} SET {} WHERE {}",
            self.quoted_table(),
            values.join(", "),
            self.key_condition(chosen.0.len() + 1)
        )
    }

    /// When one of the key is filled in, the row answers with its key.
    fn insert_row(&self, filled_in: &[String]) -> String {
        let names: Vec<String> = [self.key_names(), self.chosen_names(&self.rest())]
            .concat()
            .into_iter()
            .filter(|name| !filled_in.contains(name))
            .map(|name| quoted(&name))
            .collect();
        let holes: Vec<String> = (1..=names.len()).map(|at| format!("?{at}")).collect();
        // Named for the same reason as in an update.
        let mut sql = format!(
            "INSERT OR ABORT INTO {} ({}) VALUES ({})",
            self.quoted_table(),
            names.join(", "),
            holes.join(", ")
        );
        let keys = self.key_names();
        if keys.iter().any(|key| filled_in.contains(key)) {
            let keys: Vec<String> = keys.iter().map(|key| quoted(key)).collect();
            sql.push_str(&format!(" RETURNING {}", keys.join(", ")));
        }
        sql
    }

    fn delete_row(&self) -> String {
        format!(
            "DELETE FROM {} WHERE {}",
            self.quoted_table(),
            self.key_condition(1)
        )
    }
}

const GUARDED_UPDATE: &str = "UPDATE OR ABORT ";

/// The text of a set as it is built now. Ways back that were kept before updates named their
/// conflict rule are without it.
pub(super) fn guarded(sql: &str) -> Cow<'_, str> {
    match sql.strip_prefix("UPDATE \"") {
        Some(rest) => Cow::Owned(format!("{GUARDED_UPDATE}\"{rest}")),
        None => Cow::Borrowed(sql),
    }
}

impl Chosen {
    pub(super) fn positions(&self) -> &[usize] {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn affinity_follows_the_declared_type() {
        for (declared, expected) in [
            ("INTEGER", Affinity::Integer),
            ("BIGINT UNSIGNED", Affinity::Integer),
            ("CHARINT", Affinity::Integer),
            ("VARCHAR(20)", Affinity::Text),
            ("DECIMAL TEXT(38,18)", Affinity::Text),
            ("BLOB", Affinity::Blob),
            ("", Affinity::Blob),
            ("DOUBLE PRECISION", Affinity::Real),
            ("BOOLEAN", Affinity::Numeric),
            ("TIMESTAMPTZ", Affinity::Numeric),
            ("ANY", Affinity::Numeric),
        ] {
            assert_eq!(Affinity::of(declared, false), expected, "{declared}");
            assert_eq!(
                Affinity::of(expected.declared(), false),
                expected,
                "{expected:?}"
            );
        }
        assert_eq!(Affinity::of("ANY", true), Affinity::Blob);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "tests fail by panicking")]
mod load_tests {
    use super::*;

    /// The statement and the definition are kept with the way back of a change, so they are fixed.
    #[test]
    fn the_statement_and_the_definition_of_a_change_keep_their_bytes() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE \"us\"\"ers\" (id INTEGER PRIMARY KEY, name TEXT, note TEXT)",
        )
        .unwrap();
        let wanted = TableRef {
            schema: String::new(),
            name: "us\"ers".to_owned(),
        };
        let shape = Shape::load(&db, &wanted).unwrap().unwrap();
        assert_eq!(
            shape.definition,
            "3f6b0dec687d8ab742ef4b6687f0c182121707fe7b89c2ca9b8e0a3815fc59b7"
        );
        let names: Vec<String> = ["note", "name"].map(str::to_owned).into();
        let chosen = shape.changeable(&db, &names).unwrap().unwrap();
        assert_eq!(
            shape.update_row(&chosen),
            r#"UPDATE OR ABORT "main"."us""ers" SET "note" = ?1, "name" = ?2 WHERE "id" = ?3"#
        );
    }
}
