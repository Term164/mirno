//! Making accounts on real servers: who can, that nothing is left after a refusal, and that an
//! account goes again with everything it was given.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]

mod common;
mod my_support;
mod pg_support;

use mirno_contracts::{Dialect, ErrorCode};
use mirno_drivers::{
    AccountGoal, AccountMaker, AccountStatements, DriverError, Endpoint, Secret, ServerIdentity,
    SessionRole, connect, password_to_send, run_account_statements,
};
use mirno_fixtures::Login;
use mysql_async::prelude::Queryable;

fn login(prefix: &str) -> Login {
    let id = uuid::Uuid::new_v4().simple().to_string();
    Login {
        user: format!("{prefix}_{}", &id[..16]),
        password: format!("Mi-1{id}"),
    }
}

fn statements(account: &str, sql: &[String], goal: AccountGoal) -> AccountStatements {
    AccountStatements {
        account: account.to_owned(),
        sql: sql.iter().cloned().map(Secret::new).collect(),
        goal,
    }
}

// ---------- PostgreSQL ----------

const TABLES: &str = "CREATE SCHEMA app; CREATE TABLE app.t (id int PRIMARY KEY, secret text); \
                      INSERT INTO app.t VALUES (1, 'x'); REVOKE CREATE ON SCHEMA public FROM PUBLIC;";

fn postgres(database: &str, login: &Login) -> Endpoint {
    Endpoint::Postgres(pg_support::endpoint(database, Some("app"), login))
}

async fn identity(endpoint: &Endpoint, login: &Login) -> ServerIdentity {
    connect(
        endpoint,
        &pg_support::credentials(login),
        SessionRole::Metadata,
    )
    .await
    .unwrap()
    .identity()
    .clone()
}

fn create_reader(new: &Login) -> AccountStatements {
    let sent = password_to_send(Dialect::Postgres, &Secret::new(new.password.clone()));
    let role = &new.user;
    statements(
        role,
        &[
            format!(
                "CREATE ROLE \"{role}\" LOGIN PASSWORD '{}' NOSUPERUSER NOBYPASSRLS;",
                sent.expose()
            ),
            format!("GRANT USAGE ON SCHEMA app TO \"{role}\";"),
            format!("GRANT SELECT (id) ON app.t TO \"{role}\";"),
            format!("ALTER DEFAULT PRIVILEGES IN SCHEMA app GRANT SELECT ON TABLES TO \"{role}\";"),
        ],
        AccountGoal::Reads(vec!["t".into()]),
    )
}

fn remove_role(role: &str) -> AccountStatements {
    statements(
        role,
        &[
            format!("GRANT \"{role}\" TO CURRENT_USER;"),
            format!("DROP OWNED BY \"{role}\";"),
            format!("DROP ROLE \"{role}\";"),
        ],
        AccountGoal::Gone,
    )
}

async fn role_exists(role: &str) -> bool {
    !pg_support::admin("postgres")
        .await
        .query("SELECT 1 FROM pg_roles WHERE rolname = $1", &[&role])
        .await
        .unwrap()
        .is_empty()
}

/// A login of the test's database that may create roles, and owns its schema or not.
async fn role_maker(db: &mut pg_support::TestDb, owns: bool) -> Login {
    let maker = login("mirno_m");
    let admin = pg_support::admin(&db.name).await;
    admin
        .batch_execute(&format!(
            "CREATE ROLE \"{}\" LOGIN CREATEROLE PASSWORD '{}'; GRANT USAGE ON SCHEMA app TO \"{0}\";",
            maker.user, maker.password
        ))
        .await
        .unwrap();
    if owns {
        admin
            .batch_execute(&format!(
                "ALTER SCHEMA app OWNER TO \"{0}\"; ALTER TABLE app.t OWNER TO \"{0}\";",
                maker.user
            ))
            .await
            .unwrap();
    }
    db.roles.push(maker.user.clone());
    maker
}

async fn makes_and_removes_a_role(database: &str, maker: &Login) {
    let endpoint = postgres(database, maker);
    let credentials = pg_support::credentials(maker);
    let expected = identity(&endpoint, maker).await;
    let new = login("mirno_n");
    run_account_statements(&endpoint, &credentials, &expected, &create_reader(&new))
        .await
        .unwrap();
    // The password that was sent as a verifier signs in, and a later table is readable.
    let owner = pg_support::raw(database, maker).await;
    owner
        .batch_execute("CREATE TABLE app.later (id int); INSERT INTO app.later VALUES (1);")
        .await
        .unwrap();
    let reader = pg_support::raw(database, &new).await;
    reader.query("SELECT id FROM app.later", &[]).await.unwrap();
    reader.query("SELECT id FROM app.t", &[]).await.unwrap();
    assert!(reader.query("SELECT secret FROM app.t", &[]).await.is_err());
    drop(reader);
    owner.batch_execute("DROP TABLE app.later;").await.unwrap();

    let remove = remove_role(&new.user);
    run_account_statements(&endpoint, &credentials, &expected, &remove)
        .await
        .unwrap();
    assert!(!role_exists(&new.user).await);
    // One that is gone already is what was asked for.
    run_account_statements(&endpoint, &credentials, &expected, &remove)
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "needs a server"]
async fn postgres_says_who_can_make_accounts() {
    let mut db = pg_support::TestDb::new(TABLES).await;
    let maker = role_maker(&mut db, false).await;
    let admin = pg_support::server().admin.clone();
    let nobody = db.reader.clone();
    let grant = format!("GRANT USAGE ON SCHEMA app TO \"{}\";", nobody.user);
    pg_support::admin(&db.name)
        .await
        .batch_execute(&grant)
        .await
        .unwrap();
    for (login, expected) in [
        (&admin, Some(AccountMaker { host: None })),
        (&maker, Some(AccountMaker { host: None })),
        (&nobody, None),
    ] {
        let session =
            pg_support::open_as(&db.name, Some("app"), login, SessionRole::Metadata).await;
        assert_eq!(session.unwrap().account_maker(), expected, "{}", login.user);
    }
}

#[tokio::test]
#[ignore = "needs a server"]
async fn postgres_makes_an_account_and_takes_it_away() {
    let mut db = pg_support::TestDb::new(TABLES).await;
    makes_and_removes_a_role(&db.name, &pg_support::server().admin).await;
    let owner = role_maker(&mut db, true).await;
    makes_and_removes_a_role(&db.name, &owner).await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn postgres_leaves_nothing_after_a_refusal() {
    let mut db = pg_support::TestDb::new(TABLES).await;
    let maker = role_maker(&mut db, false).await;
    let endpoint = postgres(&db.name, &maker);
    let credentials = pg_support::credentials(&maker);
    let expected = identity(&endpoint, &maker).await;

    // This login cannot pass on what it was not given. The server may only warn about it.
    let new = login("mirno_n");
    let mut create = create_reader(&new);
    let error = run_account_statements(&endpoint, &credentials, &expected, &create)
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied, "{error:?}");
    assert!(!role_exists(&new.user).await);

    // Only a warning: a right on the table without the option to pass it on.
    pg_support::admin(&db.name)
        .await
        .batch_execute(&format!(
            "GRANT USAGE ON SCHEMA app TO \"{0}\" WITH GRANT OPTION; GRANT SELECT ON app.t TO \"{0}\";",
            maker.user
        ))
        .await
        .unwrap();
    create.sql.truncate(3);
    let error = run_account_statements(&endpoint, &credentials, &expected, &create)
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied, "{error:?}");
    assert!(!role_exists(&new.user).await);

    // A mistake in the middle, whose text names what stands in the statement.
    create.sql[1] = Secret::new("GRANT nothing_like_it TO SENTINEL;".to_owned());
    let error = run_account_statements(&endpoint, &credentials, &expected, &create)
        .await
        .unwrap_err();
    assert_tells_nothing(&error, &new);
    assert!(!role_exists(&new.user).await);

    // Another database than the one that was looked at.
    let elsewhere = ServerIdentity {
        fingerprint: "another".into(),
        ..expected
    };
    let error = run_account_statements(&endpoint, &credentials, &elsewhere, &create_reader(&new))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::IdentityMismatch);
    assert!(!role_exists(&new.user).await);
}

fn assert_tells_nothing(error: &DriverError, new: &Login) {
    let said = format!("{error:?}").to_lowercase();
    for word in ["sentinel", "nothing_like_it", &new.password, &new.user] {
        assert!(!said.contains(&word.to_lowercase()), "{said}");
    }
}

// ---------- MySQL ----------

fn mysql(database: &str, login: &Login) -> Endpoint {
    Endpoint::Mysql(my_support::endpoint_for(
        &my_support::servers(),
        database,
        &login.user,
    ))
}

async fn user_exists(name: &str) -> bool {
    let found: Option<u8> = my_support::admin()
        .await
        .exec_first("SELECT 1 FROM mysql.user WHERE User = ?", (name,))
        .await
        .unwrap();
    found.is_some()
}

#[tokio::test]
#[ignore = "needs a server"]
async fn mysql_says_who_can_make_accounts() {
    let scratch = my_support::Scratch::with("CREATE TABLE t (id int PRIMARY KEY)").await;
    let maker = |login: Login| {
        let database = scratch.database.clone();
        async move {
            my_support::connect_as(&database, &login, SessionRole::Metadata)
                .await
                .unwrap()
                .account_maker()
        }
    };
    let anywhere = Some(AccountMaker {
        host: Some("%".into()),
    });
    let admin = my_support::servers().mysql.admin.clone();
    assert_eq!(maker(admin).await, anywhere);
    assert_eq!(maker(scratch.login.clone()).await, None);
    // Creating one is not enough: it has to get rights as well.
    scratch
        .grant("GRANT CREATE USER ON *.* TO '{user}'@'%'")
        .await;
    assert_eq!(maker(scratch.login.clone()).await, None);
    scratch
        .grant("GRANT SELECT ON `{db}`.* TO '{user}'@'%' WITH GRANT OPTION")
        .await;
    assert_eq!(maker(scratch.login.clone()).await, anywhere);
}

#[tokio::test]
#[ignore = "needs a server"]
async fn mysql_makes_an_account_takes_it_away_and_explains_a_refusal() {
    let scratch = my_support::Scratch::with("CREATE TABLE t (id int PRIMARY KEY)").await;
    let database = &scratch.database;
    let admin = my_support::servers().mysql.admin.clone();
    let session = my_support::connect_as(database, &admin, SessionRole::Metadata).await;
    let expected = session.unwrap().identity().clone();
    let new = login("mirno_n");
    let account = format!("'{}'@'%'", new.user);
    let create = statements(
        &new.user,
        &[
            format!("CREATE USER {account} IDENTIFIED BY '{}';", new.password),
            format!("GRANT SELECT ON `{database}`.* TO {account};"),
            format!("GRANT SELECT ON performance_schema.metadata_locks TO {account};"),
        ],
        AccountGoal::Reads(vec!["t".into()]),
    );
    let remove = statements(
        &new.user,
        &[format!("DROP USER IF EXISTS {account};")],
        AccountGoal::Gone,
    );
    let run = |login: &Login, statements: &AccountStatements, expected: &ServerIdentity| {
        let (endpoint, credentials) = (mysql(database, login), my_support::credentials(login));
        let (statements, expected) = (statements.clone(), expected.clone());
        async move { run_account_statements(&endpoint, &credentials, &expected, &statements).await }
    };
    run(&admin, &create, &expected).await.unwrap();
    my_support::connect_as(database, &new, SessionRole::AgentReader)
        .await
        .unwrap();
    run(&admin, &remove, &expected).await.unwrap();
    assert!(!user_exists(&new.user).await);
    run(&admin, &remove, &expected).await.unwrap();

    // The lock list is not this login's to pass on, so the third statement fails.
    scratch
        .grant("GRANT CREATE USER ON *.* TO '{user}'@'%'")
        .await;
    scratch
        .grant("GRANT SELECT ON `{db}`.* TO '{user}'@'%' WITH GRANT OPTION")
        .await;
    let error = run(&scratch.login, &create, &expected).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied, "{error:?}");
    assert_tells_nothing(&error, &new);
    run(&scratch.login, &remove, &expected).await.unwrap();
    assert!(!user_exists(&new.user).await);

    let elsewhere = ServerIdentity {
        fingerprint: "another".into(),
        ..expected
    };
    let error = run(&admin, &create, &elsewhere).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::IdentityMismatch);
    assert!(!user_exists(&new.user).await);
}
