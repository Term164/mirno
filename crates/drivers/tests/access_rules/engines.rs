//! The shared fixture on each engine. The tables and rows are the same everywhere; what differs is
//! who may read them. The agent's account cannot read `users.ssn` and cannot read `hidden` at
//! all, so the scope is the only thing that keeps it from `outside` and from other schemas.

use crate::cases::Engine;
use crate::common::{self, query_for};
use crate::harness::Env;
use crate::my_support::{self, Scratch};
use crate::pg_support::{self, TestDb};
use mirno_drivers::SessionRole;
use mirno_fixtures::Login;

const USERS: &str =
    "(id INTEGER PRIMARY KEY, name VARCHAR(40), ssn VARCHAR(40), email VARCHAR(40))";

/// Tables, views and rows of the schema the scope covers.
const SHARED: &[&str] = &[
    "CREATE TABLE users (id INTEGER PRIMARY KEY, name VARCHAR(40), ssn VARCHAR(40), email VARCHAR(40))",
    "CREATE TABLE orders (id INTEGER PRIMARY KEY, user_id INTEGER, total INTEGER, note VARCHAR(40))",
    "CREATE TABLE outside (id INTEGER PRIMARY KEY, label VARCHAR(40))",
    "CREATE TABLE hidden (id INTEGER PRIMARY KEY, token VARCHAR(40))",
    "CREATE VIEW v_names AS SELECT id, name FROM users",
    "CREATE VIEW v_leaky AS SELECT id, name, ssn FROM users",
    "CREATE VIEW v_hidden AS SELECT id, token FROM hidden",
    "CREATE VIEW v_unlisted AS SELECT id, label FROM outside",
    "INSERT INTO users VALUES (1, 'ann', 'SSN-B', 'ann@example.test'), (2, 'bob', 'SSN-A', 'bob@example.test')",
    "INSERT INTO orders VALUES (10, 1, 50, 'n10'), (11, 2, 70, 'n11')",
    "INSERT INTO outside VALUES (1, 'OUT-1')",
    "INSERT INTO hidden VALUES (1, 'TOKEN-1')",
];

/// A second schema with a table of the same name, and a table that differs from `users` only in
/// case. SQLite has neither: it has one database, and names compare without case.
fn elsewhere(other_users: &str) -> Vec<String> {
    vec![
        format!("CREATE TABLE {other_users} {USERS}"),
        format!("INSERT INTO {other_users} VALUES (1, 'other-ann', 'OSSN-1', 'o@example.test')"),
    ]
}

const CASED: &[&str] = &[
    "CREATE TABLE \"Users\" (id INTEGER PRIMARY KEY, name VARCHAR(40))",
    "INSERT INTO \"Users\" VALUES (1, 'decoy')",
];

pub async fn sqlite() -> (Env, tempfile::TempDir) {
    let dir = tempfile::tempdir().expect("temp dir");
    let setup = SHARED.iter().map(|s| format!("{s};")).collect::<String>();
    let path = common::make_db(dir.path(), "rules.sqlite", &setup);
    let env = Env {
        engine: Engine::Sqlite,
        schema: "main".to_owned(),
        other: "aux".to_owned(),
        agent: common::open(&path).await,
        own: common::open(&path).await,
        query: |sql| query_for(sql, None),
    };
    (env, dir)
}

pub struct PostgresFixture {
    _db: TestDb,
}

pub async fn postgres() -> (Env, PostgresFixture) {
    let mut statements = vec![
        "CREATE SCHEMA app".to_owned(),
        "CREATE SCHEMA other".to_owned(),
        "SET search_path = app".to_owned(),
        "CREATE SEQUENCE seq_main".to_owned(),
    ];
    statements.extend(SHARED.iter().map(|s| (*s).to_owned()));
    statements.extend(CASED.iter().map(|s| (*s).to_owned()));
    statements.extend(elsewhere("other.users"));
    statements.extend([
        "GRANT USAGE ON SCHEMA app, other TO {reader}".to_owned(),
        "GRANT SELECT (id, name, email) ON app.users TO {reader}".to_owned(),
        "GRANT SELECT ON app.orders, app.outside, app.v_names, app.v_leaky, app.v_hidden, app.v_unlisted, app.\"Users\", other.users TO {reader}".to_owned(),
    ]);
    let mut db = TestDb::new(&statements.join(";\n")).await;
    let person = db.login_role("").await;
    db.admin()
        .await
        .batch_execute(&format!(
            "GRANT USAGE ON SCHEMA app, other TO {user}; \
             GRANT ALL ON ALL TABLES IN SCHEMA app, other TO {user}; \
             GRANT ALL ON ALL SEQUENCES IN SCHEMA app TO {user}; \
             GRANT CREATE ON SCHEMA app TO {user}",
            user = person.user
        ))
        .await
        .expect("grant the person's account");
    let env = Env {
        engine: Engine::Postgres,
        schema: "app".to_owned(),
        other: "other".to_owned(),
        agent: db.agent("app").await,
        own: pg_support::open_as(&db.name, Some("app"), &person, SessionRole::Console)
            .await
            .expect("connect as the person"),
        query: pg_support::read_query,
    };
    (env, PostgresFixture { _db: db })
}

pub struct MysqlFixture {
    _scratch: Scratch,
    _other: Scratch,
}

pub async fn mysql() -> (Env, MysqlFixture) {
    let scratch = Scratch::bare().await;
    let other = Scratch::bare().await;
    let mut statements: Vec<String> = SHARED.iter().map(|s| (*s).to_owned()).collect();
    statements.extend(CASED.iter().map(|s| (*s).to_owned()));
    statements.push(
        "CREATE FUNCTION bump() RETURNS INT DETERMINISTIC MODIFIES SQL DATA \
         BEGIN UPDATE users SET name = name; RETURN 1; END"
            .to_owned(),
    );
    scratch
        .admin_script(&statements.join(";;").replace('"', "`"))
        .await;
    other.admin_script(&elsewhere("users").join(";;")).await;
    for grant in [
        "GRANT SELECT (id, name, email) ON `{db}`.users TO '{user}'@'%'",
        "GRANT SELECT ON `{db}`.orders TO '{user}'@'%'",
        "GRANT SELECT ON `{db}`.outside TO '{user}'@'%'",
        "GRANT SELECT ON `{db}`.v_names TO '{user}'@'%'",
        "GRANT SELECT ON `{db}`.v_leaky TO '{user}'@'%'",
        "GRANT SELECT ON `{db}`.v_hidden TO '{user}'@'%'",
        "GRANT SELECT ON `{db}`.v_unlisted TO '{user}'@'%'",
        "GRANT SHOW VIEW ON `{db}`.* TO '{user}'@'%'",
        "GRANT SELECT ON performance_schema.metadata_locks TO '{user}'@'%'",
    ] {
        scratch.grant(grant).await;
    }
    scratch
        .grant(&format!(
            "GRANT SELECT ON `{}`.* TO '{{user}}'@'%'",
            other.database
        ))
        .await;
    // Dropped with the agent's account, which is named in `Scratch` for such a role.
    let person = Login {
        user: format!("{}_r", scratch.login.user),
        password: scratch.login.password.clone(),
    };
    scratch
        .grant(&format!(
            "CREATE USER '{}'@'%' IDENTIFIED BY '{}' REQUIRE SSL",
            person.user, person.password
        ))
        .await;
    for grant in [
        "GRANT ALL PRIVILEGES ON `{db}`.* TO '{person}'@'%'".replace("{person}", &person.user),
        format!(
            "GRANT SELECT ON `{}`.* TO '{}'@'%'",
            other.database, person.user
        ),
    ] {
        scratch.grant(&grant).await;
    }
    let env = Env {
        engine: Engine::Mysql,
        schema: scratch.database.clone(),
        other: other.database.clone(),
        agent: scratch.agent().await,
        own: my_support::connect_as(&scratch.database, &person, SessionRole::Console)
            .await
            .expect("connect as the person"),
        query: |sql| query_for(sql, None),
    };
    (
        env,
        MysqlFixture {
            _scratch: scratch,
            _other: other,
        },
    )
}
