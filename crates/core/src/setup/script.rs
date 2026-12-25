//! The account script people hand to their database administrator.
//!
//! Mirno never runs it. It creates the account that reads or the one for changes, as
//! `docs/server-engines.md` requires. It grants rights on the chosen schema's tables except the
//! restricted columns, and it uses a placeholder where the password belongs. Every name is quoted
//! for its place, so a hostile table or user name cannot add a statement.

use crate::{engine::EngineRules, restricted::RestrictedColumns, util::same_ignoring_case};
use mirno_contracts::{AccessScript, CatalogTable, Dialect, RelationKind, defaults::Setup};
use mirno_drivers::WriteRights;

/// What the new account is for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Purpose {
    Read,
    /// Within these rights.
    Change(WriteRights),
}

impl Purpose {
    fn rights(self) -> &'static [&'static str] {
        match self {
            Self::Read => &["SELECT"],
            // Mirno finds and compares the rows it updates with the same account.
            Self::Change(_) => &["SELECT", "UPDATE"],
        }
    }

    /// The rights on whole tables, as a `GRANT` lists them. Only there are rows added or deleted,
    /// never in a table that has a restricted column.
    fn on_tables(self) -> String {
        match self {
            Self::Change(WriteRights::EveryRow) => "SELECT, INSERT, UPDATE, DELETE".to_owned(),
            _ => self.rights().join(", "),
        }
    }

    /// The rights on `columns`, which are quoted.
    fn on_columns(self, columns: &[String]) -> String {
        let columns = columns.join(", ");
        let rights: Vec<String> = self
            .rights()
            .iter()
            .map(|right| format!("{right} ({columns})"))
            .collect();
        rights.join(", ")
    }
}

/// Everything the script depends on.
pub(crate) struct ScriptInput<'a> {
    pub purpose: Purpose,
    pub dialect: Dialect,
    pub database: &'a str,
    /// PostgreSQL schema, already resolved to `public` when the person left it empty.
    pub schema: &'a str,
    /// The accounts the connection has already. The script creates another one.
    pub known_users: &'a [&'a str],
    pub restricted: &'a RestrictedColumns,
    /// `None` when the catalog could not be read.
    pub catalog: Option<&'a [CatalogTable]>,
    pub limits: &'a Setup,
}

fn pg_ident(name: &str) -> String {
    mirno_policy::quoted_name(Dialect::Postgres, name)
}

fn my_ident(name: &str) -> String {
    mirno_policy::quoted_name(Dialect::Mysql, name)
}

/// A MySQL string literal. Backslash is an escape character unless `NO_BACKSLASH_ESCAPES` is on,
/// so it is doubled as well.
fn my_string(text: &str) -> String {
    format!("'{}'", text.replace('\\', "\\\\").replace('\'', "''"))
}

/// A database name in a MySQL `GRANT ... ON db.*`, where `_` and `%` are wildcards.
fn my_database_pattern(name: &str) -> String {
    my_ident(
        &name
            .replace('\\', "\\\\")
            .replace('_', "\\_")
            .replace('%', "\\%"),
    )
}

fn restricted_in(input: &ScriptInput<'_>, table: &str, column: &str) -> bool {
    input.restricted.contains(table, column)
}

fn has_restricted_table(input: &ScriptInput<'_>, table: &str) -> bool {
    input.restricted.has_table(table)
}

/// A name for the new account that differs from the ones the connection has.
fn script_user(input: &ScriptInput<'_>) -> String {
    let name = match input.purpose {
        Purpose::Read => &input.limits.script_user,
        Purpose::Change(_) => &input.limits.script_change_user,
    };
    let is_free = |name: &str| {
        let mut known = input.known_users.iter();
        !known.any(|known| same_ignoring_case(name, known))
    };
    // One more try than there are names in the way.
    (2..=input.known_users.len() + 1)
        .map(|number| format!("{name}_{number}"))
        .fold(
            name.clone(),
            |chosen, next| {
                if is_free(&chosen) { chosen } else { next }
            },
        )
}

pub(crate) fn access_script(input: &ScriptInput<'_>) -> AccessScript {
    match input.dialect {
        Dialect::Sqlite => AccessScript::NotNeeded,
        Dialect::Postgres => script(input, postgres_statements),
        Dialect::Mysql => script(input, mysql_statements),
    }
}

/// Writes the statements that create `user` with these grants, and adds what to know about them.
type Statements = fn(&ScriptInput<'_>, &str, &[Grant], &mut Vec<String>) -> Vec<String>;

fn script(input: &ScriptInput<'_>, statements: Statements) -> AccessScript {
    let keeps_case = EngineRules::of(input.dialect).names_keep_case;
    let here = |schema: &str| {
        if keeps_case {
            schema == input.schema
        } else {
            same_ignoring_case(schema, input.schema)
        }
    };
    let tables: Option<Vec<&CatalogTable>> = input
        .catalog
        .map(|catalog| catalog.iter().filter(|t| here(&t.schema)).collect());
    let user = script_user(input);
    let mut notes = vec![
        "Mirno never runs this script. Give it to your database administrator.".to_owned(),
        format!(
            "The script creates the account {user}. Replace {} with a strong password, then enter that user and password in Mirno{}.",
            input.limits.script_password_placeholder,
            match input.purpose {
                Purpose::Read => "",
                Purpose::Change(_) => " as the account for changes",
            }
        ),
    ];
    let grants = match grants(input, tables.as_deref(), &mut notes) {
        Ok(grants) => grants,
        Err(reason) => return AccessScript::Unavailable { reason },
    };
    let statements = statements(input, &user, &grants, &mut notes);
    if !input.restricted.is_empty() {
        notes.push(
            "Only the tables the checked account could see are listed. A table created later needs its own grant."
                .to_owned(),
        );
    }
    AccessScript::Script {
        sql: statements.join("\n") + "\n",
        notes,
    }
}

fn postgres_statements(
    input: &ScriptInput<'_>,
    user: &str,
    grants: &[Grant],
    notes: &mut Vec<String>,
) -> Vec<String> {
    let (role, database, schema) = (
        pg_ident(user),
        pg_ident(input.database),
        pg_ident(input.schema),
    );
    let mut statements = vec![
        format!(
            "CREATE ROLE {role} LOGIN PASSWORD {} NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS;",
            input.limits.script_password_placeholder
        ),
        format!("GRANT CONNECT ON DATABASE {database} TO {role};"),
        format!("GRANT USAGE ON SCHEMA {schema} TO {role};"),
    ];
    statements.extend(
        grants
            .iter()
            .map(|grant| grant.postgres(input.purpose, &schema, &role)),
    );
    if input.purpose == Purpose::Change(WriteRights::EveryRow) {
        // A key that a sequence numbers takes its next number with this.
        statements.push(format!(
            "GRANT USAGE ON ALL SEQUENCES IN SCHEMA {schema} TO {role};"
        ));
    }
    notes.push(
        "Mirno refuses an account that can create objects. Before PostgreSQL 15 every role may create in the public schema; if Mirno refuses this account for that reason, your administrator has to revoke CREATE on that schema from PUBLIC."
            .to_owned(),
    );
    statements
}

fn mysql_statements(
    input: &ScriptInput<'_>,
    user: &str,
    grants: &[Grant],
    notes: &mut Vec<String>,
) -> Vec<String> {
    let host = &input.limits.script_host_placeholder;
    let account = format!("{}@{host}", my_string(user));
    let database = my_ident(input.database);
    let pattern = my_database_pattern(input.database);
    let mut statements = vec![format!(
        "CREATE USER {account} IDENTIFIED BY {};",
        input.limits.script_password_placeholder
    )];
    statements.extend(
        grants
            .iter()
            .map(|grant| grant.mysql(input.purpose, &database, &pattern, &account)),
    );
    statements.push(format!(
        "GRANT SELECT ON performance_schema.metadata_locks TO {account};"
    ));
    notes.push(format!(
        "Replace {host} with the quoted host Mirno connects from, for example '10.0.0.5'."
    ));
    statements
}

/// One grant, before it is written for an engine.
enum Grant {
    /// Every table in the schema or database, present and listed, when nothing is restricted.
    Everything,
    Table(String),
    Columns {
        table: String,
        columns: Vec<String>,
    },
}

impl Grant {
    fn postgres(&self, purpose: Purpose, schema: &str, role: &str) -> String {
        let (rights, on) = match self {
            Self::Everything => (
                purpose.on_tables(),
                format!("ALL TABLES IN SCHEMA {schema}"),
            ),
            Self::Table(table) => (
                purpose.on_tables(),
                format!("TABLE {schema}.{}", pg_ident(table)),
            ),
            Self::Columns { table, columns } => (
                purpose.on_columns(&columns.iter().map(|c| pg_ident(c)).collect::<Vec<_>>()),
                format!("TABLE {schema}.{}", pg_ident(table)),
            ),
        };
        format!("GRANT {rights} ON {on} TO {role};")
    }

    fn mysql(
        &self,
        purpose: Purpose,
        database: &str,
        database_pattern: &str,
        account: &str,
    ) -> String {
        let (rights, on) = match self {
            Self::Everything => (purpose.on_tables(), format!("{database_pattern}.*")),
            Self::Table(table) => (
                purpose.on_tables(),
                format!("{database}.{}", my_ident(table)),
            ),
            // Such a table is never changed, but it can refer to one that is.
            Self::Columns { table, columns } => (
                Purpose::Read.on_columns(&columns.iter().map(|c| my_ident(c)).collect::<Vec<_>>()),
                format!("{database}.{}", my_ident(table)),
            ),
        };
        format!("GRANT {rights} ON {on} TO {account};")
    }
}

/// Which tables and columns to grant. `Err` carries the reason there is no script.
fn grants(
    input: &ScriptInput<'_>,
    tables: Option<&[&CatalogTable]>,
    notes: &mut Vec<String>,
) -> Result<Vec<Grant>, String> {
    let Some(tables) = tables else {
        return Err(
            "The table list could not be read, so Mirno cannot write the grants. Fix the connection and check again."
                .to_owned(),
        );
    };
    let engine = EngineRules::of(input.dialect);
    if input.restricted.is_empty() {
        notes.push(if engine.grants_cover_new_tables {
            "The grant covers every table in this database, including tables created later."
        } else {
            "The grant covers every table in this schema today. A table created later needs its own grant."
        }.to_owned());
        return Ok(vec![Grant::Everything]);
    }
    if input.purpose == Purpose::Change(WriteRights::EveryRow) {
        notes.push(
            "Mirno does not add or delete rows of a table that has a restricted column, so the account gets no right to."
                .to_owned(),
        );
    }
    if tables.is_empty() {
        return Err(
            "The checked account sees no tables in this schema, so there is nothing to list. Check again with an account that can read the table definitions."
                .to_owned(),
        );
    }
    let mut out = Vec::new();
    let (mut views, mut generated, mut emptied) = (false, false, false);
    for table in tables {
        if table.kind != RelationKind::Table {
            views |= table.kind == RelationKind::View;
            continue;
        }
        if !has_restricted_table(input, &table.name) {
            out.push(Grant::Table(table.name.clone()));
            continue;
        }
        let allowed: Vec<String> = table
            .columns
            .iter()
            .filter(|column| {
                let drop_generated = column.generated;
                generated |= drop_generated;
                !restricted_in(input, &table.name, &column.name) && !drop_generated
            })
            .map(|column| column.name.clone())
            .collect();
        if allowed.is_empty() {
            emptied = true;
        } else {
            out.push(Grant::Columns {
                table: table.name.clone(),
                columns: allowed,
            });
        }
    }
    notes.push(
        "Each table that has a restricted column gets a column list without it. Tables created later need another grant."
            .to_owned(),
    );
    if matches!(input.purpose, Purpose::Change(_)) && !engine.changes_restricted_tables {
        if !out.iter().any(|grant| matches!(grant, Grant::Table(_))) {
            return Err(format!(
                "Every table has a restricted column, and on {} Mirno does not change such a table.",
                engine.name
            ));
        }
        notes.push(format!(
            "On {} Mirno does not change a table that has a restricted column, so the account may only read those.",
            engine.name
        ));
    }
    if views {
        notes.push("Views are not granted, because a view can show a restricted column with its owner's rights.".to_owned());
    }
    if generated {
        notes.push("Generated columns of those tables are left out, because they may be computed from a restricted column.".to_owned());
    }
    if emptied {
        notes.push(
            "A table whose columns are all restricted or generated is not granted.".to_owned(),
        );
    }
    let unmatched: Vec<String> = input
        .restricted
        .entries()
        .iter()
        .filter(|(table, column)| {
            !tables.iter().any(|t| {
                same_ignoring_case(&t.name, table)
                    && t.columns
                        .iter()
                        .any(|c| same_ignoring_case(&c.name, column))
            })
        })
        .map(|(table, column)| format!("{table}.{column}"))
        .collect();
    if !unmatched.is_empty() {
        notes.push(format!(
            "The checked account sees no column named {}. Check the spelling: the script may grant the column you meant.",
            unmatched.join(", ")
        ));
    }
    if out.is_empty() {
        return Err("Every table would be left out, so the script would grant nothing.".to_owned());
    }
    Ok(out)
}
