//! Whether a table can take part in a change, and what it looks like.

use super::column::{COLUMNS_SQL, Column};
use crate::{
    change::server::{Definition, Unfit},
    messages::{change as say, label},
    mysql::{
        account::quote,
        errors::is_refused_right,
        names::{Names, is_system_schema, same_column},
        rows::{ask, text},
    },
};
use mirno_contracts::TableRef;
use mysql_async::{Conn, Error};

type Fit<T> = Result<Result<T, Unfit>, Error>;

fn unfit<T>(reason: impl Into<String>) -> Fit<T> {
    Ok(Err(Unfit(reason.into())))
}

/// The one storage engine that undoes what was not committed and locks single rows.
const ENGINE: &str = "InnoDB";

const TABLE_SQL: &str = "SELECT TABLE_NAME, TABLE_TYPE, ENGINE FROM information_schema.TABLES \
     WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ?";
/// Also names a key column that the account may not see.
const KEY_SQL: &str = "SELECT COLUMN_NAME FROM information_schema.STATISTICS \
     WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? AND INDEX_NAME = 'PRIMARY' ORDER BY SEQ_IN_INDEX";
/// Every column that a foreign key of or to this database refers to, with both tables.
const REFERENCES_SQL: &str = "SELECT TABLE_SCHEMA, TABLE_NAME, REFERENCED_TABLE_SCHEMA, \
     REFERENCED_TABLE_NAME, REFERENCED_COLUMN_NAME FROM information_schema.KEY_COLUMN_USAGE \
     WHERE REFERENCED_TABLE_NAME IS NOT NULL AND (TABLE_SCHEMA = ? OR REFERENCED_TABLE_SCHEMA = ?)";

/// Whether the account may read all of a table, now and after a column is added. The server answers
/// this question only when the account has a right on the table as a whole, and the column list then
/// names every column with what may be done to it. A right on each column by name is not enough.
async fn is_whole(conn: &mut Conn, table: &TableRef, columns: &[Column]) -> Result<bool, Error> {
    let question = format!("SHOW CREATE TABLE {}", quoted(table));
    match ask(conn, &question, ()).await {
        Ok(_) => Ok(columns.iter().all(|column| column.readable)),
        Err(error) if is_refused_right(&error) => Ok(false),
        Err(error) => Err(error),
    }
}

fn quoted(table: &TableRef) -> String {
    format!("{}.{}", quote(&table.schema), quote(&table.name))
}

/// A foreign key that the account can see, by one of its columns.
struct Reference {
    from: TableRef,
    to: TableRef,
    column: String,
}

/// An ordinary table with a primary key and, as far as the account can see, nothing that changes
/// data on its own.
pub(in crate::mysql) struct Shape {
    pub table: TableRef,
    names: Names,
    columns: Vec<Column>,
    whole: bool,
    /// Positions in `columns`, in the order of the key.
    keys: Vec<usize>,
    references: Vec<Reference>,
}

/// Some columns of a table by position.
#[derive(Clone)]
pub(in crate::mysql) struct Chosen(Vec<usize>);

impl Shape {
    /// Reads the table as it is now. `database` is the connection's, and no other one is changed.
    pub(in crate::mysql) async fn load(
        conn: &mut Conn,
        wanted: &TableRef,
        database: &str,
        names: Names,
    ) -> Fit<Self> {
        if is_system_schema(&wanted.schema) {
            return unfit("Tables that belong to the server itself cannot be changed here.");
        }
        if !wanted.schema.is_empty() && !names.same(&wanted.schema, database) {
            return unfit("Only tables in the database of this connection can be changed.");
        }
        let place = || (database.to_owned(), wanted.name.clone());
        let found = ask(conn, TABLE_SQL, place()).await?;
        let Some(relation) = found.first() else {
            return unfit("The table was not found in this database.");
        };
        let table = TableRef {
            schema: database.to_owned(),
            name: text(relation, 0),
        };
        let shown = label(&table.name);
        if text(relation, 1) != "BASE TABLE" {
            return unfit(format!("{shown} is a view. Change the table behind it."));
        }
        if !text(relation, 2).eq_ignore_ascii_case(ENGINE) {
            return unfit(format!(
                "{shown} is not kept by InnoDB. A change there could not be undone."
            ));
        }
        let columns: Vec<Column> = ask(conn, COLUMNS_SQL, place())
            .await?
            .iter()
            .map(Column::read)
            .collect();
        if columns.iter().any(|column| column.generated) {
            return unfit(format!(
                "{shown} has a generated column, which would change along with the others."
            ));
        }
        let key = ask(conn, KEY_SQL, place()).await?;
        if key.is_empty() {
            return unfit(say::no_key(&shown));
        }
        let mut keys = Vec::with_capacity(key.len());
        for row in &key {
            let name = text(row, 0);
            match position(&columns, &name) {
                Some(at) if !columns[at].readable => {
                    return unfit(say::hidden_from_reader(&label(&name)));
                }
                None => return unfit(say::hidden_from_reader(&label(&name))),
                Some(at) if columns[at].can_be_key() => keys.push(at),
                Some(_) => {
                    return unfit(format!(
                        "The primary key of {shown} has a type that does not name a row for certain."
                    ));
                }
            }
        }
        let whole = is_whole(conn, &table, &columns).await?;
        let references = ask(
            conn,
            REFERENCES_SQL,
            (database.to_owned(), database.to_owned()),
        )
        .await?
        .iter()
        .map(|row| {
            let table = |at| TableRef {
                schema: text(row, at),
                name: text(row, at + 1),
            };
            Reference {
                from: table(0),
                to: table(2),
                column: text(row, 4),
            }
        })
        .collect();
        Ok(Ok(Self {
            table,
            names,
            columns,
            whole,
            keys,
            references,
        }))
    }

    pub(in crate::mysql) fn has_column(&self, name: &str) -> bool {
        position(&self.columns, name).is_some()
    }

    /// Refuses a table that the account sees only a part of. MySQL tells nobody about a trigger, and
    /// one that sets a column of the same row takes no lock and is not counted. It is only found by
    /// reading every column back. `account` says whose rights they are.
    pub(in crate::mysql) fn seen_whole(self, account: &str) -> Result<Self, Unfit> {
        if self.whole {
            return Ok(self);
        }
        Err(Unfit(format!(
            "On MySQL a trigger can change a column without a trace, and {account} may not read all of {}. So a change there cannot be checked.",
            label(&self.table.name)
        )))
    }

    fn same_table(&self, one: &TableRef, other: &TableRef) -> bool {
        self.names.same(&one.schema, &other.schema) && self.names.same(&one.name, &other.name)
    }

    /// Finds the columns a change sets, and refuses those that identify rows here or elsewhere.
    pub(in crate::mysql) fn changeable(&self, names: &[String]) -> Result<Chosen, Unfit> {
        let mut chosen = Vec::with_capacity(names.len());
        for name in names {
            let Some(at) = position(&self.columns, name) else {
                return Err(Unfit(
                    "The change sets a column that the table does not have, or that the account that reads may not see."
                        .to_owned(),
                ));
            };
            let column = &self.columns[at];
            let shown = label(&column.name);
            if self.keys.contains(&at) {
                return Err(Unfit(say::part_of_key(&shown)));
            }
            if !column.readable {
                return Err(Unfit(say::hidden_from_reader(&shown)));
            }
            if !column.is_covered() {
                return Err(Unfit(say::not_shown_in_full(&shown)));
            }
            let referring = self.references.iter().find(|reference| {
                self.same_table(&reference.to, &self.table)
                    && same_column(&reference.column, &column.name)
            });
            if let Some(reference) = referring {
                return Err(Unfit(say::referred_to(
                    &label(&reference.from.name),
                    &shown,
                )));
            }
            chosen.push(at);
        }
        Ok(Chosen(chosen))
    }

    /// The columns that the server would set on its own when `chosen` change.
    pub(in crate::mysql) fn stamped(&self, chosen: &Chosen) -> Vec<String> {
        self.columns
            .iter()
            .enumerate()
            .filter(|(at, column)| column.stamped && !chosen.0.contains(at))
            .map(|(_, column)| column.name.clone())
            .collect()
    }

    /// Whether `other` is reached from this table by foreign keys that the account can see. The
    /// server holds such tables for writing along with this one.
    pub(super) fn is_related(&self, other: &TableRef) -> bool {
        let mut reached = vec![&self.table];
        let mut at = 0;
        while let Some(&table) = reached.get(at) {
            for reference in &self.references {
                let known = reached
                    .iter()
                    .any(|known| self.same_table(known, &reference.from));
                if !known && self.same_table(&reference.to, table) {
                    reached.push(&reference.from);
                }
            }
            at += 1;
        }
        reached.iter().any(|table| self.same_table(table, other))
    }

    /// Stands for the table and the `compared` columns, which have to be all it has. `None` when
    /// they are not.
    pub(in crate::mysql) fn definition(&self, compared: &[String]) -> Option<String> {
        if compared.len() != self.columns.len() {
            return None;
        }
        let mut definition = Definition::new(b"mysql");
        definition.add(&self.names.canonical(&self.table.schema));
        definition.add(&self.names.canonical(&self.table.name));
        for &key in &self.keys {
            definition.add(&self.columns[key].name);
        }
        for name in compared {
            let column = self
                .columns
                .iter()
                .find(|column| column.name == *name && column.readable)?;
            definition.add(&column.name);
            for part in &column.described {
                definition.add(part);
            }
        }
        Some(definition.finish())
    }

    /// The columns that digests stand for: every one the account may read.
    pub(in crate::mysql) fn readable_names(&self) -> Vec<String> {
        self.columns
            .iter()
            .filter(|column| column.readable)
            .map(|column| column.name.clone())
            .collect()
    }

    pub(in crate::mysql) fn key_names(&self) -> Vec<String> {
        self.keys().map(|column| column.name.clone()).collect()
    }

    pub(in crate::mysql) fn chosen_names(&self, chosen: &Chosen) -> Vec<String> {
        self.chosen(chosen)
            .map(|column| column.name.clone())
            .collect()
    }

    pub(super) fn keys(&self) -> impl Iterator<Item = &Column> {
        self.keys.iter().map(|&at| &self.columns[at])
    }

    pub(super) fn chosen(&self, chosen: &Chosen) -> impl Iterator<Item = &Column> {
        chosen.0.iter().map(|&at| &self.columns[at])
    }

    /// Finds the rows of a change and what its new values become in their columns. `values` reads
    /// the key and then the first `asked` new values. The server sets the other chosen columns on
    /// its own, so they get what it would give them.
    ///
    /// A row has the text of each key column, and for each chosen column the text, the mark and
    /// whether the column takes the value whole. The limit is inside, because the server then works
    /// out `values` once and not at each use: a new value such as `RAND()` is another one each time.
    pub(in crate::mysql) fn matched_rows(
        &self,
        chosen: &Chosen,
        asked: usize,
        values: &str,
        rows: u64,
        bytes_max: usize,
    ) -> String {
        let keys: Vec<String> = (0..self.keys.len()).map(|at| format!("k{at}")).collect();
        let news: Vec<String> = (0..asked).map(|at| format!("v{at}")).collect();
        let mut wanted: Vec<String> = keys
            .iter()
            .zip(self.keys())
            .map(|(key, column)| bounded(&column.text_of(&format!("q.{key}")), bytes_max))
            .collect();
        for (at, column) in self.chosen(chosen).enumerate() {
            let value = news
                .get(at)
                .map_or_else(|| column.stamp(), |name| format!("q.{name}"));
            let settled = column.settled(&value);
            wanted.push(bounded(&column.text_of(&settled), bytes_max));
            wanted.push(column.mark_of(&settled));
            wanted.push(column.takes(&value));
        }
        let order: Vec<String> = keys.iter().map(|key| format!("q.{key}")).collect();
        format!(
            "SELECT {} FROM ({values} LIMIT {rows}) AS q({}) ORDER BY {}",
            wanted.join(", "),
            [keys, news].concat().join(", "),
            order.join(", ")
        )
    }

    /// Reads up to `count` rows, each by its key. A row starts with its place in the question.
    /// Then come, for each chosen column, the text and whether it is read back as the same value,
    /// and then a mark for each compared column. The server makes the marks, so the values of
    /// other columns stay there.
    pub(super) fn select_rows(
        &self,
        chosen: &Chosen,
        compared: &[String],
        bytes_max: usize,
        count: usize,
        lock: bool,
    ) -> String {
        let texts = self.chosen(chosen).flat_map(|column| {
            let held = quote(&column.name);
            [
                bounded(&column.text_of(&held), bytes_max),
                column.comes_back(&held),
            ]
        });
        let marks = compared
            .iter()
            .filter_map(|name| self.columns.iter().find(|column| column.name == *name))
            .map(|column| column.mark_of(&quote(&column.name)));
        let wanted = texts.chain(marks).collect::<Vec<_>>().join(", ");
        let source = format!(
            "FROM {} WHERE {}{}",
            quoted(&self.table),
            self.key_condition(),
            if lock { " FOR UPDATE" } else { "" }
        );
        (0..count)
            .map(|at| format!("(SELECT {at}, {wanted} {source})"))
            .collect::<Vec<_>>()
            .join(" UNION ALL ")
    }

    /// Writes the chosen columns of one row, new values first and then the key.
    pub(in crate::mysql) fn update_row(&self, chosen: &Chosen) -> String {
        let values: Vec<String> = self
            .chosen(chosen)
            .map(|column| format!("{} = ?", quote(&column.name)))
            .collect();
        format!(
            "UPDATE {} SET {} WHERE {}",
            quoted(&self.table),
            values.join(", "),
            self.key_condition()
        )
    }

    fn key_condition(&self) -> String {
        let parts: Vec<String> = self
            .keys()
            .map(|column| format!("{} = ?", quote(&column.name)))
            .collect();
        parts.join(" AND ")
    }
}

fn position(columns: &[Column], name: &str) -> Option<usize> {
    columns
        .iter()
        .position(|column| same_column(&column.name, name))
}

/// Cut off after one character more than `bytes_max`. A text of that many bytes or fewer arrives
/// whole, and a longer one is seen to be longer.
fn bounded(text: &str, bytes_max: usize) -> String {
    format!("LEFT({text}, {})", bytes_max.saturating_add(1))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "tests fail by panicking")]
mod tests {
    use super::*;

    fn column(name: &str) -> Column {
        Column::described_as(name, &[&format!("{name} varchar(20)"), "utf8mb4"])
    }

    fn shape() -> Shape {
        Shape {
            table: TableRef {
                schema: "app".to_owned(),
                name: "us`ers".to_owned(),
            },
            names: Names::from_variable(0).unwrap(),
            columns: vec![column("id"), column("name"), column("note")],
            whole: true,
            keys: vec![0],
            references: Vec::new(),
        }
    }

    /// The statement and the definition are kept with the way back of a change, so they are fixed.
    #[test]
    fn the_statement_and_the_definition_of_a_change_keep_their_bytes() {
        let shape = shape();
        assert_eq!(
            shape.update_row(&Chosen(vec![2, 1])),
            "UPDATE `app`.`us``ers` SET `note` = ?, `name` = ? WHERE `id` = ?"
        );
        let compared: Vec<String> = ["id", "name", "note"].map(str::to_owned).into();
        assert_eq!(
            shape.definition(&compared).unwrap(),
            "733a60c2cb4550351df213d522a8bb82c3c78fc9ad3627788563ffa2f86a9f67"
        );
        assert_eq!(shape.definition(&compared[..2]), None);
    }
}
