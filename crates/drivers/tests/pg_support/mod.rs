#![allow(dead_code, reason = "each test binary uses a different part")]
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]

//! Helpers for the PostgreSQL driver tests. They need the running fixture servers described by
//! `MIRNO_SERVERS`, and fail when it is missing.

use mirno_contracts::{Cell, defaults};
use mirno_drivers::{
    Credentials, DriverError, DriverEvent, Endpoint, QueryStats, ReadQuery, ReadScope, Secret,
    ServerEndpoint, Session, SessionRole, StatementNames, TlsPolicy, connect,
};
use mirno_fixtures::{FixtureServer, Login, Servers};
use std::{sync::OnceLock, time::Duration};
use tokio::sync::mpsc;
use tokio_postgres::{Client, NoTls};

pub fn servers() -> &'static Servers {
    static SERVERS: OnceLock<Servers> = OnceLock::new();
    SERVERS.get_or_init(|| {
        Servers::from_env().expect("the fixture servers are described by MIRNO_SERVERS")
    })
}

pub fn server() -> &'static FixtureServer {
    &servers().postgres
}

pub fn endpoint(database: &str, schema: Option<&str>, login: &Login) -> ServerEndpoint {
    ServerEndpoint {
        host: server().host.clone(),
        port: server().port,
        database: database.to_owned(),
        schema: schema.map(str::to_owned),
        user: login.user.clone(),
        tls: TlsPolicy::Verify {
            ca_file: Some(servers().ca_file.clone()),
        },
        ssh: None,
    }
}

pub fn credentials(login: &Login) -> Credentials {
    Credentials {
        password: Some(Secret::new(login.password.clone())),
        ssh_passphrase: None,
    }
}

pub async fn open_as(
    database: &str,
    schema: Option<&str>,
    login: &Login,
    role: SessionRole,
) -> Result<Box<dyn Session>, DriverError> {
    connect(
        &Endpoint::Postgres(endpoint(database, schema, login)),
        &credentials(login),
        role,
    )
    .await
}

/// A plain connection, for the checks that must not go through the driver.
pub async fn raw(database: &str, login: &Login) -> Client {
    let mut config = tokio_postgres::Config::new();
    config
        .host(&server().host)
        .port(server().port)
        .user(&login.user)
        .password(&login.password)
        .dbname(database);
    let (client, connection) = config.connect(NoTls).await.expect("raw connection");
    tokio::spawn(connection);
    client
}

pub async fn admin(database: &str) -> Client {
    raw(database, &server().admin).await
}

/// A database and a reader role that exist for one test.
pub struct TestDb {
    pub name: String,
    pub reader: Login,
    pub roles: Vec<String>,
}

impl TestDb {
    /// Creates the database and a reader role, and runs `setup` in the database as the
    /// administrator. `{reader}` in `setup` stands for the reader role's name.
    pub async fn new(setup: &str) -> Self {
        Self::create(setup, "").await
    }

    /// As [`TestDb::new`], on a database created with the C locale, where the server's `lower()`
    /// leaves letters outside ASCII alone.
    pub async fn in_c_locale(setup: &str) -> Self {
        Self::create(setup, " TEMPLATE template0 LOCALE 'C' ENCODING 'UTF8'").await
    }

    /// As [`TestDb::new`], on a `SQL_ASCII` database, which stores any bytes as text and does not
    /// convert them for the client.
    pub async fn in_sql_ascii(setup: &str) -> Self {
        Self::create(
            setup,
            " TEMPLATE template0 ENCODING 'SQL_ASCII' LC_COLLATE 'C' LC_CTYPE 'C'",
        )
        .await
    }

    async fn create(setup: &str, options: &str) -> Self {
        let id = uuid::Uuid::new_v4().simple().to_string();
        let name = format!("mirno_t_{}", &id[..16]);
        let reader = Login {
            user: format!("mirno_r_{}", &id[..16]),
            password: format!("pw{}", uuid::Uuid::new_v4().simple()),
        };
        let this = Self {
            name: name.clone(),
            reader: reader.clone(),
            roles: vec![reader.user.clone()],
        };
        let root = admin("postgres").await;
        root.batch_execute(&format!("CREATE DATABASE {name}{options}"))
            .await
            .expect("create database");
        root.batch_execute(&format!(
            "CREATE ROLE {} LOGIN PASSWORD '{}'",
            reader.user, reader.password
        ))
        .await
        .expect("create reader");
        let db = admin(&name).await;
        db.batch_execute(&setup.replace("{reader}", &reader.user))
            .await
            .expect("setup");
        this
    }

    pub async fn admin(&self) -> Client {
        admin(&self.name).await
    }

    /// Creates one more role that can log in.
    pub async fn login_role(&mut self, options: &str) -> Login {
        let id = uuid::Uuid::new_v4().simple().to_string();
        let login = Login {
            user: format!("mirno_x_{}", &id[..16]),
            password: format!("pw{}", uuid::Uuid::new_v4().simple()),
        };
        let root = admin("postgres").await;
        root.batch_execute(&format!(
            "CREATE ROLE {} LOGIN PASSWORD '{}' {options}",
            login.user, login.password
        ))
        .await
        .expect("create role");
        self.roles.push(login.user.clone());
        login
    }

    /// Creates a role that cannot log in, for membership tests.
    pub async fn group_role(&mut self, options: &str) -> String {
        let id = uuid::Uuid::new_v4().simple().to_string();
        let name = format!("mirno_g_{}", &id[..16]);
        let root = admin("postgres").await;
        root.batch_execute(&format!("CREATE ROLE {name} NOLOGIN {options}"))
            .await
            .expect("create group");
        self.roles.push(name.clone());
        name
    }

    pub async fn open(
        &self,
        schema: &str,
        role: SessionRole,
    ) -> Result<Box<dyn Session>, DriverError> {
        open_as(&self.name, Some(schema), &self.reader, role).await
    }

    pub async fn agent(&self, schema: &str) -> Box<dyn Session> {
        self.open(schema, SessionRole::AgentReader)
            .await
            .expect("connect as agent")
    }
}

impl Drop for TestDb {
    fn drop(&mut self) {
        let name = self.name.clone();
        let roles = self.roles.clone();
        // A new thread and runtime, because this also runs while a test is unwinding.
        let _ = std::thread::spawn(move || {
            let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                return;
            };
            runtime.block_on(async move {
                // Rights on shared objects (tablespaces, parameters) outlive the database, and
                // block dropping the role, so they are taken back first.
                if let Ok((client, connection)) = {
                    let mut config = tokio_postgres::Config::new();
                    config
                        .host(&server().host)
                        .port(server().port)
                        .user(&server().admin.user)
                        .password(&server().admin.password)
                        .dbname(&name);
                    config.connect(NoTls).await
                } {
                    tokio::spawn(connection);
                    for role in &roles {
                        let _ = client
                            .batch_execute(&format!("DROP OWNED BY {role} CASCADE"))
                            .await;
                    }
                }
                let root = admin("postgres").await;
                let _ = root
                    .batch_execute(&format!("DROP DATABASE IF EXISTS {name} WITH (FORCE)"))
                    .await;
                for role in roles {
                    let _ = root
                        .batch_execute(&format!("DROP ROLE IF EXISTS {role}"))
                        .await;
                }
            });
        })
        .join();
    }
}

/// What the SQL check reads from the statement's words. A statement it refuses has none, which
/// leaves the driver's own check to decide.
pub fn names_of(sql: &str) -> StatementNames {
    mirno_policy::classify_read(mirno_contracts::Dialect::Postgres, sql)
        .map(|statement| StatementNames {
            all: statement.identifiers,
            after_dot: statement.after_dot,
        })
        .unwrap_or_default()
}

/// A query as an agent's would be. The names are what the SQL check finds; text the check
/// refuses is let through with no names, because the tests that use it replay what the check
/// would stop to see what the engine's own controls do.
pub fn read_query(sql: &str) -> ReadQuery {
    let limits = &defaults().limits;
    let names = names_of(sql);
    ReadQuery {
        sql: sql.to_owned(),
        params: Vec::new(),
        timeout: Duration::from_millis(limits.agent.timeout_ms),
        max_rows: limits.agent.max_rows,
        max_bytes: limits.agent.max_bytes,
        batch_rows: limits.batch.max_rows,
        batch_bytes: limits.batch.max_bytes,
        cell_preview_bytes: limits.cell_preview_bytes,
        scope: ReadScope::default(),
        names: Some(names),
    }
}

#[derive(Debug)]
pub struct Collected {
    pub columns: Vec<mirno_contracts::ResultColumn>,
    pub rows: Vec<Vec<Cell>>,
    pub batches: Vec<Vec<Vec<Cell>>>,
    pub stats: QueryStats,
}

pub async fn run_query(
    session: &mut dyn Session,
    query: ReadQuery,
) -> Result<Collected, DriverError> {
    let (tx, mut rx) = mpsc::channel(8);
    let collect = async {
        let mut events = Vec::new();
        while let Some(event) = rx.recv().await {
            events.push(event);
        }
        events
    };
    let (result, events) = tokio::join!(session.query(query, tx), collect);
    let stats = result?;
    let mut columns = Vec::new();
    let mut rows = Vec::new();
    let mut batches = Vec::new();
    let mut seen = 0;
    for (index, event) in events.iter().enumerate() {
        match event {
            DriverEvent::Columns(c) => {
                assert_eq!(index, 0, "Columns must come first");
                seen += 1;
                columns.clone_from(c);
            }
            DriverEvent::Rows(r) => {
                rows.extend(r.iter().cloned());
                batches.push(r.clone());
            }
        }
    }
    assert_eq!(seen, 1, "Columns must be emitted exactly once");
    Ok(Collected {
        columns,
        rows,
        batches,
        stats,
    })
}

pub async fn run(session: &mut dyn Session, sql: &str) -> Result<Collected, DriverError> {
    run_query(session, read_query(sql)).await
}

pub async fn scalar(session: &mut dyn Session, sql: &str) -> Cell {
    run(session, sql).await.expect("query").rows[0][0].clone()
}
