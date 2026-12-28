//! What an account may be used for: reading for an agent, or writing approved changes.
//!
//! # A verified reader
//!
//! An agent may only use an account that can do nothing but read. The server is asked what the
//! account, every role it is a member of (whether or not the membership is inherited), and PUBLIC
//! can do. Anything that is not on the short list of harmless rights fails the check, so a right
//! added by a newer server version, or one this code does not know, is a refusal and never a pass.
//!
//! What counts as harmless:
//! - `SELECT` on tables and columns, and on sequences (reading a sequence's state changes nothing);
//! - `USAGE` on schemas;
//! - `CONNECT` on the database, and `TEMPORARY` on it. `TEMPORARY` is a PostgreSQL default for
//!   every user. It only lets a session create temporary tables, which a read-only transaction
//!   refuses to create, and every temporary table dies with `DISCARD TEMP` after each statement.
//!   Refusing it would refuse almost every stock database for no gain.
//!
//! Rights that reach beyond tables are refused too: an explicit grant on a system function (such as
//! `pg_read_file`), a language, a foreign data wrapper or a foreign server.
//!
//! A write right of PUBLIC is told apart from one of the account, because no other account would be
//! without it. People are told where it is. An agent is not: the names may be of tables that it was
//! not given.
//!
//! Predefined roles: only `pg_read_all_data` is accepted. The others reach settings, other
//! sessions' statements, server files, programs or writes.
//!
//! # A restricted writer
//!
//! The account for approved changes is held to the same questions with a few more harmless answers:
//! it may also update rows outside the system schemas. It may add and delete some, and use the
//! sequences that number them, only where [`WriteRights`] says so. It may not own anything, create
//! anything or hold an administrative right. Functions it could call are not asked about, because
//! it never runs a caller's SQL and [`super::change`] refuses tables whose changes run a function of
//! the database's own.

use tokio_postgres::Client;

use super::code_paths;
use crate::{
    WriteRights,
    limits::{CHECK_TIMEOUT_MS, MAX_NAMED_OBJECTS},
    messages::label,
};
use std::time::Duration;

/// Why an account does not fit, in a sentence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Refusal {
    /// Names nothing of the database, so an agent may read it too.
    pub reason: &'static str,
    /// Where the rights are, with names from the database. For people only.
    places: Option<String>,
}

impl Refusal {
    pub fn for_people(&self) -> String {
        match &self.places {
            Some(places) => format!("{} {places}", self.reason),
            None => self.reason.to_owned(),
        }
    }
}

impl From<&'static str> for Refusal {
    fn from(reason: &'static str) -> Self {
        Self {
            reason,
            places: None,
        }
    }
}

/// What the check found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Verdict {
    /// An account that can do nothing but read.
    Verified,
    /// The reason is about the account, so another account could be used. A check that could not
    /// be answered is this too.
    AccountRefused(Refusal),
    /// The reason is about the database itself.
    DatabaseRefused(Refusal),
}

/// What the roles of the account allow.
enum Roles {
    /// Nothing beyond the purpose.
    Restricted,
    Refused(Refusal),
    /// PUBLIC has the right, so every account of the database has it.
    EverybodyRefused(Refusal),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Purpose {
    Read,
    Change(WriteRights),
}

impl Purpose {
    /// Rights on tables, columns and sequences outside the system schemas.
    const fn harmless_rights(self) -> &'static str {
        match self {
            Self::Read => "'SELECT'",
            Self::Change(WriteRights::UpdateRows) => "'SELECT', 'UPDATE'",
            Self::Change(WriteRights::EveryRow) => "'SELECT', 'INSERT', 'UPDATE', 'DELETE'",
        }
    }

    /// The same for sequences alone. The next number of one is taken with `USAGE`.
    const fn harmless_for_sequences(self) -> &'static str {
        match self {
            Self::Change(WriteRights::EveryRow) => "'SELECT', 'USAGE'",
            _ => "'SELECT'",
        }
    }
}

/// The one predefined role that reaches no further than either purpose.
const HARMLESS_ROLE: &str = "pg_read_all_data";

const UNCHECKED: &str = "Mirno could not check what this account can do.";

const ROLES: &str = "
WITH RECURSIVE closure(oid, via_admin) AS (
  SELECT r.oid, false FROM pg_catalog.pg_roles r WHERE r.rolname = current_user
  UNION
  SELECT m.roleid, m.admin_option
  FROM pg_catalog.pg_auth_members m JOIN closure c ON m.member = c.oid
)
SELECT r.oid::int8, r.rolname = current_user, r.rolsuper, r.rolcreaterole, r.rolcreatedb,
       r.rolreplication, r.rolbypassrls, (r.oid < 16384 AND r.rolname LIKE 'pg\\_%'), r.rolname,
       bool_or(c.via_admin)
FROM closure c JOIN pg_catalog.pg_roles r ON r.oid = c.oid
GROUP BY r.oid, r.rolname, r.rolsuper, r.rolcreaterole, r.rolcreatedb, r.rolreplication, r.rolbypassrls
";

struct Role {
    oid: u32,
    is_self: bool,
    administrative: bool,
    predefined: bool,
    harmless: bool,
    admin_option: bool,
}

#[derive(Default)]
struct Findings {
    writes: bool,
    everybody_writes: bool,
    owns: bool,
    definer: bool,
    reaches: bool,
}

/// One kind of object whose rights can change something.
struct Place {
    /// SQL for what the object is called in a sentence.
    name: &'static str,
    /// The objects, with each of their rights as a row of `a`.
    from: &'static str,
    /// Which of these rights do more than the purpose allows.
    harmful: String,
}

fn places(version: i32, purpose: Purpose) -> Vec<Place> {
    let rights = purpose.harmless_rights();
    let sequences = purpose.harmless_for_sequences();
    // In the system schemas only reading is harmless, whatever the purpose. PostgreSQL itself
    // grants PUBLIC `UPDATE` on `pg_settings`, which is `set_config` under another name; a read-only
    // transaction and the session's `SET LOCAL` settings already contain that, so it is not a finding.
    let relation = format!(
        "NOT (a.privilege_type IN ('SELECT') OR (a.privilege_type IN ({rights}) \
         OR c.relkind = 'S' AND a.privilege_type IN ({sequences})) AND c.relnamespace \
         NOT IN ('pg_catalog'::regnamespace, 'information_schema'::regnamespace))"
    );
    let mut places = vec![
        Place {
            name: "n.nspname || '.' || c.relname",
            from: "pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace, \
                   LATERAL pg_catalog.aclexplode(c.relacl) a",
            harmful: format!(
                "{relation} AND NOT (c.oid = 'pg_catalog.pg_settings'::regclass \
                 AND a.grantee = 0 AND a.privilege_type = 'UPDATE')"
            ),
        },
        Place {
            name: "n.nspname || '.' || c.relname",
            from: "pg_catalog.pg_attribute t JOIN pg_catalog.pg_class c ON c.oid = t.attrelid \
                   JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace, \
                   LATERAL pg_catalog.aclexplode(t.attacl) a",
            harmful: relation,
        },
        Place {
            name: "'the schema ' || n.nspname",
            from: "pg_catalog.pg_namespace n, LATERAL pg_catalog.aclexplode(n.nspacl) a",
            harmful: "a.privilege_type <> 'USAGE'".to_owned(),
        },
        Place {
            name: "'the database'",
            from: "pg_catalog.pg_database d, LATERAL pg_catalog.aclexplode(d.datacl) a",
            harmful: "d.datname = pg_catalog.current_database() \
                      AND a.privilege_type NOT IN ('CONNECT', 'TEMPORARY')"
                .to_owned(),
        },
        Place {
            name: "'the tablespace ' || s.spcname",
            from: "pg_catalog.pg_tablespace s, LATERAL pg_catalog.aclexplode(s.spcacl) a",
            harmful: "true".to_owned(),
        },
        Place {
            name: "'the large object ' || l.oid::text",
            from: "pg_catalog.pg_largeobject_metadata l, LATERAL pg_catalog.aclexplode(l.lomacl) a",
            harmful: "a.privilege_type <> 'SELECT'".to_owned(),
        },
    ];
    if version >= 150_000 {
        places.push(Place {
            name: "'the setting ' || p.parname",
            from: "pg_catalog.pg_parameter_acl p, LATERAL pg_catalog.aclexplode(p.paracl) a",
            harmful: "true".to_owned(),
        });
    }
    places
}

/// Whether `grantee` has a harmful right in any of the places.
fn any_right(places: &[Place], grantee: &str) -> String {
    places
        .iter()
        .map(|Place { from, harmful, .. }| {
            format!("EXISTS (SELECT 1 FROM {from} WHERE {grantee} AND {harmful})")
        })
        .collect::<Vec<_>>()
        .join(" OR ")
}

/// How many objects PUBLIC has a harmful right on, and the names of the first ones.
fn everybody_sql(version: i32, purpose: Purpose) -> String {
    let named = places(version, purpose)
        .iter()
        .map(
            |Place {
                 name,
                 from,
                 harmful,
             }| {
                format!(
                    "SELECT ({name})::text AS name FROM {from} WHERE a.grantee = 0 AND {harmful}"
                )
            },
        )
        .collect::<Vec<_>>()
        .join(" UNION ");
    format!(
        "SELECT o.name, pg_catalog.count(*) OVER () FROM ({named}) o ORDER BY o.name LIMIT {MAX_NAMED_OBJECTS}"
    )
}

fn scan_sql(version: i32, purpose: Purpose) -> String {
    let places = places(version, purpose);
    let own = any_right(&places, "a.grantee = ANY($1::oid[])");
    let everybody = any_right(&places, "a.grantee = 0");
    format!(
        "SELECT ({own}) AS writes,
         EXISTS (SELECT 1 FROM pg_catalog.pg_shdepend d
                 WHERE d.refclassid = 'pg_catalog.pg_authid'::regclass AND d.refobjid = ANY($1::oid[])
                   AND d.deptype = 'o'
                   AND d.dbid IN (0, (SELECT o.oid FROM pg_catalog.pg_database o WHERE o.datname = pg_catalog.current_database()))) AS owns,
         EXISTS (SELECT 1 FROM pg_catalog.pg_proc p JOIN pg_catalog.pg_namespace n ON n.oid = p.pronamespace
                 WHERE p.prosecdef AND n.nspname NOT IN ('pg_catalog', 'information_schema')
                   AND n.nspname !~ '^pg_toast'
                   AND EXISTS (SELECT 1 FROM unnest($1::oid[]) r(oid)
                               WHERE pg_catalog.has_function_privilege(r.oid, p.oid, 'EXECUTE'))) AS definer,
         (EXISTS (SELECT 1 FROM pg_catalog.pg_proc p JOIN pg_catalog.pg_namespace n ON n.oid = p.pronamespace,
                         LATERAL pg_catalog.aclexplode(p.proacl) a
                  WHERE n.nspname IN ('pg_catalog', 'information_schema')
                    AND (a.grantee = ANY($1::oid[]) OR a.grantee = 0))
          OR EXISTS (SELECT 1 FROM pg_catalog.pg_language l, LATERAL pg_catalog.aclexplode(l.lanacl) a
                     WHERE a.grantee = ANY($1::oid[]) OR a.grantee = 0)
          OR EXISTS (SELECT 1 FROM pg_catalog.pg_foreign_data_wrapper w, LATERAL pg_catalog.aclexplode(w.fdwacl) a
                     WHERE a.grantee = ANY($1::oid[]) OR a.grantee = 0)
          OR EXISTS (SELECT 1 FROM pg_catalog.pg_foreign_server v, LATERAL pg_catalog.aclexplode(v.srvacl) a
                     WHERE a.grantee = ANY($1::oid[]) OR a.grantee = 0)) AS reaches,
         ({everybody}) AS everybody_writes"
    )
}

async fn ask<T>(
    work: impl std::future::Future<Output = Result<T, tokio_postgres::Error>>,
) -> Option<T> {
    tokio::time::timeout(Duration::from_millis(CHECK_TIMEOUT_MS), work)
        .await
        .ok()?
        .ok()
}

async fn scan(client: &Client, version: i32, purpose: Purpose, roles: &[u32]) -> Option<Findings> {
    let roles = roles.to_vec();
    let row = ask(client.query_one(scan_sql(version, purpose).as_str(), &[&roles])).await?;
    Some(Findings {
        writes: row.try_get::<_, Option<bool>>(0).ok()?.unwrap_or(true),
        owns: row.try_get::<_, Option<bool>>(1).ok()?.unwrap_or(true),
        definer: row.try_get::<_, Option<bool>>(2).ok()?.unwrap_or(true),
        reaches: row.try_get::<_, Option<bool>>(3).ok()?.unwrap_or(true),
        everybody_writes: row.try_get::<_, Option<bool>>(4).ok()?.unwrap_or(true),
    })
}

/// Where PUBLIC has the rights. Without an answer the refusal stands and names nothing.
async fn everybody(client: &Client, version: i32, purpose: Purpose) -> Refusal {
    let rows = ask(client.query(everybody_sql(version, purpose).as_str(), &[])).await;
    let names: Option<Vec<String>> = rows
        .iter()
        .flatten()
        .map(|row| row.try_get(0).ok())
        .collect();
    let total = rows
        .iter()
        .flatten()
        .next()
        .and_then(|row| usize::try_from(row.try_get::<_, i64>(1).ok()?).ok());
    Refusal {
        reason: match purpose {
            Purpose::Read => "Everybody can change data in this database.",
            Purpose::Change(WriteRights::UpdateRows) => {
                "Everybody can do more than read and update rows in this database."
            }
            Purpose::Change(WriteRights::EveryRow) => {
                "Everybody can do more than read and change rows in this database."
            }
        },
        places: names
            .zip(total)
            .and_then(|(names, total)| where_public_writes(&names, total)),
    }
}

fn where_public_writes(names: &[String], total: usize) -> Option<String> {
    let mut parts: Vec<String> = names.iter().map(|name| label(name)).collect();
    let more = total.saturating_sub(parts.len());
    if more > 0 {
        parts.push(format!("{more} more"));
    }
    let last = parts.pop()?;
    let list = if parts.is_empty() {
        last
    } else {
        format!("{} and {last}", parts.join(", "))
    };
    Some(format!("PUBLIC has write rights on {list}."))
}

fn reason(findings: &Findings, purpose: Purpose, borrowed: bool) -> Option<&'static str> {
    let pick = |own: &'static str, other: &'static str| Some(if borrowed { other } else { own });
    if findings.writes {
        match purpose {
            Purpose::Read => pick(
                "This account can change data.",
                "A role this account belongs to can change data.",
            ),
            Purpose::Change(WriteRights::UpdateRows) => pick(
                "This account can do more than read and update rows.",
                "A role this account belongs to can do more than read and update rows.",
            ),
            Purpose::Change(WriteRights::EveryRow) => pick(
                "This account can do more than read and change rows.",
                "A role this account belongs to can do more than read and change rows.",
            ),
        }
    } else if findings.owns {
        pick(
            "This account owns objects in the database.",
            "A role this account belongs to owns objects in the database.",
        )
    } else if purpose != Purpose::Read {
        None
    } else if findings.definer {
        pick(
            "This account can run functions that use another account's rights.",
            "A role this account belongs to can run functions that use another account's rights.",
        )
    } else if findings.reaches {
        pick(
            "This account can use functions or servers that reach beyond reading tables.",
            "A role this account belongs to can use functions or servers that reach beyond reading tables.",
        )
    } else {
        None
    }
}

/// Asks the server what the connected account can do. Never fails: a question that cannot be
/// answered is a verdict with a reason.
pub(super) async fn verify(client: &Client, version: i32, schema: &str) -> Verdict {
    match run(client, version, Purpose::Read).await {
        Some(Roles::Restricted) => match code_paths(client, schema).await {
            Some(true) => Verdict::DatabaseRefused(code_paths::REASON.into()),
            Some(false) => Verdict::Verified,
            None => Verdict::AccountRefused(UNCHECKED.into()),
        },
        Some(Roles::Refused(refusal)) => Verdict::AccountRefused(refusal),
        Some(Roles::EverybodyRefused(refusal)) => Verdict::DatabaseRefused(refusal),
        None => Verdict::AccountRefused(UNCHECKED.into()),
    }
}

/// Whether the connected account may write approved changes, or why not.
pub(super) async fn verify_writer(
    client: &Client,
    version: i32,
    rights: WriteRights,
) -> Result<(), Refusal> {
    match run(client, version, Purpose::Change(rights)).await {
        Some(Roles::Restricted) => Ok(()),
        Some(Roles::Refused(refusal) | Roles::EverybodyRefused(refusal)) => Err(refusal),
        None => Err(UNCHECKED.into()),
    }
}

/// Whether the database has code that runs on a plain read. See [`code_paths`].
async fn code_paths(client: &Client, schema: &str) -> Option<bool> {
    let sql = format!("SELECT {}", code_paths::expression("$1::text"));
    let row = ask(client.query_one(sql.as_str(), &[&schema])).await?;
    Some(row.try_get::<_, Option<bool>>(0).ok()?.unwrap_or(true))
}

async fn run(client: &Client, version: i32, purpose: Purpose) -> Option<Roles> {
    let rows = ask(client.query(ROLES, &[])).await?;
    let mut roles = Vec::with_capacity(rows.len());
    for row in &rows {
        let name: String = row.try_get(8).ok()?;
        let predefined: bool = row.try_get(7).ok()?;
        roles.push(Role {
            oid: u32::try_from(row.try_get::<_, i64>(0).ok()?).ok()?,
            is_self: row.try_get(1).ok()?,
            administrative: [2, 3, 4, 5, 6]
                .iter()
                .any(|i| row.try_get::<_, bool>(*i).unwrap_or(true)),
            predefined,
            harmless: name == HARMLESS_ROLE,
            admin_option: row.try_get::<_, Option<bool>>(9).ok()?.unwrap_or(true),
        });
    }
    if !roles.iter().any(|r| r.is_self) {
        return None;
    }
    for role in &roles {
        if role.administrative {
            return Some(Roles::Refused(
                (if role.is_self {
                    "This account has administrative rights."
                } else {
                    "A role this account belongs to has administrative rights."
                })
                .into(),
            ));
        }
        if role.predefined && !role.harmless {
            return Some(Roles::Refused((match purpose {
                Purpose::Read => {
                    "This account belongs to a built-in role that reaches beyond reading tables."
                }
                Purpose::Change(_) => {
                    "This account belongs to a built-in role that reaches beyond changing rows."
                }
            }).into()));
        }
        if role.admin_option && !role.is_self {
            return Some(Roles::Refused(
                "This account can hand a role it belongs to on to other accounts.".into(),
            ));
        }
    }
    let own: Vec<u32> = roles.iter().filter(|r| r.is_self).map(|r| r.oid).collect();
    let others: Vec<u32> = roles.iter().filter(|r| !r.is_self).map(|r| r.oid).collect();
    let found = scan(client, version, purpose, &own).await?;
    // A right of its own comes first: there another account helps.
    if found.everybody_writes && !found.writes {
        return Some(Roles::EverybodyRefused(
            everybody(client, version, purpose).await,
        ));
    }
    if let Some(reason) = reason(&found, purpose, false) {
        return Some(Roles::Refused(reason.into()));
    }
    if !others.is_empty()
        && let Some(reason) = reason(
            &scan(client, version, purpose, &others).await?,
            purpose,
            true,
        )
    {
        return Some(Roles::Refused(reason.into()));
    }
    Some(Roles::Restricted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scan_knows_parameters_only_where_the_server_has_them() {
        for purpose in [
            Purpose::Read,
            Purpose::Change(WriteRights::UpdateRows),
            Purpose::Change(WriteRights::EveryRow),
        ] {
            assert!(!scan_sql(140_000, purpose).contains("pg_parameter_acl"));
            assert!(!scan_sql(140_009, purpose).contains("pg_parameter_acl"));
            assert!(scan_sql(150_000, purpose).contains("pg_parameter_acl"));
            assert!(scan_sql(180_000, purpose).contains("pg_parameter_acl"));
        }
    }

    #[test]
    fn a_right_that_is_not_listed_as_harmless_is_a_finding() {
        let sql = scan_sql(180_000, Purpose::Read);
        // Relations, columns, schemas, the database and large objects are all compared against an
        // allow list, so a privilege added by a later release is refused.
        assert!(
            sql.contains("NOT (a.privilege_type IN ('SELECT') OR (a.privilege_type IN ('SELECT') ")
        );
        // Both questions are asked in every place: for the account, and for PUBLIC.
        for place in places(180_000, Purpose::Read) {
            let harmful = &place.harmful;
            let public = format!("a.grantee = 0 AND {harmful}");
            assert!(sql.contains(&format!("a.grantee = ANY($1::oid[]) AND {harmful}")));
            assert!(sql.contains(&public));
            assert!(everybody_sql(180_000, Purpose::Read).contains(&public));
        }
        assert!(!sql.contains("'INSERT'"));
        let updates = scan_sql(180_000, Purpose::Change(WriteRights::UpdateRows));
        assert!(!updates.contains("'INSERT'") && !updates.contains("'SELECT', 'USAGE'"));
        assert!(sql.contains("a.privilege_type <> 'USAGE'"));
        assert!(sql.contains("NOT IN ('CONNECT', 'TEMPORARY')"));
    }

    #[test]
    fn the_places_of_public_are_a_sentence() {
        let say = |names: &[&str], total| {
            let names: Vec<String> = names.iter().map(|&name| name.to_owned()).collect();
            where_public_writes(&names, total)
        };
        assert_eq!(say(&[], 0), None);
        assert_eq!(
            say(&["the schema public"], 1).as_deref(),
            Some("PUBLIC has write rights on the schema public.")
        );
        assert_eq!(
            say(&["app.a", "app.b"], 2).as_deref(),
            Some("PUBLIC has write rights on app.a and app.b.")
        );
        assert_eq!(
            say(&["app.a", "app.b", "app.c"], 20).as_deref(),
            Some("PUBLIC has write rights on app.a, app.b, app.c and 17 more.")
        );
        // A name cannot start a line of its own.
        assert_eq!(
            say(&["app.a\nb"], 1).as_deref(),
            Some("PUBLIC has write rights on app.ab.")
        );
    }
}
