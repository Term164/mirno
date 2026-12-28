//! Which accounts count as verified readers. Each case breaks exactly one rule, and the same
//! account must pass once the right is taken away.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]

mod common;
mod pg_support;

use mirno_contracts::{Capability, ErrorCode};
use mirno_drivers::SessionRole;
use pg_support::*;

const SETUP: &str = r"
CREATE SCHEMA app;
CREATE TABLE app.t (id integer PRIMARY KEY, v text);
INSERT INTO app.t VALUES (1, 'a');
CREATE SEQUENCE app.s;
CREATE FUNCTION app.plain() RETURNS integer LANGUAGE sql AS 'SELECT 1';
CREATE FUNCTION app.definer() RETURNS integer LANGUAGE sql SECURITY DEFINER AS 'SELECT 1';
REVOKE EXECUTE ON FUNCTION app.definer() FROM PUBLIC;
GRANT USAGE ON SCHEMA app TO {reader};
GRANT SELECT ON app.t TO {reader};
";

struct Case {
    name: &'static str,
    options: &'static str,
    /// Run as the administrator once the account exists. `{role}` is the account.
    grant: &'static str,
    /// Run as the administrator to take the right away again.
    revoke: &'static str,
    /// A phrase the reason must contain. `None` means a verified reader.
    reason: Option<&'static str>,
}

const fn case(
    name: &'static str,
    options: &'static str,
    grant: &'static str,
    revoke: &'static str,
    reason: Option<&'static str>,
) -> Case {
    Case {
        name,
        options,
        grant,
        revoke,
        reason,
    }
}

const BASE: &str = "GRANT USAGE ON SCHEMA app TO {role}; GRANT SELECT ON app.t TO {role};";

fn cases() -> Vec<Case> {
    let writes = Some("can change data");
    let owns = Some("owns objects");
    vec![
        case("plain reader", "", "", "", None),
        case(
            "sequence read",
            "",
            "GRANT SELECT ON SEQUENCE app.s TO {role}",
            "",
            None,
        ),
        case(
            "function it may run",
            "",
            "GRANT EXECUTE ON FUNCTION app.plain() TO {role}",
            "",
            None,
        ),
        case(
            "pg_read_all_data",
            "",
            "GRANT pg_read_all_data TO {role}",
            "",
            None,
        ),
        case(
            "column select",
            "",
            "GRANT SELECT (id) ON app.t TO {role}",
            "",
            None,
        ),
        case(
            "superuser",
            "SUPERUSER",
            "",
            "ALTER ROLE {role} NOSUPERUSER",
            Some("administrative"),
        ),
        case(
            "createrole",
            "CREATEROLE",
            "",
            "ALTER ROLE {role} NOCREATEROLE",
            Some("administrative"),
        ),
        case(
            "createdb",
            "CREATEDB",
            "",
            "ALTER ROLE {role} NOCREATEDB",
            Some("administrative"),
        ),
        case(
            "replication",
            "REPLICATION",
            "",
            "ALTER ROLE {role} NOREPLICATION",
            Some("administrative"),
        ),
        case(
            "bypassrls",
            "BYPASSRLS",
            "",
            "ALTER ROLE {role} NOBYPASSRLS",
            Some("administrative"),
        ),
        case(
            "pg_monitor",
            "",
            "GRANT pg_monitor TO {role}",
            "REVOKE pg_monitor FROM {role}",
            Some("built-in role"),
        ),
        case(
            "pg_write_all_data",
            "",
            "GRANT pg_write_all_data TO {role}",
            "REVOKE pg_write_all_data FROM {role}",
            Some("built-in role"),
        ),
        case(
            "pg_read_server_files",
            "",
            "GRANT pg_read_server_files TO {role}",
            "REVOKE pg_read_server_files FROM {role}",
            Some("built-in role"),
        ),
        case(
            "pg_signal_backend",
            "",
            "GRANT pg_signal_backend TO {role}",
            "REVOKE pg_signal_backend FROM {role}",
            Some("built-in role"),
        ),
        case(
            "insert",
            "",
            "GRANT INSERT ON app.t TO {role}",
            "REVOKE INSERT ON app.t FROM {role}",
            writes,
        ),
        case(
            "update",
            "",
            "GRANT UPDATE ON app.t TO {role}",
            "REVOKE UPDATE ON app.t FROM {role}",
            writes,
        ),
        case(
            "delete",
            "",
            "GRANT DELETE ON app.t TO {role}",
            "REVOKE DELETE ON app.t FROM {role}",
            writes,
        ),
        case(
            "truncate",
            "",
            "GRANT TRUNCATE ON app.t TO {role}",
            "REVOKE TRUNCATE ON app.t FROM {role}",
            writes,
        ),
        case(
            "references",
            "",
            "GRANT REFERENCES ON app.t TO {role}",
            "REVOKE REFERENCES ON app.t FROM {role}",
            writes,
        ),
        case(
            "trigger",
            "",
            "GRANT TRIGGER ON app.t TO {role}",
            "REVOKE TRIGGER ON app.t FROM {role}",
            writes,
        ),
        case(
            "maintain",
            "",
            "GRANT MAINTAIN ON app.t TO {role}",
            "REVOKE MAINTAIN ON app.t FROM {role}",
            writes,
        ),
        case(
            "column update",
            "",
            "GRANT UPDATE (v) ON app.t TO {role}",
            "REVOKE UPDATE (v) ON app.t FROM {role}",
            writes,
        ),
        case(
            "column insert",
            "",
            "GRANT INSERT (v) ON app.t TO {role}",
            "REVOKE INSERT (v) ON app.t FROM {role}",
            writes,
        ),
        case(
            "sequence use",
            "",
            "GRANT USAGE ON SEQUENCE app.s TO {role}",
            "REVOKE USAGE ON SEQUENCE app.s FROM {role}",
            writes,
        ),
        case(
            "sequence update",
            "",
            "GRANT UPDATE ON SEQUENCE app.s TO {role}",
            "REVOKE UPDATE ON SEQUENCE app.s FROM {role}",
            writes,
        ),
        case(
            "create in schema",
            "",
            "GRANT CREATE ON SCHEMA app TO {role}",
            "REVOKE CREATE ON SCHEMA app FROM {role}",
            writes,
        ),
        case(
            "create in database",
            "",
            "GRANT CREATE ON DATABASE {database} TO {role}",
            "REVOKE CREATE ON DATABASE {database} FROM {role}",
            writes,
        ),
        case(
            "tablespace",
            "",
            "GRANT CREATE ON TABLESPACE pg_default TO {role}",
            "REVOKE CREATE ON TABLESPACE pg_default FROM {role}",
            writes,
        ),
        case(
            "setting",
            "",
            "GRANT SET ON PARAMETER work_mem TO {role}",
            "REVOKE SET ON PARAMETER work_mem FROM {role}",
            writes,
        ),
        case(
            "large object update",
            "",
            "SELECT lo_create(424242); GRANT UPDATE ON LARGE OBJECT 424242 TO {role}",
            "REVOKE UPDATE ON LARGE OBJECT 424242 FROM {role}",
            writes,
        ),
        case(
            "owns a table",
            "",
            "CREATE TABLE app.mine (x int); ALTER TABLE app.mine OWNER TO {role}",
            "DROP TABLE app.mine",
            owns,
        ),
        case(
            "owns a schema",
            "",
            "CREATE SCHEMA mine AUTHORIZATION {role}",
            "DROP SCHEMA mine",
            owns,
        ),
        case(
            "owns a function",
            "",
            "CREATE FUNCTION app.mine() RETURNS int LANGUAGE sql AS 'SELECT 1'; ALTER FUNCTION app.mine() OWNER TO {role}",
            "DROP FUNCTION app.mine()",
            owns,
        ),
        case(
            "owns a type",
            "",
            "CREATE TYPE app.mine AS ENUM ('a'); ALTER TYPE app.mine OWNER TO {role}",
            "DROP TYPE app.mine",
            owns,
        ),
        case(
            "definer function",
            "",
            "GRANT EXECUTE ON FUNCTION app.definer() TO {role}",
            "REVOKE EXECUTE ON FUNCTION app.definer() FROM {role}",
            Some("another account's rights"),
        ),
        case(
            "system function",
            "",
            "GRANT EXECUTE ON FUNCTION pg_read_file(text) TO {role}",
            "REVOKE EXECUTE ON FUNCTION pg_read_file(text) FROM {role}",
            Some("reach beyond"),
        ),
        case(
            "foreign data wrapper",
            "",
            "CREATE FOREIGN DATA WRAPPER w; GRANT USAGE ON FOREIGN DATA WRAPPER w TO {role}",
            "DROP FOREIGN DATA WRAPPER w",
            Some("reach beyond"),
        ),
    ]
}

/// What the driver says about an account, for an agent and for a person at the console.
async fn verdict(db: &TestDb, login: &mirno_fixtures::Login) -> Option<String> {
    let console = open_as(&db.name, Some("app"), login, SessionRole::Console)
        .await
        .expect("a console connection is allowed to every account");
    let agent = open_as(&db.name, Some("app"), login, SessionRole::AgentReader).await;
    match console.capabilities().safe_reads {
        Capability::Available => {
            assert!(agent.is_ok(), "a verified reader connects as an agent");
            None
        }
        Capability::Disabled { reason } => {
            let error = agent
                .err()
                .expect("an unverified account is refused for agents");
            assert_eq!(error.code, ErrorCode::CapabilityDisabled);
            // An agent hears the reason, and not where PUBLIC has a right.
            let (told, places) = reason
                .split_once(" PUBLIC has")
                .unwrap_or((reason.as_str(), ""));
            assert!(error.message.contains(told), "{error:?} / {reason}");
            assert!(
                places.is_empty() || !error.message.contains("PUBLIC"),
                "{error:?}"
            );
            assert!(!reason.is_empty());
            Some(reason)
        }
    }
}

#[tokio::test]
#[ignore = "needs a server"]
async fn each_rule_refuses_an_account_that_breaks_only_that_rule() {
    let mut db = TestDb::new(SETUP).await;
    for case in cases() {
        let login = db.login_role(case.options).await;
        let admin = db.admin().await;
        let fill = |sql: &str| {
            sql.replace("{role}", &login.user)
                .replace("{database}", &db.name)
        };
        admin
            .batch_execute(&fill(BASE))
            .await
            .unwrap_or_else(|e| panic!("{}: base: {e:?}", case.name));
        if !case.grant.is_empty() {
            admin
                .batch_execute(&fill(case.grant))
                .await
                .unwrap_or_else(|e| panic!("{}: grant: {e:?}", case.name));
        }
        let found = verdict(&db, &login).await;
        match (case.reason, found.as_deref()) {
            (None, None) => {}
            (Some(expected), Some(reason)) => assert!(
                reason.contains(expected),
                "{}: expected a reason with {expected:?}, got {reason:?}",
                case.name
            ),
            (expected, found) => panic!("{}: expected {expected:?}, got {found:?}", case.name),
        }
        if case.reason.is_some() && !case.revoke.is_empty() {
            admin
                .batch_execute(&fill(case.revoke))
                .await
                .unwrap_or_else(|e| panic!("{}: revoke: {e:?}", case.name));
            assert_eq!(
                verdict(&db, &login).await,
                None,
                "{}: the account is a verified reader once the right is gone",
                case.name
            );
        }
    }
}

#[tokio::test]
#[ignore = "needs a server"]
async fn rights_borrowed_from_a_role_count_even_when_not_inherited() {
    let mut db = TestDb::new(SETUP).await;
    let admin = db.admin().await;
    for (name, group_options, group_grant, membership, reason) in [
        (
            "inherited writer",
            "",
            "GRANT INSERT ON app.t TO {group}",
            "",
            "belongs to can change data",
        ),
        (
            "writer without inheritance",
            "",
            "GRANT INSERT ON app.t TO {group}",
            "WITH INHERIT FALSE",
            "belongs to can change data",
        ),
        (
            "administrative group",
            "CREATEROLE",
            "",
            "WITH INHERIT FALSE",
            "belongs to has administrative",
        ),
        (
            "owner group",
            "",
            "ALTER TABLE app.t OWNER TO {group}",
            "",
            "A role this account belongs to",
        ),
        (
            "membership that can be passed on",
            "",
            "",
            "WITH ADMIN OPTION",
            "hand a role",
        ),
    ] {
        let group = db.group_role(group_options).await;
        let login = db.login_role("").await;
        admin
            .batch_execute(&format!(
                "GRANT USAGE ON SCHEMA app TO {r}; GRANT SELECT ON app.t TO {r}",
                r = login.user
            ))
            .await
            .expect("base");
        if !group_grant.is_empty() {
            admin
                .batch_execute(&group_grant.replace("{group}", &group))
                .await
                .expect("group grant");
        }
        admin
            .batch_execute(&format!("GRANT {group} TO {} {membership}", login.user))
            .await
            .expect("membership");
        let found = verdict(&db, &login).await.expect(name);
        assert!(found.contains(reason), "{name}: {found}");
        // The group's tables are returned to the administrator for the next case.
        admin
            .batch_execute(&format!(
                "ALTER TABLE app.t OWNER TO {}",
                server().admin.user
            ))
            .await
            .expect("owner");
        admin
            .batch_execute(&format!("REVOKE ALL ON app.t FROM {group}"))
            .await
            .expect("revoke");
    }
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_right_granted_to_public_counts_for_everyone_and_people_are_told_where() {
    let db = TestDb::new(SETUP).await;
    let admin = db.admin().await;
    assert_eq!(verdict(&db, &db.reader).await, None);
    admin
        .batch_execute("CREATE TABLE app.a (x int); CREATE TABLE app.b (x int);")
        .await
        .expect("tables");
    for (grant, revoke, places) in [
        (
            "GRANT INSERT ON app.t TO PUBLIC",
            "REVOKE INSERT ON app.t FROM PUBLIC",
            "app.t",
        ),
        // A table counts once, whatever the rights on it and its columns.
        (
            "GRANT ALL ON app.t TO PUBLIC; GRANT UPDATE (v) ON app.t TO PUBLIC",
            "REVOKE ALL ON app.t FROM PUBLIC; REVOKE UPDATE (v) ON app.t FROM PUBLIC",
            "app.t",
        ),
        (
            "GRANT UPDATE (v) ON app.t TO PUBLIC",
            "REVOKE UPDATE (v) ON app.t FROM PUBLIC",
            "app.t",
        ),
        (
            "GRANT CREATE ON SCHEMA app TO PUBLIC",
            "REVOKE CREATE ON SCHEMA app FROM PUBLIC",
            "the schema app",
        ),
        (
            "GRANT CREATE ON DATABASE {database} TO PUBLIC",
            "REVOKE CREATE ON DATABASE {database} FROM PUBLIC",
            "the database",
        ),
        (
            "GRANT ALL ON app.a, app.b, app.t TO PUBLIC; GRANT USAGE ON SEQUENCE app.s TO PUBLIC",
            "REVOKE ALL ON app.a, app.b, app.t FROM PUBLIC; REVOKE USAGE ON SEQUENCE app.s FROM PUBLIC",
            "app.a, app.b, app.s and 1 more",
        ),
    ] {
        let fill = |sql: &str| sql.replace("{database}", &db.name);
        admin.batch_execute(&fill(grant)).await.expect(grant);
        assert_eq!(
            verdict(&db, &db.reader).await,
            Some(format!(
                "Everybody can change data in this database. PUBLIC has write rights on {places}."
            )),
            "{grant}"
        );
        admin.batch_execute(&fill(revoke)).await.expect(revoke);
        assert_eq!(verdict(&db, &db.reader).await, None, "{revoke}");
    }
    admin
        .batch_execute("GRANT EXECUTE ON FUNCTION app.definer() TO PUBLIC")
        .await
        .expect("definer");
    assert!(
        verdict(&db, &db.reader)
            .await
            .expect("refused")
            .contains("another account")
    );
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_right_of_the_account_itself_is_named_before_one_of_public() {
    let db = TestDb::new(SETUP).await;
    db.admin()
        .await
        .batch_execute(&format!(
            "GRANT INSERT ON app.t TO PUBLIC; GRANT INSERT ON app.t TO \"{}\"",
            db.reader.user
        ))
        .await
        .expect("grant");
    assert_eq!(
        verdict(&db, &db.reader).await.as_deref(),
        Some("This account can change data.")
    );
}

#[tokio::test]
#[ignore = "needs a server"]
async fn the_administrator_is_not_a_verified_reader_and_a_wrong_password_fails_plainly() {
    let admin = server().admin.clone();
    let session = open_as("postgres", None, &admin, SessionRole::Console)
        .await
        .expect("console");
    assert!(matches!(
        session.capabilities().safe_reads,
        Capability::Disabled { .. }
    ));
    let mut wrong = admin.clone();
    wrong.password = "SENTINEL-WRONG-PASSWORD".to_owned();
    let error = open_as("postgres", None, &wrong, SessionRole::Console)
        .await
        .err()
        .expect("refused");
    let shown = format!("{error:?} {error}");
    assert!(!shown.contains("SENTINEL"), "{shown}");
    assert!(!shown.contains(&admin.user), "{shown}");
    assert!(!shown.contains(&server().host), "{shown}");
}
