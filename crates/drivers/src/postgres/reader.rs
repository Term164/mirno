//! Is this account a verified reader?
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
//! Predefined roles: only `pg_read_all_data` is accepted. The others reach settings, other
//! sessions' statements, server files, programs or writes.

use tokio_postgres::Client;

use super::limits;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Verdict {
    /// `None` for a verified reader. Otherwise the reason, as a sentence for people.
    pub reason: Option<&'static str>,
    /// True when the reason is about the account, so another account could be used. False when it
    /// is about the database itself.
    pub account: bool,
}

const UNCHECKED: &str = "Mirno could not check what this account can do.";

const CODE_PATHS: &str = "This database has operators or casts that run functions of its own.";

/// Operators and casts call a function without its name appearing in the statement, so the SQL
/// check cannot see which one. An operator can only be used when it is in a schema on the search
/// path, which is `pg_catalog` and the connection's schema. A cast applies between types whatever
/// schema its function is in, and which statement uses it depends on the types, so no narrower
/// answer than the whole database is certain. Members of an extension are left out: installing one
/// needs rights that an agent's account must not have. So are functions the server wrote itself for a
/// type, such as the cast from a range type to its multirange type.
fn code_paths_sql() -> String {
    let member = |class: &str, alias: &str, kinds: &str| {
        format!(
            "EXISTS (SELECT 1 FROM pg_catalog.pg_depend d WHERE d.classid = '{class}'::pg_catalog.regclass \
             AND d.objid = {alias}.oid AND d.deptype IN ({kinds}))"
        )
    };
    format!(
        "SELECT \
         EXISTS (SELECT 1 FROM pg_catalog.pg_operator o \
                 JOIN pg_catalog.pg_namespace s ON s.oid = o.oprnamespace \
                 JOIN pg_catalog.pg_proc p ON p.oid = o.oprcode \
                 JOIN pg_catalog.pg_namespace f ON f.oid = p.pronamespace \
                 WHERE s.nspname = $1::text AND f.nspname NOT IN ('pg_catalog', 'information_schema') \
                   AND NOT {} AND NOT {}), \
         EXISTS (SELECT 1 FROM pg_catalog.pg_cast c \
                 JOIN pg_catalog.pg_proc p ON p.oid = c.castfunc \
                 JOIN pg_catalog.pg_namespace f ON f.oid = p.pronamespace \
                 WHERE f.nspname NOT IN ('pg_catalog', 'information_schema') \
                   AND NOT {} AND NOT {})",
        member("pg_operator", "o", "'e'"),
        member("pg_proc", "p", "'e', 'i'"),
        member("pg_cast", "c", "'e'"),
        member("pg_proc", "p", "'e', 'i'"),
    )
}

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

/// Predefined roles that only read.
const HARMLESS_PREDEFINED: &[&str] = &["pg_read_all_data"];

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
    owns: bool,
    definer: bool,
    reaches: bool,
}

fn scan_sql(version: i32) -> String {
    // Each clause is one way to change something. `a.grantee = 0` is PUBLIC. PostgreSQL itself
    // grants PUBLIC `UPDATE` on `pg_settings`, which is `set_config` under another name; a read-only
    // transaction and the session's `SET LOCAL` settings already contain that, so it is not a finding.
    let mut clauses = [
        "EXISTS (SELECT 1 FROM pg_catalog.pg_class c, LATERAL pg_catalog.aclexplode(c.relacl) a \
         WHERE (a.grantee = ANY($1::oid[]) OR a.grantee = 0) AND a.privilege_type <> 'SELECT' \
         AND NOT (c.oid = 'pg_catalog.pg_settings'::regclass AND a.grantee = 0 AND a.privilege_type = 'UPDATE'))",
        "EXISTS (SELECT 1 FROM pg_catalog.pg_attribute t, LATERAL pg_catalog.aclexplode(t.attacl) a \
         WHERE (a.grantee = ANY($1::oid[]) OR a.grantee = 0) AND a.privilege_type <> 'SELECT')",
        "EXISTS (SELECT 1 FROM pg_catalog.pg_namespace n, LATERAL pg_catalog.aclexplode(n.nspacl) a \
         WHERE (a.grantee = ANY($1::oid[]) OR a.grantee = 0) AND a.privilege_type <> 'USAGE')",
        "EXISTS (SELECT 1 FROM pg_catalog.pg_database d, LATERAL pg_catalog.aclexplode(d.datacl) a \
         WHERE d.datname = pg_catalog.current_database() \
         AND (a.grantee = ANY($1::oid[]) OR a.grantee = 0) \
         AND a.privilege_type NOT IN ('CONNECT', 'TEMPORARY'))",
        "EXISTS (SELECT 1 FROM pg_catalog.pg_tablespace s, LATERAL pg_catalog.aclexplode(s.spcacl) a \
         WHERE (a.grantee = ANY($1::oid[]) OR a.grantee = 0))",
        "EXISTS (SELECT 1 FROM pg_catalog.pg_largeobject_metadata l, LATERAL pg_catalog.aclexplode(l.lomacl) a \
         WHERE (a.grantee = ANY($1::oid[]) OR a.grantee = 0) AND a.privilege_type <> 'SELECT')",
    ]
    .join(" OR ");
    if version >= 150_000 {
        clauses.push_str(
            " OR EXISTS (SELECT 1 FROM pg_catalog.pg_parameter_acl p, LATERAL pg_catalog.aclexplode(p.paracl) a \
             WHERE (a.grantee = ANY($1::oid[]) OR a.grantee = 0))",
        );
    }
    format!(
        "SELECT ({clauses}) AS writes,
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
                     WHERE a.grantee = ANY($1::oid[]) OR a.grantee = 0)) AS reaches"
    )
}

async fn ask<T>(
    work: impl std::future::Future<Output = Result<T, tokio_postgres::Error>>,
) -> Option<T> {
    tokio::time::timeout(Duration::from_millis(limits::CHECK_TIMEOUT_MS), work)
        .await
        .ok()?
        .ok()
}

async fn scan(client: &Client, version: i32, roles: &[u32]) -> Option<Findings> {
    let roles = roles.to_vec();
    let row = ask(client.query_one(scan_sql(version).as_str(), &[&roles])).await?;
    Some(Findings {
        writes: row.try_get::<_, Option<bool>>(0).ok()?.unwrap_or(true),
        owns: row.try_get::<_, Option<bool>>(1).ok()?.unwrap_or(true),
        definer: row.try_get::<_, Option<bool>>(2).ok()?.unwrap_or(true),
        reaches: row.try_get::<_, Option<bool>>(3).ok()?.unwrap_or(true),
    })
}

fn reason(findings: &Findings, borrowed: bool) -> Option<&'static str> {
    let pick = |own: &'static str, other: &'static str| Some(if borrowed { other } else { own });
    if findings.writes {
        pick(
            "This account can change data.",
            "A role this account belongs to can change data.",
        )
    } else if findings.owns {
        pick(
            "This account owns objects in the database.",
            "A role this account belongs to owns objects in the database.",
        )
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
    match run(client, version).await {
        Some(None) => match code_paths(client, schema).await {
            Some(true) => Verdict {
                reason: Some(CODE_PATHS),
                account: false,
            },
            Some(false) => Verdict {
                reason: None,
                account: true,
            },
            None => Verdict {
                reason: Some(UNCHECKED),
                account: true,
            },
        },
        Some(reason) => Verdict {
            reason,
            account: true,
        },
        None => Verdict {
            reason: Some(UNCHECKED),
            account: true,
        },
    }
}

/// Whether an operator on the search path or any cast runs a function that is not built in.
async fn code_paths(client: &Client, schema: &str) -> Option<bool> {
    let row = ask(client.query_one(code_paths_sql().as_str(), &[&schema])).await?;
    let operators = row.try_get::<_, Option<bool>>(0).ok()?.unwrap_or(true);
    let casts = row.try_get::<_, Option<bool>>(1).ok()?.unwrap_or(true);
    Some(operators || casts)
}

async fn run(client: &Client, version: i32) -> Option<Option<&'static str>> {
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
            harmless: HARMLESS_PREDEFINED.contains(&name.as_str()),
            admin_option: row.try_get::<_, Option<bool>>(9).ok()?.unwrap_or(true),
        });
    }
    if !roles.iter().any(|r| r.is_self) {
        return None;
    }
    for role in &roles {
        if role.administrative {
            return Some(Some(if role.is_self {
                "This account has administrative rights."
            } else {
                "A role this account belongs to has administrative rights."
            }));
        }
        if role.predefined && !role.harmless {
            return Some(Some(
                "This account belongs to a built-in role that reaches beyond reading tables.",
            ));
        }
        if role.admin_option && !role.is_self {
            return Some(Some(
                "This account can hand a role it belongs to on to other accounts.",
            ));
        }
    }
    let own: Vec<u32> = roles.iter().filter(|r| r.is_self).map(|r| r.oid).collect();
    let others: Vec<u32> = roles.iter().filter(|r| !r.is_self).map(|r| r.oid).collect();
    if let Some(reason) = reason(&scan(client, version, &own).await?, false) {
        return Some(Some(reason));
    }
    if !others.is_empty()
        && let Some(reason) = reason(&scan(client, version, &others).await?, true)
    {
        return Some(Some(reason));
    }
    Some(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scan_knows_parameters_only_where_the_server_has_them() {
        assert!(!scan_sql(140_000).contains("pg_parameter_acl"));
        assert!(!scan_sql(140_009).contains("pg_parameter_acl"));
        assert!(scan_sql(150_000).contains("pg_parameter_acl"));
        assert!(scan_sql(180_000).contains("pg_parameter_acl"));
    }

    #[test]
    fn a_right_that_is_not_listed_as_harmless_is_a_finding() {
        let sql = scan_sql(180_000);
        // Relations, columns, schemas, the database and large objects are all compared against an
        // allow list, so a privilege added by a later release is refused.
        assert!(sql.contains("a.privilege_type <> 'SELECT'"));
        assert!(sql.contains("a.privilege_type <> 'USAGE'"));
        assert!(sql.contains("NOT IN ('CONNECT', 'TEMPORARY')"));
    }
}
