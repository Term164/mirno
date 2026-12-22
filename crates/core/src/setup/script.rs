//! The account script people hand to their database administrator.
//!
//! Mirno never runs it. It creates a read-only account that satisfies what
//! `docs/server-engines.md` requires, grants `SELECT` on the chosen schema's tables except the
//! restricted columns, and uses a placeholder where the password belongs. Every name is quoted
//! for its place, so a hostile table or user name cannot add a statement.

use crate::util::same_ignoring_case;
use mirno_contracts::{AccessScript, CatalogTable, Dialect, RelationKind, defaults::Setup};

/// Everything the script depends on.
pub(crate) struct ScriptInput<'a> {
    pub dialect: Dialect,
    pub database: &'a str,
    /// PostgreSQL schema, already resolved to `public` when the person left it empty.
    pub schema: &'a str,
    /// The account that was checked. The script creates another one.
    pub checked_user: &'a str,
    pub restricted: &'a [(String, String)],
    /// `None` when the catalog could not be read.
    pub catalog: Option<&'a [CatalogTable]>,
    pub limits: &'a Setup,
}

fn pg_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn my_ident(name: &str) -> String {
    format!("`{}`", name.replace('`', "``"))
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
    input
        .restricted
        .iter()
        .any(|(t, c)| same_ignoring_case(t, table) && same_ignoring_case(c, column))
}

fn has_restricted_table(input: &ScriptInput<'_>, table: &str) -> bool {
    input
        .restricted
        .iter()
        .any(|(t, _)| same_ignoring_case(t, table))
}

/// A name for the new account that differs from the one that was checked.
fn script_user(input: &ScriptInput<'_>) -> String {
    let name = &input.limits.script_user;
    if same_ignoring_case(name, input.checked_user) {
        format!("{name}_2")
    } else {
        name.clone()
    }
}

pub(crate) fn access_script(input: &ScriptInput<'_>) -> AccessScript {
    if input.dialect == Dialect::Sqlite {
        return AccessScript::NotNeeded;
    }
    let tables: Option<Vec<&CatalogTable>> = input.catalog.map(|catalog| {
        catalog
            .iter()
            .filter(|t| match input.dialect {
                // PostgreSQL keeps schemas that differ only in case apart.
                Dialect::Postgres => t.schema == input.schema,
                _ => same_ignoring_case(&t.schema, input.schema),
            })
            .collect()
    });
    let user = script_user(input);
    let mut notes = vec![
        "Mirno never runs this script. Give it to your database administrator.".to_owned(),
        format!(
            "The script creates the account {user}. Replace {} with a strong password, then enter that user and password in Mirno.",
            input.limits.script_password_placeholder
        ),
    ];
    let mut statements: Vec<String> = Vec::new();
    let grants = match grants(input, tables.as_deref(), &mut notes) {
        Ok(grants) => grants,
        Err(reason) => return AccessScript::Unavailable { reason },
    };
    match input.dialect {
        Dialect::Postgres => {
            let (role, database, schema) = (
                pg_ident(&user),
                pg_ident(input.database),
                pg_ident(input.schema),
            );
            statements.push(format!(
                "CREATE ROLE {role} LOGIN PASSWORD {} NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS;",
                input.limits.script_password_placeholder
            ));
            statements.push(format!("GRANT CONNECT ON DATABASE {database} TO {role};"));
            statements.push(format!("GRANT USAGE ON SCHEMA {schema} TO {role};"));
            statements.extend(grants.into_iter().map(|g| g.postgres(&schema, &role)));
            notes.push(
                "Mirno refuses an account that can create objects. Before PostgreSQL 15 every role may create in the public schema; if Mirno refuses this account for that reason, your administrator has to revoke CREATE on that schema from PUBLIC."
                    .to_owned(),
            );
        }
        Dialect::Mysql => {
            let account = format!(
                "{}@{}",
                my_string(&user),
                input.limits.script_host_placeholder
            );
            let database = my_ident(input.database);
            statements.push(format!(
                "CREATE USER {account} IDENTIFIED BY {};",
                input.limits.script_password_placeholder
            ));
            statements.extend(
                grants
                    .into_iter()
                    .map(|g| g.mysql(&database, &my_database_pattern(input.database), &account)),
            );
            statements.push(format!(
                "GRANT SELECT ON performance_schema.metadata_locks TO {account};"
            ));
            notes.push(format!(
                "Replace {} with the quoted host Mirno connects from, for example '10.0.0.5'.",
                input.limits.script_host_placeholder
            ));
        }
        Dialect::Sqlite => return AccessScript::NotNeeded,
    }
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

/// One `SELECT` grant, before it is written for an engine.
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
    fn postgres(&self, schema: &str, role: &str) -> String {
        match self {
            Self::Everything => format!("GRANT SELECT ON ALL TABLES IN SCHEMA {schema} TO {role};"),
            Self::Table(table) => {
                format!(
                    "GRANT SELECT ON TABLE {schema}.{} TO {role};",
                    pg_ident(table)
                )
            }
            Self::Columns { table, columns } => format!(
                "GRANT SELECT ({}) ON TABLE {schema}.{} TO {role};",
                columns
                    .iter()
                    .map(|c| pg_ident(c))
                    .collect::<Vec<_>>()
                    .join(", "),
                pg_ident(table)
            ),
        }
    }

    fn mysql(&self, database: &str, database_pattern: &str, account: &str) -> String {
        match self {
            Self::Everything => format!("GRANT SELECT ON {database_pattern}.* TO {account};"),
            Self::Table(table) => {
                format!(
                    "GRANT SELECT ON {database}.{} TO {account};",
                    my_ident(table)
                )
            }
            Self::Columns { table, columns } => format!(
                "GRANT SELECT ({}) ON {database}.{} TO {account};",
                columns
                    .iter()
                    .map(|c| my_ident(c))
                    .collect::<Vec<_>>()
                    .join(", "),
                my_ident(table)
            ),
        }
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
    if input.restricted.is_empty() {
        notes.push(match input.dialect {
            Dialect::Mysql => {
                "The grant covers every table in this database, including tables created later."
            }
            _ => "The grant covers every table in this schema today. A table created later needs its own grant.",
        }.to_owned());
        return Ok(vec![Grant::Everything]);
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
