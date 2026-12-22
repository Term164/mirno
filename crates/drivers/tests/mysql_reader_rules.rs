//! A verified reader is an account that can only read. Each rule is proved with an account that
//! breaks that rule and nothing else.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]

mod common;
mod my_support;

use common::run;
use mirno_contracts::{Capability, ErrorCode};
use mirno_drivers::SessionRole;
use my_support::*;

struct Case {
    name: &'static str,
    /// Statements run by the admin after the baseline grants, `{db}` and `{user}` filled in.
    extra: &'static [&'static str],
    reason: &'static str,
}

const CASES: &[Case] = &[
    Case {
        name: "insert",
        extra: &["GRANT INSERT ON `{db}`.* TO '{user}'@'%'"],
        reason: "change data",
    },
    Case {
        name: "column level update",
        extra: &["GRANT UPDATE (name) ON `{db}`.t TO '{user}'@'%'"],
        reason: "change data",
    },
    Case {
        name: "create view",
        extra: &["GRANT CREATE VIEW ON `{db}`.* TO '{user}'@'%'"],
        reason: "change data",
    },
    Case {
        name: "lock tables",
        extra: &["GRANT LOCK TABLES ON `{db}`.* TO '{user}'@'%'"],
        reason: "change data",
    },
    Case {
        name: "grant option",
        extra: &["GRANT SELECT ON `{db}`.* TO '{user}'@'%' WITH GRANT OPTION"],
        reason: "pass its rights on",
    },
    Case {
        name: "execute",
        extra: &["GRANT EXECUTE ON `{db}`.* TO '{user}'@'%'"],
        reason: "run stored code",
    },
    Case {
        name: "select everywhere",
        extra: &["GRANT SELECT ON *.* TO '{user}'@'%'"],
        reason: "every database",
    },
    Case {
        name: "select on the server schemas",
        extra: &["GRANT SELECT ON mysql.* TO '{user}'@'%'"],
        reason: "server's own schemas",
    },
    Case {
        name: "select on one system table",
        extra: &["GRANT SELECT ON mysql.user TO '{user}'@'%'"],
        reason: "server's own schemas",
    },
    Case {
        name: "select on a wildcard that includes system schemas",
        extra: &["GRANT SELECT ON `%`.* TO '{user}'@'%'"],
        reason: "server's own schemas",
    },
    Case {
        name: "select on information_schema tables of the performance schema",
        extra: &["GRANT SELECT ON performance_schema.threads TO '{user}'@'%'"],
        reason: "server's own schemas",
    },
    Case {
        name: "select on an escaped system schema name",
        extra: &["GRANT SELECT ON `performance\\_schema`.* TO '{user}'@'%'"],
        reason: "server's own schemas",
    },
    Case {
        name: "select on an escaped system schema name, upper case",
        extra: &["GRANT SELECT ON `INFORMATION\\_SCHEMA`.* TO '{user}'@'%'"],
        reason: "server's own schemas",
    },
    Case {
        name: "file",
        extra: &["GRANT FILE ON *.* TO '{user}'@'%'"],
        reason: "administrative",
    },
    Case {
        name: "process",
        extra: &["GRANT PROCESS ON *.* TO '{user}'@'%'"],
        reason: "administrative",
    },
    Case {
        name: "dynamic privilege",
        extra: &["GRANT SYSTEM_VARIABLES_ADMIN ON *.* TO '{user}'@'%'"],
        reason: "administrative",
    },
    Case {
        name: "dynamic privilege to read variables",
        extra: &["GRANT SYSTEM_USER ON *.* TO '{user}'@'%'"],
        reason: "administrative",
    },
    Case {
        name: "a role with insert, granted but not active",
        extra: &[
            "CREATE ROLE '{user}_r'",
            "GRANT INSERT ON `{db}`.* TO '{user}_r'",
            "GRANT '{user}_r' TO '{user}'@'%'",
        ],
        reason: "change data",
    },
    Case {
        name: "a role with insert, made the default role",
        extra: &[
            "CREATE ROLE '{user}_r'",
            "GRANT INSERT ON `{db}`.* TO '{user}_r'",
            "GRANT '{user}_r' TO '{user}'@'%'",
            "SET DEFAULT ROLE '{user}_r' TO '{user}'@'%'",
        ],
        reason: "change data",
    },
];

fn cleanup_roles(extra: &[&str]) -> bool {
    extra.iter().any(|s| s.starts_with("CREATE ROLE"))
}

async fn account_with(extra: &[&str]) -> Scratch {
    let scratch = Scratch::with("CREATE TABLE t (id INT PRIMARY KEY, name TEXT)").await;
    for statement in extra {
        scratch.grant(statement).await;
    }
    scratch
}

async fn drop_roles(scratch: &Scratch) {
    let mut admin = admin().await;
    use mysql_async::prelude::Queryable;
    let _ = admin
        .query_drop(format!("DROP ROLE IF EXISTS '{}_r'", scratch.login.user))
        .await;
    let _ = admin.disconnect().await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn every_broken_rule_fails_an_agent_connection_and_disables_safe_reads_elsewhere() {
    for case in CASES {
        let scratch = account_with(case.extra).await;
        let error = match scratch.open(SessionRole::AgentReader).await {
            Ok(_) => panic!("{}: agent connection accepted", case.name),
            Err(error) => error,
        };
        assert_eq!(error.code, ErrorCode::CapabilityDisabled, "{}", case.name);
        assert!(
            error.message.contains(case.reason),
            "{}: {}",
            case.name,
            error.message
        );
        assert!(
            !error.message.contains(&scratch.login.user),
            "{}",
            case.name
        );
        assert!(!error.message.contains(&scratch.database), "{}", case.name);

        for role in [SessionRole::Console, SessionRole::Metadata] {
            let session = scratch.open(role).await.expect(case.name);
            match session.capabilities().safe_reads {
                Capability::Disabled { reason } => {
                    assert!(reason.contains(case.reason), "{}: {reason}", case.name);
                }
                Capability::Available => panic!("{}: safe reads stay available", case.name),
            }
        }
        if cleanup_roles(case.extra) {
            drop_roles(&scratch).await;
        }
        scratch.cleanup().await;
    }
}

#[tokio::test]
#[ignore = "needs a server"]
async fn without_the_lock_list_right_an_agent_connection_is_refused() {
    let scratch = Scratch::bare().await;
    scratch
        .admin_script("CREATE TABLE t (id INT PRIMARY KEY)")
        .await;
    scratch
        .grant("GRANT SELECT ON `{db}`.* TO '{user}'@'%'")
        .await;
    let error = match scratch.open(SessionRole::AgentReader).await {
        Ok(_) => panic!("accepted"),
        Err(error) => error,
    };
    assert_eq!(error.code, ErrorCode::CapabilityDisabled);
    assert!(error.message.contains("lock list"), "{}", error.message);
    let console = scratch.open(SessionRole::Console).await.expect("console");
    assert!(!console.capabilities().safe_reads.is_available());
    scratch.cleanup().await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn the_allowed_shapes_of_rights_all_pass() {
    for extra in [
        vec!["GRANT SELECT ON `{db}`.* TO '{user}'@'%'"],
        vec![
            "GRANT SELECT (id) ON `{db}`.t TO '{user}'@'%'",
            "GRANT SELECT ON `{db}`.u TO '{user}'@'%'",
        ],
        vec![
            "GRANT SELECT ON `{db}`.* TO '{user}'@'%'",
            "GRANT USAGE ON *.* TO '{user}'@'%'",
        ],
    ] {
        let scratch = Scratch::bare().await;
        scratch
            .admin_script("CREATE TABLE t (id INT PRIMARY KEY, name TEXT);;CREATE TABLE u (x INT)")
            .await;
        scratch
            .grant("GRANT SELECT ON performance_schema.metadata_locks TO '{user}'@'%'")
            .await;
        for statement in &extra {
            scratch.grant(statement).await;
        }
        let mut session = scratch.agent().await;
        assert!(session.capabilities().safe_reads.is_available());
        run(session.as_mut(), "SELECT 1 FROM u LIMIT 1")
            .await
            .expect("read");
        drop(session);
        scratch.cleanup().await;
    }
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_role_that_only_reads_is_fine_and_its_rights_count() {
    let scratch = Scratch::bare().await;
    scratch
        .admin_script("CREATE TABLE t (id INT PRIMARY KEY)")
        .await;
    scratch
        .grant("GRANT SELECT ON performance_schema.metadata_locks TO '{user}'@'%'")
        .await;
    scratch.grant("CREATE ROLE '{user}_r'").await;
    scratch
        .grant("GRANT SELECT ON `{db}`.* TO '{user}_r'")
        .await;
    scratch.grant("GRANT '{user}_r' TO '{user}'@'%'").await;
    scratch
        .grant("SET DEFAULT ROLE '{user}_r' TO '{user}'@'%'")
        .await;
    let mut session = scratch.agent().await;
    run(session.as_mut(), "SELECT COUNT(*) FROM t")
        .await
        .expect("read");
    drop(session);
    drop_roles(&scratch).await;
    scratch.cleanup().await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn the_shipped_readers_are_verified() {
    for database in servers().mysql.readers.keys() {
        let session = fixture(database).await;
        assert!(
            session.capabilities().safe_reads.is_available(),
            "{database}"
        );
    }
}
