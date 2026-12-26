//! The SQL that creates an account that reads or one for changes, as `docs/server-engines.md`
//! requires.
//!
//! It is written once and used twice: as the script people hand to their database administrator,
//! with a placeholder where the password belongs, and as the statements [`super::accounts`] runs
//! when a person lets Mirno make the accounts. It grants rights on the chosen schema's tables
//! except the restricted columns. Every name is quoted for its place, so a hostile table or user
//! name cannot add a statement.

use crate::{engine::EngineRules, restricted::RestrictedColumns, util::same_ignoring_case};
use mirno_contracts::{AccessScript, CatalogTable, Dialect, RelationKind, defaults::Setup};
use mirno_drivers::{AccountGoal, AccountStatements, Secret, WriteRights};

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

    /// What an account for it is called, before anything is added that makes the name a new one.
    pub(crate) fn account_name(self, limits: &Setup) -> &str {
        match self {
            Self::Read => &limits.script_user,
            Self::Change(_) => &limits.script_change_user,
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
    let name = input.purpose.account_name(input.limits);
    let is_free = |name: &str| {
        let mut known = input.known_users.iter();
        !known.any(|known| same_ignoring_case(name, known))
    };
    // One more try than there are names in the way.
    (2..=input.known_users.len() + 1)
        .map(|number| format!("{name}_{number}"))
        .fold(name.to_owned(), |chosen, next| {
            if is_free(&chosen) { chosen } else { next }
        })
}

pub(crate) fn access_script(input: &ScriptInput<'_>) -> AccessScript {
    match input.dialect {
        Dialect::Sqlite => AccessScript::NotNeeded,
        Dialect::Postgres => script(input, postgres_statements),
        Dialect::Mysql => script(input, mysql_statements),
    }
}

/// The account the statements create.
struct Account<'a> {
    name: &'a str,
    /// As it stands in the SQL, quotes included.
    password: &'a str,
    /// Where it may sign in from, as it stands in the SQL. PostgreSQL ignores it.
    host: &'a str,
}

/// An account Mirno makes itself.
pub(crate) struct NewAccount<'a> {
    pub name: &'a str,
    /// As the driver says it is sent, see [`mirno_drivers::password_to_send`].
    pub password: &'a Secret,
    pub host: &'a str,
}

/// Creates the account, or takes it away with everything that was granted to it.
pub(crate) struct AccountSql {
    pub create: AccountStatements,
    pub undo: AccountStatements,
}

/// The statements for an account Mirno makes itself. `Err` says why there are none.
pub(crate) fn account_sql(
    input: &ScriptInput<'_>,
    new: &NewAccount<'_>,
) -> Result<AccountSql, String> {
    let tables = tables_here(input);
    let grants = grants(input, tables.as_deref(), &mut Vec::new())?;
    let readable = grants
        .iter()
        .flat_map(|grant| match grant {
            Grant::Everything => tables.iter().flatten().map(|t| t.name.clone()).collect(),
            Grant::Table(table) | Grant::Columns { table, .. } => vec![table.clone()],
        })
        .collect();
    let (password, host) = (my_string(new.password.expose()), my_string(new.host));
    let account = Account {
        name: new.name,
        // Both engines read these literals alike: neither has a quote or a backslash in it.
        password: &password,
        host: &host,
    };
    let create = if input.dialect == Dialect::Mysql {
        mysql_statements(input, &account, &grants)
    } else {
        let mut create = postgres_statements(input, &account, &grants);
        create.extend(postgres_later_tables(input, new.name));
        create
    };
    Ok(AccountSql {
        create: account_statements(new.name, create, AccountGoal::Reads(readable)),
        undo: undo_sql(input.dialect, new.name, new.host),
    })
}

fn account_statements(name: &str, sql: Vec<String>, goal: AccountGoal) -> AccountStatements {
    AccountStatements {
        account: name.to_owned(),
        sql: sql.into_iter().map(Secret::new).collect(),
        goal,
    }
}

/// Takes away an account Mirno made, with everything that was granted to it.
pub(crate) fn undo_sql(dialect: Dialect, name: &str, host: &str) -> AccountStatements {
    let sql = if dialect == Dialect::Mysql {
        vec![format!(
            "DROP USER IF EXISTS {}@{};",
            my_string(name),
            my_string(host)
        )]
    } else {
        let role = pg_ident(name);
        vec![
            // Dropping what was granted takes a member of the role. Somebody who may only create
            // roles is not one yet.
            format!("GRANT {role} TO CURRENT_USER;"),
            format!("DROP OWNED BY {role};"),
            format!("DROP ROLE {role};"),
        ]
    };
    account_statements(name, sql, AccountGoal::Gone)
}

/// Tables that the same login creates later. A restricted column has the name of a table that is
/// there today. When such a table is made again the account can read all of it, which the driver
/// notices and refuses.
fn postgres_later_tables(input: &ScriptInput<'_>, name: &str) -> Vec<String> {
    let (role, schema) = (pg_ident(name), pg_ident(input.schema));
    let later = |rights: &str, kind: &str| {
        format!("ALTER DEFAULT PRIVILEGES IN SCHEMA {schema} GRANT {rights} ON {kind} TO {role};")
    };
    let mut statements = vec![later(&input.purpose.on_tables(), "TABLES")];
    if input.purpose == Purpose::Change(WriteRights::EveryRow) {
        statements.push(later("USAGE", "SEQUENCES"));
    }
    statements
}

/// The tables of the connection's schema, when the catalog could be read.
fn tables_here<'a>(input: &ScriptInput<'a>) -> Option<Vec<&'a CatalogTable>> {
    let keeps_case = EngineRules::of(input.dialect).names_keep_case;
    let here = |schema: &str| {
        if keeps_case {
            schema == input.schema
        } else {
            same_ignoring_case(schema, input.schema)
        }
    };
    input
        .catalog
        .map(|catalog| catalog.iter().filter(|t| here(&t.schema)).collect())
}

/// Writes the statements that create the account with these grants.
type Statements = fn(&ScriptInput<'_>, &Account<'_>, &[Grant]) -> Vec<String>;

fn script(input: &ScriptInput<'_>, statements: Statements) -> AccessScript {
    let tables = tables_here(input);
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
    let account = Account {
        name: &user,
        password: &input.limits.script_password_placeholder,
        host: &input.limits.script_host_placeholder,
    };
    let statements = statements(input, &account, &grants);
    notes.push(if input.dialect == Dialect::Mysql {
        format!(
            "Replace {} with the quoted host Mirno connects from, for example '10.0.0.5'.",
            account.host
        )
    } else {
        "Mirno refuses an account that can create objects. Before PostgreSQL 15 every role may create in the public schema; if Mirno refuses this account for that reason, your administrator has to revoke CREATE on that schema from PUBLIC."
            .to_owned()
    });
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
    account: &Account<'_>,
    grants: &[Grant],
) -> Vec<String> {
    let (role, database, schema) = (
        pg_ident(account.name),
        pg_ident(input.database),
        pg_ident(input.schema),
    );
    let mut statements = vec![
        format!(
            "CREATE ROLE {role} LOGIN PASSWORD {} NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS;",
            account.password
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
    statements
}

fn mysql_statements(
    input: &ScriptInput<'_>,
    account: &Account<'_>,
    grants: &[Grant],
) -> Vec<String> {
    let password = account.password;
    let account = format!("{}@{}", my_string(account.name), account.host);
    let database = my_ident(input.database);
    let pattern = my_database_pattern(input.database);
    let mut statements = vec![format!("CREATE USER {account} IDENTIFIED BY {password};")];
    statements.extend(
        grants
            .iter()
            .map(|grant| grant.mysql(input.purpose, &database, &pattern, &account)),
    );
    statements.push(format!(
        "GRANT SELECT ON performance_schema.metadata_locks TO {account};"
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
