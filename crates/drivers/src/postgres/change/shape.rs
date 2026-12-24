//! Whether a table can take part in a change, and what it looks like.

use super::super::{code_paths, error::label, run::quote_ident};
use crate::{
    ChangeSet,
    change::common::{Definition, Unfit},
    messages::change as say,
};
use mirno_contracts::{ChangeAction, ColumnType, TableRef};
use tokio_postgres::{GenericClient, Row};

type Fit<T> = Result<Result<T, Unfit>, tokio_postgres::Error>;

fn unfit<T>(reason: impl Into<String>) -> Fit<T> {
    Ok(Err(Unfit(reason.into())))
}

struct Column {
    name: String,
    attnum: i16,
    /// The declared type with its length or precision, as SQL.
    declared: String,
    /// The type under every domain, without a length or precision, as SQL.
    base: String,
    /// How many characters fit, for a text type with a limit. A cast would cut the rest off.
    chars_max: Option<i32>,
    /// `None` for a type that changes do not cover.
    kind: Option<ColumnType>,
    /// Whether the connected account may read it.
    readable: bool,
    not_null: bool,
    /// Numbered by the server, which takes another number only when it is told so.
    identity: bool,
    /// Whether the server fills it in when a new row leaves it out.
    has_default: bool,
    /// Whether that runs a function of the database's own.
    default_runs_code: bool,
}

/// An ordinary table with a primary key and nothing that changes data on its own.
pub(super) struct Shape {
    pub table: TableRef,
    oid: u32,
    columns: Vec<Column>,
    /// Positions in `columns`, in the order of the key.
    keys: Vec<usize>,
    /// Stands for the columns and rules of the table.
    pub definition: String,
}

/// Some columns of a table by position.
#[derive(Default)]
pub(super) struct Chosen(Vec<usize>);

/// The columns of a new row.
pub(super) struct Adding {
    /// Those with a value in the statement, in its order.
    pub given: Chosen,
    /// Those the server fills in, by name.
    pub filled_in: Vec<String>,
}

/// A foreign key to a table, as a question whether a row of another table refers to a row of it.
pub(super) struct Referrer {
    /// As people read it.
    pub table: String,
    /// Whether it is the same table.
    pub own: bool,
    /// Takes the key of the row.
    pub sql: String,
}

/// Everything about the table itself. The first column names what rules it out, if anything does.
fn relation_sql() -> String {
    let own_code = [
        code_paths::calls_own_code(
            "pg_constraint",
            "k",
            "pg_catalog.pg_constraint k",
            "k.conrelid = c.oid",
        ),
        code_paths::calls_own_code(
            "pg_class",
            "x",
            "pg_catalog.pg_index i JOIN pg_catalog.pg_class x ON x.oid = i.indexrelid",
            "i.indrelid = c.oid",
        ),
        code_paths::expression("$3::text"),
    ]
    .join(" OR ");
    format!(
        "SELECT CASE \
           WHEN c.relkind IN ('v', 'm') THEN 'view' \
           WHEN c.relkind = 'f' THEN 'foreign' \
           WHEN c.relkind = 'p' OR c.relispartition OR EXISTS (SELECT 1 FROM pg_catalog.pg_inherits h \
             WHERE c.oid IN (h.inhrelid, h.inhparent)) THEN 'partitioned' \
           WHEN c.relkind <> 'r' OR a.amname IS DISTINCT FROM 'heap' THEN 'unknown' \
           WHEN c.relpersistence <> 'p' THEN 'unlogged' \
           WHEN c.relrowsecurity THEN 'policies' \
           WHEN EXISTS (SELECT 1 FROM pg_catalog.pg_rewrite r WHERE r.ev_class = c.oid) THEN 'rule' \
           WHEN EXISTS (SELECT 1 FROM pg_catalog.pg_trigger t \
             WHERE t.tgrelid = c.oid AND NOT t.tgisinternal) THEN 'trigger' \
           WHEN EXISTS (SELECT 1 FROM pg_catalog.pg_attribute g \
             WHERE g.attrelid = c.oid AND g.attgenerated <> '') THEN 'generated' \
           WHEN {own_code} THEN 'code' \
         END, c.oid, \
         ARRAY(SELECT pg_catalog.pg_get_constraintdef(k.oid) FROM pg_catalog.pg_constraint k \
               WHERE k.conrelid = c.oid ORDER BY k.oid), \
         ARRAY(SELECT u.attnum FROM pg_catalog.pg_index i, \
                 LATERAL pg_catalog.unnest(i.indkey::int2[]) WITH ORDINALITY u(attnum, at) \
               WHERE i.indrelid = c.oid AND i.indisprimary AND i.indisvalid AND u.at <= i.indnkeyatts ORDER BY u.at) \
         FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
         LEFT JOIN pg_catalog.pg_am a ON a.oid = c.relam \
         WHERE n.nspname = $1::text AND c.relname = $2::text"
    )
}

/// The columns, each with the type under its domains.
fn columns_sql() -> String {
    let own_code = [
        code_paths::calls_own_code(
            "pg_attrdef",
            "ad",
            "pg_catalog.pg_attrdef ad",
            "ad.adrelid = t.attrelid AND ad.adnum = t.attnum",
        ),
        code_paths::calls_own_code(
            "pg_type",
            "dt",
            "pg_catalog.pg_type dt",
            "dt.oid = t.atttypid AND dt.typtype = 'd'",
        ),
    ]
    .join(" OR ");
    format!("
WITH RECURSIVE types(attnum, depth, oid, typmod) AS (
  SELECT t.attnum, 0, t.atttypid, t.atttypmod FROM pg_catalog.pg_attribute t
  WHERE t.attrelid = $1::oid AND t.attnum > 0 AND NOT t.attisdropped
  UNION ALL
  SELECT d.attnum, d.depth + 1, y.typbasetype,
         CASE WHEN d.typmod = -1 THEN y.typtypmod ELSE d.typmod END
  FROM types d JOIN pg_catalog.pg_type y ON y.oid = d.oid AND y.typtype = 'd'
), base AS (
  SELECT DISTINCT ON (attnum) attnum, oid, typmod FROM types ORDER BY attnum, depth DESC
)
SELECT t.attname::text, t.attnum, pg_catalog.format_type(t.atttypid, t.atttypmod),
       pg_catalog.format_type(b.oid, -1),
       CASE WHEN b.oid IN ('pg_catalog.varchar'::pg_catalog.regtype, 'pg_catalog.bpchar'::pg_catalog.regtype)
                 AND b.typmod > 4 THEN b.typmod - 4 END,
       CASE WHEN y.typtype = 'e' THEN 'enum'
            WHEN s.nspname = 'pg_catalog' THEN y.typname::text
            WHEN y.typname = 'citext' AND EXISTS (SELECT 1 FROM pg_catalog.pg_depend e
                 WHERE e.classid = 'pg_catalog.pg_type'::pg_catalog.regclass AND e.objid = y.oid
                   AND e.deptype = 'e') THEN 'citext' END,
       pg_catalog.has_column_privilege(t.attrelid, t.attnum, 'SELECT'),
       t.atttypid::int8::text || ' ' || t.atttypmod::text || ' ' || t.attnotnull::text
         || ' ' || t.attcollation::int8::text,
       t.attnotnull, t.attidentity <> '',
       t.atthasdef OR t.attidentity <> '' OR EXISTS (SELECT 1 FROM pg_catalog.pg_type dt
         WHERE dt.oid = t.atttypid AND dt.typtype = 'd' AND dt.typdefault IS NOT NULL),
       {own_code}
FROM pg_catalog.pg_attribute t
JOIN base b ON b.attnum = t.attnum
JOIN pg_catalog.pg_type y ON y.oid = b.oid
JOIN pg_catalog.pg_namespace s ON s.oid = y.typnamespace
WHERE t.attrelid = $1::oid
ORDER BY t.attnum")
}

/// The types a change covers: single values that a person can read in full.
fn kind_of(type_name: &str) -> Option<ColumnType> {
    Some(match type_name {
        "bool" => ColumnType::Bool,
        "int2" | "int4" | "int8" => ColumnType::Int,
        "numeric" => ColumnType::Decimal,
        "float4" | "float8" => ColumnType::Float,
        "text" | "varchar" | "bpchar" | "enum" | "citext" | "interval" | "inet" | "cidr"
        | "macaddr" | "macaddr8" | "money" => ColumnType::Text,
        "json" | "jsonb" => ColumnType::Json,
        "date" => ColumnType::Date,
        "time" | "timetz" => ColumnType::Time,
        "timestamp" | "timestamptz" => ColumnType::Timestamp,
        "uuid" => ColumnType::Uuid,
        _ => return None,
    })
}

/// Whether two values of the type are the same exactly when their text is, so that the text names
/// one row for certain.
fn can_be_key(type_name: &str) -> bool {
    matches!(
        type_name,
        "bool"
            | "int2"
            | "int4"
            | "int8"
            | "text"
            | "varchar"
            | "bpchar"
            | "enum"
            | "date"
            | "timestamp"
            | "timestamptz"
            | "uuid"
    )
}

fn ruled_out(what: &str, name: &str) -> String {
    match what {
        "view" => say::is_a_view(name),
        "foreign" => {
            format!("{name} is a table of another server. A change there could not be undone.")
        }
        "partitioned" => {
            format!(
                "{name} is part of a partitioned or inherited table, which changes do not cover yet."
            )
        }
        "unlogged" => format!(
            "{name} is not kept after a crash of the server, so a change of it is not safe."
        ),
        "policies" => format!("{name} has row security, which can hide rows from Mirno."),
        "rule" => format!("{name} has a rule. What it does instead of a change cannot be checked."),
        "trigger" => say::has_trigger(name),
        "generated" => say::has_generated_column(name),
        "code" => format!(
            "A change of {name} would run functions written for this database. What they do cannot be checked."
        ),
        _ => {
            format!("{name} is not an ordinary table. What a change of it does cannot be checked.")
        }
    }
}

impl Shape {
    /// Reads the table as it is now. `schema` is the connection's, for a table named without one.
    pub(super) async fn load(
        client: &impl GenericClient,
        wanted: &TableRef,
        schema: &str,
    ) -> Fit<Self> {
        let place = if wanted.schema.is_empty() {
            // The server looks there first, so the name means that table and not one of the schema.
            let hidden = client
                .query_opt(
                    "SELECT 1 FROM pg_catalog.pg_class c \
                     WHERE c.relname = $1::text AND c.relnamespace = 'pg_catalog'::pg_catalog.regnamespace",
                    &[&wanted.name],
                )
                .await?;
            if hidden.is_some() {
                return unfit("That name belongs to a system table. Name the schema as well.");
            }
            schema
        } else {
            &wanted.schema
        };
        if super::super::session::is_system_schema(place) {
            return unfit(say::system_table("the server"));
        }
        let found = client
            .query_opt(relation_sql().as_str(), &[&place, &wanted.name, &schema])
            .await?;
        let Some(relation) = found else {
            return unfit(say::NOT_FOUND);
        };
        let shown = label(&wanted.name);
        if let Some(what) = relation.try_get::<_, Option<String>>(0)? {
            return unfit(ruled_out(&what, &shown));
        }
        let (oid, rules): (u32, Vec<String>) = (relation.try_get(1)?, relation.try_get(2)?);
        let key: Vec<i16> = relation.try_get(3)?;
        if key.is_empty() {
            return unfit(say::no_key(&shown));
        }
        let rows = client.query(columns_sql().as_str(), &[&oid]).await?;
        let mut definition = Definition::new(&oid.to_le_bytes());
        let mut columns = Vec::with_capacity(rows.len());
        let mut keyable = Vec::with_capacity(rows.len());
        for row in &rows {
            let type_name: Option<String> = row.try_get(5)?;
            let column = Self::column(row, type_name.as_deref())?;
            definition.add(&column.name);
            definition.add(&row.try_get::<_, String>(7)?);
            keyable.push(type_name.as_deref().is_some_and(can_be_key));
            columns.push(column);
        }
        for rule in &rules {
            definition.add(rule);
        }
        let mut keys = Vec::with_capacity(key.len());
        for attnum in key {
            match columns.iter().position(|column| column.attnum == attnum) {
                Some(position) if keyable[position] => keys.push(position),
                _ => {
                    return unfit(say::key_type_unfit(&shown));
                }
            }
        }
        Ok(Ok(Self {
            table: TableRef {
                schema: place.to_owned(),
                name: wanted.name.clone(),
            },
            oid,
            columns,
            keys,
            definition: definition.finish(),
        }))
    }

    fn column(row: &Row, type_name: Option<&str>) -> Result<Column, tokio_postgres::Error> {
        Ok(Column {
            name: row.try_get(0)?,
            attnum: row.try_get(1)?,
            declared: row.try_get(2)?,
            base: row.try_get(3)?,
            chars_max: row.try_get(4)?,
            kind: type_name.and_then(kind_of),
            readable: row.try_get(6)?,
            not_null: row.try_get(8)?,
            identity: row.try_get(9)?,
            has_default: row.try_get(10)?,
            default_runs_code: row.try_get(11)?,
        })
    }

    /// Every column besides the key, in the order of the table. Refuses a table with a row that could
    /// not be kept whole.
    pub(super) fn rest(&self) -> Result<Chosen, Unfit> {
        for column in &self.columns {
            if !column.readable {
                return Err(Unfit(say::hidden_from_reader(&label(&column.name))));
            }
            if column.kind.is_none() {
                return Err(Unfit(say::not_shown_in_full(&label(&column.name))));
            }
        }
        Ok(Chosen(
            (0..self.columns.len())
                .filter(|position| !self.keys.contains(position))
                .collect(),
        ))
    }

    /// Finds the columns of new rows that have values for the columns `names`.
    pub(super) fn adding(&self, names: &[String]) -> Result<Adding, Unfit> {
        let given = names
            .iter()
            .map(|name| self.columns.iter().position(|column| column.name == *name))
            .collect::<Option<Vec<usize>>>()
            .ok_or_else(|| Unfit(say::NO_SUCH_COLUMN.to_owned()))?;
        let mut filled_in = Vec::new();
        for (position, column) in self.columns.iter().enumerate() {
            if given.contains(&position) {
                continue;
            }
            let shown = label(&column.name);
            if column.has_default && column.default_runs_code {
                return Err(Unfit(format!(
                    "The default of {shown} runs a function written for this database. What it does cannot be checked, so give {shown} a value."
                )));
            }
            if column.has_default {
                filled_in.push(column.name.clone());
            } else if column.not_null {
                return Err(Unfit(say::needs_value(&shown)));
            }
        }
        Ok(Adding {
            given: Chosen(given),
            filled_in,
        })
    }

    /// Whether the column at `at` of the `chosen` ones takes no NULL.
    pub(super) fn needs_value(&self, chosen: &Chosen, at: usize) -> bool {
        self.columns[chosen.0[at]].not_null
    }

    /// The changed columns of a kept set, when the table still has them as it needs.
    pub(super) async fn columns_of(
        &self,
        client: &impl GenericClient,
        set: &ChangeSet,
    ) -> Result<Option<Chosen>, tokio_postgres::Error> {
        if set.action == ChangeAction::Update {
            return Ok(self.changeable(client, &set.changed_columns).await?.ok());
        }
        let rest = self.rest().ok();
        Ok(rest.filter(|rest| self.chosen_names(rest) == set.changed_columns))
    }

    /// Every foreign key to this table.
    pub(super) async fn referrers(&self, client: &impl GenericClient) -> Fit<Vec<Referrer>> {
        let columns = |table: &str, key: &str| {
            format!(
                "ARRAY(SELECT a.attname::text FROM pg_catalog.unnest(k.{key}) WITH ORDINALITY u(attnum, at) \
                 JOIN pg_catalog.pg_attribute a ON a.attrelid = k.{table} AND a.attnum = u.attnum ORDER BY u.at)"
            )
        };
        let sql = format!(
            "SELECT n.nspname::text, c.relname::text, k.conrelid = k.confrelid, c.relrowsecurity, {}, {} \
             FROM pg_catalog.pg_constraint k \
             JOIN pg_catalog.pg_class c ON c.oid = k.conrelid \
             JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
             WHERE k.contype = 'f' AND k.confrelid = $1::oid AND k.conparentid = 0 ORDER BY k.oid",
            columns("conrelid", "conkey"),
            columns("confrelid", "confkey"),
        );
        let mut referrers = Vec::new();
        for row in client.query(sql.as_str(), &[&self.oid]).await? {
            let (schema, name): (String, String) = (row.try_get(0)?, row.try_get(1)?);
            let own: bool = row.try_get(2)?;
            let shown = label(&name);
            if row.try_get::<_, bool>(3)? {
                return unfit(format!(
                    "{shown} refers to this table and has row security, which can hide rows from Mirno."
                ));
            }
            let (there, here): (Vec<String>, Vec<String>) = (row.try_get(4)?, row.try_get(5)?);
            let mut conditions = vec![self.key_condition_of("p.", 1)];
            conditions.extend(there.iter().zip(&here).map(|(there, here)| {
                format!("p.{} = c.{}", quote_ident(here), quote_ident(there))
            }));
            if own {
                // A row that refers to itself goes with itself.
                conditions.push("p.ctid <> c.ctid".to_owned());
            }
            referrers.push(Referrer {
                sql: format!(
                    "SELECT EXISTS (SELECT 1 FROM {} AS p, {}.{} AS c WHERE {})",
                    self.quoted_table(),
                    quote_ident(&schema),
                    quote_ident(&name),
                    conditions.join(" AND ")
                ),
                table: shown,
                own,
            });
        }
        Ok(Ok(referrers))
    }

    /// Finds the columns a change sets, and refuses those that identify rows here or elsewhere.
    pub(super) async fn changeable(
        &self,
        client: &impl GenericClient,
        names: &[String],
    ) -> Fit<Chosen> {
        let mut chosen = Vec::with_capacity(names.len());
        for name in names {
            let Some(position) = self.columns.iter().position(|column| column.name == *name) else {
                return unfit(say::NO_SUCH_COLUMN);
            };
            let column = &self.columns[position];
            let shown = label(&column.name);
            if self.keys.contains(&position) {
                return unfit(say::part_of_key(&shown));
            }
            if column.kind.is_none() {
                return unfit(say::not_shown_in_full(&shown));
            }
            if let Some(other) = self.referenced_by(client, column.attnum).await? {
                return unfit(say::referred_to(&label(&other), &shown));
            }
            chosen.push(position);
        }
        Ok(Ok(Chosen(chosen)))
    }

    /// A table with a foreign key to this column.
    async fn referenced_by(
        &self,
        client: &impl GenericClient,
        attnum: i16,
    ) -> Result<Option<String>, tokio_postgres::Error> {
        client
            .query_opt(
                "SELECT c.relname::text FROM pg_catalog.pg_constraint k \
                 JOIN pg_catalog.pg_class c ON c.oid = k.conrelid \
                 WHERE k.contype = 'f' AND k.confrelid = $1::oid AND $2::int2 = ANY(k.confkey) LIMIT 1",
                &[&self.oid, &attnum],
            )
            .await?
            .map(|row| row.try_get(0))
            .transpose()
    }

    /// A column whose value the account must see and may not, among the keys and the chosen ones.
    pub(super) fn unreadable(&self, chosen: &Chosen) -> Option<String> {
        self.keys
            .iter()
            .chain(&chosen.0)
            .map(|&position| &self.columns[position])
            .find(|column| !column.readable)
            .map(|column| label(&column.name))
    }

    /// The columns that digests stand for: every one the account may read.
    pub(super) fn readable_names(&self) -> Vec<String> {
        self.columns
            .iter()
            .filter(|column| column.readable)
            .map(|column| column.name.clone())
            .collect()
    }

    pub(super) fn key_names(&self) -> Vec<String> {
        self.names(&self.keys)
    }

    pub(super) fn chosen_names(&self, chosen: &Chosen) -> Vec<String> {
        self.names(&chosen.0)
    }

    fn names(&self, positions: &[usize]) -> Vec<String> {
        positions
            .iter()
            .map(|&position| self.columns[position].name.clone())
            .collect()
    }

    pub(super) fn key_kinds(&self) -> Vec<ColumnType> {
        self.kinds(&self.keys)
    }

    pub(super) fn chosen_kinds(&self, chosen: &Chosen) -> Vec<ColumnType> {
        self.kinds(&chosen.0)
    }

    fn kinds(&self, positions: &[usize]) -> Vec<ColumnType> {
        positions
            .iter()
            .map(|&position| self.columns[position].kind.unwrap_or(ColumnType::Unknown))
            .collect()
    }

    fn quoted_table(&self) -> String {
        format!(
            "{}.{}",
            quote_ident(&self.table.schema),
            quote_ident(&self.table.name)
        )
    }

    /// Finds the rows of a change and what its new values become in their columns. `values` reads
    /// the key and then the new values. For each key column it gives the text, and for each new
    /// value the text and whether it is longer than the column takes: an assignment refuses that,
    /// where the cast here would cut it off. `leading` is how many columns of the key there are. A
    /// new row has its place there instead.
    pub(super) fn matched_rows(
        &self,
        leading: usize,
        chosen: &Chosen,
        values: &str,
        rows: u64,
        bytes_max: usize,
    ) -> String {
        let keys: Vec<String> = (0..leading).map(|at| format!("k{at}")).collect();
        let news: Vec<String> = (0..chosen.0.len()).map(|at| format!("v{at}")).collect();
        let mut wanted: Vec<String> = keys
            .iter()
            .map(|key| bounded(&format!("q.{key}"), bytes_max))
            .collect();
        for (name, &position) in news.iter().zip(&chosen.0) {
            let column = &self.columns[position];
            let base = format!("CAST(q.{name} AS {})", column.base);
            wanted.push(bounded(
                &format!("CAST({base} AS {})", column.declared),
                bytes_max,
            ));
            wanted.push(match column.chars_max {
                Some(most) => format!(
                    "coalesce(pg_catalog.char_length(pg_catalog.rtrim({base}::pg_catalog.text)) > {most}, false)"
                ),
                None => "false".to_owned(),
            });
        }
        let order: Vec<String> = keys.iter().map(|key| format!("q.{key}")).collect();
        format!(
            "SELECT {} FROM ({values}) AS q({}) ORDER BY {} LIMIT {rows}",
            wanted.join(", "),
            [keys, news].concat().join(", "),
            order.join(", ")
        )
    }

    /// Reads one row by its key: the text of the chosen columns, and then a mark for each compared
    /// one. The server makes the marks, so the values of other columns stay there.
    pub(super) fn select_row(
        &self,
        chosen: &Chosen,
        compared: &[String],
        bytes_max: usize,
    ) -> String {
        let texts = chosen
            .0
            .iter()
            .map(|&position| bounded(&quote_ident(&self.columns[position].name), bytes_max));
        let marks = compared.iter().map(|name| mark(&quote_ident(name)));
        format!(
            "SELECT {} FROM {} WHERE {}",
            texts.chain(marks).collect::<Vec<_>>().join(", "),
            self.quoted_table(),
            self.key_condition(1)
        )
    }

    /// Writes the chosen columns of one row, new values first and then the key.
    pub(super) fn update_row(&self, chosen: &Chosen) -> String {
        let values: Vec<String> = chosen
            .0
            .iter()
            .enumerate()
            .map(|(at, &position)| {
                format!(
                    "{} = ${}",
                    quote_ident(&self.columns[position].name),
                    at + 1
                )
            })
            .collect();
        format!(
            "UPDATE {} SET {} WHERE {}",
            self.quoted_table(),
            values.join(", "),
            self.key_condition(chosen.0.len() + 1)
        )
    }

    /// Adds one row, the key first and then the other columns in the order of the table. Those the
    /// server fills in are left out. When one of the key is among them, the row answers with its
    /// key.
    pub(super) fn insert_row(&self, filled_in: &[String]) -> String {
        let rest = (0..self.columns.len()).filter(|position| !self.keys.contains(position));
        let columns: Vec<&Column> = self
            .keys
            .iter()
            .copied()
            .chain(rest)
            .map(|position| &self.columns[position])
            .filter(|column| !filled_in.contains(&column.name))
            .collect();
        let names: Vec<String> = columns.iter().map(|c| quote_ident(&c.name)).collect();
        let holes: Vec<String> = (1..=columns.len()).map(|at| format!("${at}")).collect();
        let mut sql = format!(
            "INSERT INTO {} ({}){} VALUES ({})",
            self.quoted_table(),
            names.join(", "),
            overriding(columns.iter().copied()),
            holes.join(", ")
        );
        let keys = self.key_names();
        if keys.iter().any(|key| filled_in.contains(key)) {
            let keys: Vec<String> = keys.iter().map(|key| text(&quote_ident(key))).collect();
            sql.push_str(" RETURNING ");
            sql.push_str(&keys.join(", "));
        }
        sql
    }

    /// See [`overriding`].
    pub(super) fn overriding(&self, chosen: &Chosen) -> &'static str {
        overriding(chosen.0.iter().map(|&position| &self.columns[position]))
    }

    /// Deletes one row by its key.
    pub(super) fn delete_row(&self) -> String {
        format!(
            "DELETE FROM {} WHERE {}",
            self.quoted_table(),
            self.key_condition(1)
        )
    }

    fn key_condition(&self, first: usize) -> String {
        self.key_condition_of("", first)
    }

    fn key_condition_of(&self, table: &str, first: usize) -> String {
        let parts: Vec<String> = self
            .keys
            .iter()
            .enumerate()
            .map(|(at, &position)| {
                format!(
                    "{table}{} = ${}",
                    quote_ident(&self.columns[position].name),
                    first + at
                )
            })
            .collect();
        parts.join(" AND ")
    }
}

/// What an INSERT says to write a number of its own into a column that the server numbers.
fn overriding<'a>(mut columns: impl Iterator<Item = &'a Column>) -> &'static str {
    if columns.any(|column| column.identity) {
        " OVERRIDING SYSTEM VALUE"
    } else {
        ""
    }
}

/// What the type of a value writes for it, or NULL. `format` calls the type's own output, where a
/// cast to text can be another function and drops the blanks of a `character` value.
fn text(value: &str) -> String {
    format!("CASE WHEN pg_catalog.num_nulls({value}) = 0 THEN pg_catalog.format('%s', {value}) END")
}

/// The same, cut off after one character more than `bytes_max`. A text of that many bytes or fewer
/// arrives whole, and a longer one is seen to be longer.
fn bounded(value: &str, bytes_max: usize) -> String {
    format!(
        "pg_catalog.left({}, {})",
        text(value),
        bytes_max.saturating_add(1)
    )
}

/// The same as [`super::rows::mark_of`].
fn mark(value: &str) -> String {
    format!(
        "pg_catalog.encode(pg_catalog.sha256(pg_catalog.convert_to({}, 'UTF8')), 'hex')",
        text(value)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn column(name: &str, attnum: i16) -> Column {
        Column {
            name: name.to_owned(),
            attnum,
            declared: "text".to_owned(),
            base: "text".to_owned(),
            chars_max: None,
            kind: Some(ColumnType::Text),
            readable: true,
            not_null: false,
            identity: false,
            has_default: false,
            default_runs_code: false,
        }
    }

    /// The statement is kept with the way back of a change, so its text is fixed.
    #[test]
    fn the_statement_of_a_change_keeps_its_text() {
        let shape = Shape {
            table: TableRef {
                schema: "app".to_owned(),
                name: "us\"ers".to_owned(),
            },
            oid: 1,
            columns: vec![column("id", 1), column("name", 2), column("note", 3)],
            keys: vec![0],
            definition: String::new(),
        };
        assert_eq!(
            shape.update_row(&Chosen(vec![2, 1])),
            r#"UPDATE "app"."us""ers" SET "note" = $1, "name" = $2 WHERE "id" = $3"#
        );
    }
}
