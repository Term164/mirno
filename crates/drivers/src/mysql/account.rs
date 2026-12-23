//! What the driver asks the server when it connects: which server this is, what the account can
//! do, and whether the lock list works.

use super::engine;
use super::errors::{Phase, map};
use super::grants::{Line, Rights, Violation, assess, parse_line};
use super::locks::{LockRow, lock_list_sql, probe_sql};
use super::names::Names;
use super::rows::{opt_text, opt_uint, text};
use crate::DriverError;
use mirno_contracts::ErrorCode;
use mysql_async::{Conn, Row, prelude::Queryable};
use std::collections::BTreeMap;

fn failed(message: &str) -> DriverError {
    DriverError::new(ErrorCode::ConnectionFailed, message)
}

pub(crate) struct Server {
    pub version: String,
    pub uuid: String,
    pub database: String,
    pub names: Names,
}

/// Leading `major.minor.patch` of a version string such as `8.4.13` or `8.0.36-0ubuntu0.22.04.1`.
pub(crate) fn parse_version(version: &str) -> Option<(u32, u32, u32)> {
    let mut parts = version.split('.');
    let number = |part: Option<&str>| -> Option<u32> {
        let digits: String = part?.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    };
    Some((
        number(parts.next())?,
        number(parts.next())?,
        number(parts.next())?,
    ))
}

/// Reads the server's identity and refuses what the driver does not support.
pub(crate) async fn inspect(
    conn: &mut Conn,
    expected_database: &str,
) -> Result<Server, DriverError> {
    let row: Row = conn
        .query_first(
            "SELECT VERSION(), @@version_comment, @@server_uuid, DATABASE(), \
             @@lower_case_table_names",
        )
        .await
        .map_err(|e| map(&e, Phase::Connect))?
        .ok_or_else(|| failed("The server did not describe itself."))?;
    let version = text(&row, 0);
    let comment = text(&row, 1);
    if version.to_lowercase().contains("mariadb") || comment.to_lowercase().contains("mariadb") {
        return Err(failed(
            "MariaDB is not MySQL here. Mirno does not connect to it.",
        ));
    }
    let (major, minor, patch) = parse_version(&version).unwrap_or((0, 0, 0));
    if (major, minor, patch) < engine::MIN_VERSION {
        return Err(failed(
            "Mirno needs MySQL 8.0.16 or later. This server is older or is not MySQL.",
        ));
    }
    let names = opt_uint(&row, 4)
        .and_then(Names::from_variable)
        .ok_or_else(|| failed("The server reported a name setting Mirno does not know."))?;
    let database = text(&row, 3);
    if database.is_empty() || !names.same(&database, expected_database) {
        return Err(failed(
            "The server did not open the database that was asked for.",
        ));
    }
    // Without it another server behind the same address could not be told apart.
    let uuid = text(&row, 2);
    if uuid.is_empty() {
        return Err(failed(
            "The server did not say which server it is, so Mirno cannot recognise it again.",
        ));
    }
    Ok(Server {
        version,
        uuid,
        database,
        names,
    })
}

/// Reads a list of accounts such as ``` `r1`@`%`,`r2`@`localhost` ```.
fn role_list(list: &str) -> Option<Vec<super::grants::Role>> {
    let list = list.trim();
    if list.is_empty() || list.eq_ignore_ascii_case("NONE") {
        return Some(Vec::new());
    }
    // Reuse the grant parser on a synthetic role grant.
    match parse_line(&format!("GRANT {list} TO `x`@`x`"))? {
        Line::Roles { roles, .. } => Some(roles),
        _ => None,
    }
}

fn quote(name: &str) -> String {
    format!("`{}`", name.replace('`', "``"))
}

async fn grant_lines(conn: &mut Conn, sql: &str) -> Result<Vec<String>, mysql_async::Error> {
    let rows: Vec<Row> = conn.query(sql).await?;
    Ok(rows.iter().map(|row| text(row, 0)).collect())
}

/// What the account can do right now. Includes the rights of every role granted to it, active or
/// not, and of the mandatory roles. Reads grants and roles afresh on every call, so a change made
/// while a session is open is seen by the next one that asks.
///
/// # Errors
/// Returns the server's error when a statement fails. Rights that cannot be recognised are not
/// an error: they make the account not a verified reader.
pub(crate) async fn load_rights(
    conn: &mut Conn,
    active_roles: Option<&str>,
) -> Result<(Rights, Option<Violation>), mysql_async::Error> {
    // The roles in use are those of the connection that runs the statement. Another connection of
    // the same account can have other roles active, so its answer is not evidence.
    let active_roles = match active_roles {
        Some(roles) => roles.to_owned(),
        None => conn
            .query_first::<Row, _>("SELECT CURRENT_ROLE()")
            .await?
            .and_then(|row| opt_text(&row, 0))
            .unwrap_or_default(),
    };
    let globals: Option<Row> = conn
        .query_first("SELECT @@global.mandatory_roles, @@global.partial_revokes")
        .await?;
    let (mandatory_roles, partial_revokes) = globals.map_or_else(
        || (String::new(), None),
        |row| {
            (
                opt_text(&row, 0).unwrap_or_default(),
                opt_uint(&row, 1).map(|value| value != 0),
            )
        },
    );
    let mut base = Vec::new();
    let mut complete = true;
    let mut granted_roles = Vec::new();
    for line in grant_lines(conn, "SHOW GRANTS").await? {
        match parse_line(&line) {
            Some(Line::Roles {
                roles: granted,
                admin_option,
            }) => {
                granted_roles.extend(granted.clone());
                base.push(Line::Roles {
                    roles: granted,
                    admin_option,
                });
            }
            Some(other) => base.push(other),
            None => complete = false,
        }
    }
    // The roles in use now, and every role the account could use.
    let mut active = Vec::new();
    match role_list(&active_roles) {
        Some(found) => active.extend(found),
        None => complete = false,
    }
    let mut every = granted_roles;
    every.extend(active.iter().cloned());
    match role_list(&mandatory_roles) {
        Some(found) => every.extend(found),
        None => complete = false,
    }
    let (all_lines, all_complete) = with_roles(conn, &base, every).await?;
    let (active_lines, active_complete) = with_roles(conn, &base, active).await?;
    let (rights, violation) = assess(&all_lines, complete && all_complete);
    let (now, _) = assess(&active_lines, complete && active_complete);
    Ok((
        rights
            .with_active(now)
            .with_partial_revokes(partial_revokes),
        violation,
    ))
}

/// The account's own grants and what `roles` add to them. False when a role's grants could not be
/// read or understood.
async fn with_roles(
    conn: &mut Conn,
    base: &[Line],
    mut roles: Vec<super::grants::Role>,
) -> Result<(Vec<Line>, bool), mysql_async::Error> {
    let mut lines = base.to_vec();
    let mut complete = true;
    roles.sort_by(|a, b| (&a.name, &a.host).cmp(&(&b.name, &b.host)));
    roles.dedup();
    if roles.is_empty() {
        return Ok((lines, complete));
    }
    let using: Vec<String> = roles
        .iter()
        .map(|r| format!("{}@{}", quote(&r.name), quote(&r.host)))
        .collect();
    let sql = format!("SHOW GRANTS FOR CURRENT_USER() USING {}", using.join(", "));
    match grant_lines(conn, &sql).await {
        Ok(extra) => {
            for line in extra {
                match parse_line(&line) {
                    Some(parsed) => lines.push(parsed),
                    None => complete = false,
                }
            }
        }
        // The rights of a role that cannot be read are unknown.
        Err(mysql_async::Error::Server(_)) => complete = false,
        Err(other) => return Err(other),
    }
    Ok((lines, complete))
}

/// Makes the roles of this connection those of the connection that ran the statement. What the
/// information schema and the privilege tables show depends on the active roles, so a list read
/// under other roles describes another account. The result is read back and must be the same set.
pub(crate) async fn use_roles(conn: &mut Conn, roles: &str) -> Result<(), QuestionError> {
    let sql = if roles.is_empty() {
        "SET ROLE NONE".to_owned()
    } else {
        format!("SET ROLE {roles}")
    };
    conn.query_drop(sql).await?;
    let row: Option<Row> = conn.query_first("SELECT CURRENT_ROLE()").await?;
    let now = row.and_then(|row| opt_text(&row, 0)).unwrap_or_default();
    let set = |text: &str| {
        let mut parts: Vec<String> = text
            .split(',')
            .filter(|part| !part.is_empty())
            .map(str::to_owned)
            .collect();
        parts.sort();
        parts
    };
    if set(&now) == set(roles) {
        Ok(())
    } else {
        Err(QuestionError::RolesDiffer)
    }
}

/// Why a question to the control connection failed.
#[derive(Debug)]
pub(crate) enum QuestionError {
    /// The server answered with an error, or the connection broke.
    Server(mysql_async::Error),
    /// The roles of the control connection are not those of the connection it asks about.
    RolesDiffer,
}

impl From<mysql_async::Error> for QuestionError {
    fn from(error: mysql_async::Error) -> Self {
        Self::Server(error)
    }
}

/// The identifier of the server this connection reached.
pub(crate) async fn server_uuid(conn: &mut Conn) -> Result<String, mysql_async::Error> {
    let row: Option<Row> = conn.query_first("SELECT @@server_uuid").await?;
    Ok(row.map(|row| text(&row, 0)).unwrap_or_default())
}

/// The statement counters of this session. `SHOW STATUS` is cut by `sql_select_limit` like a
/// `SELECT`, so the limit is set right before, and the caller compares the names it gets.
pub(crate) async fn read_counters(
    conn: &mut Conn,
) -> Result<BTreeMap<String, u64>, mysql_async::Error> {
    conn.query_drop(format!(
        "SET SESSION sql_select_limit = {}",
        engine::NO_SELECT_LIMIT
    ))
    .await?;
    let rows: Vec<Row> = conn.query("SHOW SESSION STATUS LIKE 'Com\\_%'").await?;
    Ok(rows
        .iter()
        .filter_map(|row| Some((text(row, 0), opt_uint(row, 1)?)))
        .collect())
}

/// How many metadata locks the server could not record since it started. A lock that was not
/// recorded is missing from the lock list, so a statement that ran while this moved cannot be
/// judged. `None` when the server does not report it.
pub(crate) async fn read_lock_loss(conn: &mut Conn) -> Result<Option<u64>, mysql_async::Error> {
    conn.query_drop(format!(
        "SET SESSION sql_select_limit = {}",
        engine::NO_SELECT_LIMIT
    ))
    .await?;
    let row: Option<Row> = conn
        .query_first("SHOW GLOBAL STATUS LIKE 'Performance\\_schema\\_metadata\\_lock\\_lost'")
        .await?;
    Ok(row.and_then(|row| opt_uint(&row, 1)))
}

/// Reads the locks another connection holds. The caller must not be the connection it asks about.
pub(crate) async fn read_locks(
    control: &mut Conn,
    connection_id: u32,
) -> Result<Vec<LockRow>, mysql_async::Error> {
    let rows: Vec<Row> = control.query(lock_list_sql(connection_id)).await?;
    Ok(rows.iter().map(lock_row).collect())
}

/// True when a lock taken by `conn` shows up in the list read by `control`. A server with the
/// instrument off, or one that does not instrument this connection, shows nothing, and then no
/// statement can be judged by its locks.
pub(crate) async fn lock_list_works(conn: &mut Conn, control: &mut Conn, probe: &str) -> bool {
    let attempt = async {
        conn.query_drop(probe_sql(probe)).await?;
        let rows = read_locks(control, conn.id()).await;
        conn.query_drop("DO RELEASE_ALL_LOCKS()").await?;
        rows
    };
    match attempt.await {
        Ok(rows) => rows.iter().any(|row| {
            row.object_type == "USER LEVEL LOCK"
                && row.name.as_deref() == Some(probe)
                && row.status == "GRANTED"
        }),
        Err(_) => false,
    }
}

pub(crate) fn lock_row(row: &Row) -> LockRow {
    LockRow {
        object_type: text(row, 0),
        schema: opt_text(row, 1),
        name: opt_text(row, 2),
        lock_type: text(row, 3),
        status: text(row, 4),
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail by panicking")]
mod tests {
    use super::*;

    #[test]
    fn versions_are_read_from_the_front_of_the_string() {
        assert_eq!(parse_version("8.4.13"), Some((8, 4, 13)));
        assert_eq!(parse_version("8.0.36-0ubuntu0.22.04.1"), Some((8, 0, 36)));
        assert_eq!(parse_version("5.7.44-log"), Some((5, 7, 44)));
        assert_eq!(parse_version("8.0.mysql_aurora.3.05.2"), None);
        assert_eq!(parse_version(""), None);
        assert!((8, 0, 15) < engine::MIN_VERSION);
        assert!((8, 0, 16) >= engine::MIN_VERSION);
    }

    #[test]
    fn role_lists_come_in_the_servers_own_format() {
        assert_eq!(role_list("NONE"), Some(Vec::new()));
        assert_eq!(role_list(""), Some(Vec::new()));
        let roles = role_list("`a`@`%`,`b b`@`localhost`").expect("roles");
        assert_eq!(roles.len(), 2);
        assert_eq!(roles[1].name, "b b");
        assert_eq!(role_list("not a list"), None);
        assert_eq!(quote("a`b"), "`a``b`");
    }
}
