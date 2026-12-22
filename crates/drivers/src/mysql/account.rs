//! What the driver asks the server when it connects: which server this is, what the account can
//! do, and whether the lock list works.

use super::errors::{Phase, map};
use super::grants::{Line, Rights, Violation, assess, parse_line};
use super::guard::engine;
use super::locks::{LockRow, lock_list_sql, probe_sql};
use super::names::Names;
use super::rows::{opt_text, opt_uint, text};
use crate::DriverError;
use mirno_contracts::ErrorCode;
use mysql_async::{Conn, Row, prelude::Queryable};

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
) -> Result<(Rights, Option<Violation>), mysql_async::Error> {
    let roles_row: Option<Row> = conn
        .query_first("SELECT CURRENT_ROLE(), @@global.mandatory_roles, @@global.partial_revokes")
        .await?;
    let (active_roles, mandatory_roles, partial_revokes) = roles_row.map_or_else(
        || (String::new(), String::new(), None),
        |row| {
            (
                opt_text(&row, 0).unwrap_or_default(),
                opt_text(&row, 1).unwrap_or_default(),
                opt_uint(&row, 2).map(|value| value != 0),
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
