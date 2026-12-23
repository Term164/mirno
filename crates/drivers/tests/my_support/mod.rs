#![allow(dead_code, reason = "each test binary uses a different part")]
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]

//! Helpers for the MySQL tests: the running fixture server, and one database with its own reader
//! account per test, removed afterwards even when the test panics.

use mirno_drivers::{
    Credentials, DriverError, Endpoint, Secret, ServerEndpoint, Session, SessionRole, TlsPolicy,
    connect,
};
use mirno_fixtures::{Login, Servers};
use mysql_async::{Conn, OptsBuilder, SslOpts, prelude::Queryable};

pub fn servers() -> Servers {
    Servers::from_env().expect("MIRNO_SERVERS must name a running fixture description")
}

fn admin_opts(servers: &Servers, database: Option<&str>) -> OptsBuilder {
    OptsBuilder::default()
        .ip_or_hostname(servers.mysql.host.clone())
        .tcp_port(servers.mysql.port)
        .user(Some(servers.mysql.admin.user.clone()))
        .pass(Some(servers.mysql.admin.password.clone()))
        .db_name(database.map(str::to_owned))
        .ssl_opts(Some(
            SslOpts::default()
                .with_root_certs(vec![servers.ca_file.clone().into()])
                .with_disable_built_in_roots(true),
        ))
        .prefer_socket(false)
}

/// A connection with full rights, for tests that build their own tables and check afterwards.
pub async fn admin() -> Conn {
    Conn::new(admin_opts(&servers(), None))
        .await
        .expect("admin")
}

pub fn endpoint_for(servers: &Servers, database: &str, user: &str) -> ServerEndpoint {
    ServerEndpoint {
        host: servers.mysql.host.clone(),
        port: servers.mysql.port,
        database: database.to_owned(),
        schema: None,
        user: user.to_owned(),
        tls: TlsPolicy::Verify {
            ca_file: Some(servers.ca_file.clone()),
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

pub async fn connect_as(
    database: &str,
    login: &Login,
    role: SessionRole,
) -> Result<Box<dyn Session>, DriverError> {
    let servers = servers();
    connect(
        &Endpoint::Mysql(endpoint_for(&servers, database, &login.user)),
        &credentials(login),
        role,
    )
    .await
}

/// One of the fixture databases with its shipped reader.
pub async fn fixture(database: &str) -> Box<dyn Session> {
    let servers = servers();
    let login = servers.mysql.readers[database].clone();
    connect_as(database, &login, SessionRole::AgentReader)
        .await
        .expect("connect to the fixture database")
}

/// A database and a reader account made for one test.
pub struct Scratch {
    pub database: String,
    pub login: Login,
    /// Every account of this test, to be removed with it.
    users: Vec<String>,
    servers: Servers,
    cleaned: bool,
}

impl Scratch {
    /// A new database and an account that may do nothing yet. Grant with [`Scratch::grant`].
    pub async fn bare() -> Self {
        let servers = servers();
        let id = uuid::Uuid::new_v4().simple().to_string();
        let database = format!("mt_{}", &id[..16]);
        let login = Login {
            user: format!("mu_{}", &id[..16]),
            password: format!("{}{}", id, uuid::Uuid::new_v4().simple()),
        };
        let scratch = Self {
            database,
            users: vec![login.user.clone()],
            login,
            servers,
            cleaned: false,
        };
        let mut conn = admin().await;
        conn.query_drop(format!("CREATE DATABASE `{}`", scratch.database))
            .await
            .expect("create database");
        conn.query_drop(format!(
            "CREATE USER '{}'@'%' IDENTIFIED BY '{}' REQUIRE SSL",
            scratch.login.user, scratch.login.password
        ))
        .await
        .expect("create user");
        conn.disconnect().await.expect("disconnect");
        scratch
    }

    /// Another account that may do nothing yet.
    pub async fn another_login(&mut self) -> Login {
        let login = Login {
            user: format!("{}_{}", self.login.user, self.users.len()),
            password: uuid::Uuid::new_v4().simple().to_string(),
        };
        self.users.push(login.user.clone());
        self.grant(&format!(
            "CREATE USER '{}'@'%' IDENTIFIED BY '{}' REQUIRE SSL",
            login.user, login.password
        ))
        .await;
        login
    }

    /// A database with the objects in `setup`, and an account that may read all of it.
    pub async fn with(setup: &str) -> Self {
        let scratch = Self::bare().await;
        scratch.admin_script(setup).await;
        scratch
            .grant("GRANT SELECT, SHOW VIEW ON `{db}`.* TO '{user}'@'%'")
            .await;
        scratch
            .grant("GRANT SELECT ON performance_schema.metadata_locks TO '{user}'@'%'")
            .await;
        scratch
    }

    fn fill(&self, sql: &str) -> String {
        sql.replace("{db}", &self.database)
            .replace("{user}", &self.login.user)
    }

    pub async fn grant(&self, sql: &str) {
        let mut conn = admin().await;
        let statement = self.fill(sql);
        if let Err(error) = conn.query_drop(statement.as_str()).await {
            panic!("setup statement failed: {statement}: {error}");
        }
        conn.disconnect().await.expect("disconnect");
    }

    /// A connection of the admin inside this database.
    pub async fn admin(&self) -> Conn {
        Conn::new(admin_opts(&self.servers, Some(&self.database)))
            .await
            .expect("admin")
    }

    /// Runs statements separated by `;;` as the admin, inside this database.
    pub async fn admin_script(&self, script: &str) {
        let mut conn = self.admin().await;
        for statement in script.split(";;") {
            let statement = self.fill(statement);
            if !statement.trim().is_empty() {
                conn.query_drop(statement).await.expect("setup statement");
            }
        }
        conn.disconnect().await.expect("disconnect");
    }

    /// Reads one value as the admin, as text, independent of the driver under test.
    pub async fn admin_text(&self, sql: &str) -> Vec<Vec<Option<String>>> {
        let mut conn = self.admin().await;
        let rows: Vec<mysql_async::Row> = conn.query(self.fill(sql)).await.expect("query");
        conn.disconnect().await.expect("disconnect");
        rows.into_iter()
            .map(|row| {
                (0..row.len())
                    .map(|i| match &row[i] {
                        mysql_async::Value::NULL => None,
                        mysql_async::Value::Bytes(b) => {
                            Some(String::from_utf8_lossy(b).into_owned())
                        }
                        other => Some(format!("{other:?}")),
                    })
                    .collect()
            })
            .collect()
    }

    /// Every table with its row count and a checksum, so a test can prove nothing changed.
    pub async fn snapshot(&self) -> Vec<String> {
        let tables = self
            .admin_text(
                "SELECT TABLE_NAME FROM information_schema.TABLES WHERE TABLE_SCHEMA = '{db}' \
                 AND TABLE_TYPE = 'BASE TABLE' ORDER BY TABLE_NAME",
            )
            .await;
        let mut out = Vec::new();
        for table in tables {
            let name = table[0].clone().unwrap_or_default();
            let sum = self
                .admin_text(&format!("CHECKSUM TABLE `{name}` EXTENDED"))
                .await;
            let count = self
                .admin_text(&format!("SELECT COUNT(*) FROM `{name}`"))
                .await;
            out.push(format!("{name}: {:?} {:?}", count[0][0], sum[0][1]));
        }
        let accounts = self
            .admin_text("SELECT COUNT(*) FROM mysql.user WHERE User = '{user}'")
            .await;
        out.push(format!("account: {:?}", accounts[0][0]));
        out
    }

    pub async fn open(&self, role: SessionRole) -> Result<Box<dyn Session>, DriverError> {
        connect_as(&self.database, &self.login, role).await
    }

    pub async fn agent(&self) -> Box<dyn Session> {
        self.open(SessionRole::AgentReader).await.expect("connect")
    }

    /// Removes the database and the account. Runs on drop as well, in case a test panics.
    pub async fn cleanup(mut self) {
        self.cleaned = true;
        drop_everything(&self.servers, &self.database, &self.users).await;
    }
}

async fn drop_everything(servers: &Servers, database: &str, users: &[String]) {
    if let Ok(mut conn) = Conn::new(admin_opts(servers, None)).await {
        let _ = conn
            .query_drop(format!("DROP DATABASE IF EXISTS `{database}`"))
            .await;
        for user in users {
            let _ = conn
                .query_drop(format!("DROP USER IF EXISTS '{user}'@'%'"))
                .await;
            // Tests that make a role for the account name it after the account.
            let _ = conn
                .query_drop(format!("DROP ROLE IF EXISTS '{user}_r'@'%'"))
                .await;
        }
        let _ = conn.disconnect().await;
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if self.cleaned {
            return;
        }
        let servers = self.servers.clone();
        let database = self.database.clone();
        let users = self.users.clone();
        let _ = std::thread::spawn(move || {
            if let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                runtime.block_on(drop_everything(&servers, &database, &users));
            }
        })
        .join();
    }
}
