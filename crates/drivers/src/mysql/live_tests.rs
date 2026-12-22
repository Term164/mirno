//! Tests of the list readers against a running disposable server. They run with
//! `-- --include-ignored` and `MIRNO_SERVERS` set. Every list that a decision depends on is read
//! on a connection whose session settings the driver does not choose after it opened, so these
//! tests change the session's own `sql_select_limit` and nothing global.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]

use super::{
    account,
    catalog::{self, Listed},
    guard::engine,
    open,
};
use crate::TlsPolicy;
use mirno_fixtures::Servers;
use mysql_async::{Conn, OptsBuilder, Row, SslOpts, prelude::Queryable};

const COLUMNS: &str = "SELECT TABLE_NAME, COLUMN_NAME FROM information_schema.COLUMNS \
                       WHERE TABLE_SCHEMA = ?";

fn servers() -> Servers {
    Servers::from_env().expect("MIRNO_SERVERS must name a running fixture description")
}

async fn admin(servers: &Servers) -> Conn {
    Conn::new(
        OptsBuilder::default()
            .ip_or_hostname(servers.mysql.host.clone())
            .tcp_port(servers.mysql.port)
            .user(Some(servers.mysql.admin.user.clone()))
            .pass(Some(servers.mysql.admin.password.clone()))
            .ssl_opts(Some(
                SslOpts::default()
                    .with_root_certs(vec![servers.ca_file.clone().into()])
                    .with_disable_built_in_roots(true),
            ))
            .prefer_socket(false),
    )
    .await
    .expect("admin")
}

/// A database with twelve columns in one table, removed again when the test is done.
struct Database {
    name: String,
}

impl Database {
    async fn make(conn: &mut Conn) -> Self {
        let name = format!("mt_live_{}", uuid::Uuid::new_v4().simple());
        conn.query_drop(format!("CREATE DATABASE `{name}`"))
            .await
            .expect("create");
        let columns: Vec<String> = (0..12).map(|n| format!("c{n} INT")).collect();
        conn.query_drop(format!("CREATE TABLE `{name}`.t ({})", columns.join(", ")))
            .await
            .expect("table");
        Self { name }
    }

    async fn drop(self, conn: &mut Conn) {
        conn.query_drop(format!("DROP DATABASE `{}`", self.name))
            .await
            .expect("drop");
    }
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_low_select_limit_on_the_session_does_not_cut_the_lists_a_decision_depends_on() {
    let servers = servers();
    let mut conn = admin(&servers).await;
    let database = Database::make(&mut conn).await;
    conn.query_drop("SET SESSION sql_select_limit = 3")
        .await
        .expect("limit");

    // The premise: the server cuts an ordinary list to the session's limit.
    let plain: Vec<Row> = conn
        .exec(COLUMNS, (database.name.clone(),))
        .await
        .expect("plain");
    assert_eq!(
        plain.len(),
        3,
        "the session limit should apply to a plain list"
    );

    // The bounded list is whole whatever the session says.
    let listed = catalog::fetch(&mut conn, COLUMNS, &database.name)
        .await
        .expect("fetch");
    assert!(
        matches!(&listed, Listed::Complete(rows) if rows.len() == 12),
        "{listed:?}"
    );

    // A list longer than the bound is reported as too long, never returned in part.
    let cut = catalog::fetch_up_to(&mut conn, COLUMNS, &database.name, 5)
        .await
        .expect("cut");
    assert_eq!(cut, Listed::TooMany);
    let exact = catalog::fetch_up_to(&mut conn, COLUMNS, &database.name, 12)
        .await
        .expect("exact");
    assert!(matches!(exact, Listed::Complete(rows) if rows.len() == 12));

    // The statement counters are a list too: a cut one hides the counter of a write.
    let counters = account::read_counters(&mut conn).await.expect("counters");
    assert!(counters.len() > 3, "{}", counters.len());
    conn.query_drop(format!(
        "SET SESSION sql_select_limit = {}",
        engine::NO_SELECT_LIMIT
    ))
    .await
    .expect("reset");
    let all = account::read_counters(&mut conn).await.expect("all");
    assert!(counters.keys().eq(all.keys()));

    database.drop(&mut conn).await;
    conn.disconnect().await.expect("disconnect");
}

#[tokio::test]
#[ignore = "needs a server"]
async fn every_connection_the_driver_opens_starts_with_the_fixed_settings() {
    let servers = servers();
    let server = mirno_contracts_server(&servers);
    let credentials = crate::Credentials {
        password: Some(crate::Secret::new(servers.mysql.admin.password.clone())),
        ssh_passphrase: None,
    };
    let (mut conn, _route) = open(&server, &credentials).await.expect("open");
    let row: Row = conn
        .query_first(
            "SELECT @@session.sql_select_limit, @@session.time_zone, \
             @@session.group_concat_max_len, @@session.sql_mode",
        )
        .await
        .expect("settings")
        .expect("row");
    let limit: u64 = row.get(0).expect("limit");
    assert_eq!(limit, engine::NO_SELECT_LIMIT);
    let zone: String = row.get(1).expect("zone");
    assert_eq!(zone, "+00:00");
    let concat: u64 = row.get(2).expect("concat");
    assert_eq!(concat, engine::GROUP_CONCAT_MAX_LEN);
    let mode: String = row.get(3).expect("mode");
    let wanted: std::collections::BTreeSet<&str> = engine::SQL_MODE.split(',').collect();
    let got: std::collections::BTreeSet<&str> = mode.split(',').collect();
    assert_eq!(got, wanted);
    conn.disconnect().await.expect("disconnect");
}

fn mirno_contracts_server(servers: &Servers) -> crate::ServerEndpoint {
    crate::ServerEndpoint {
        host: servers.mysql.host.clone(),
        port: servers.mysql.port,
        database: "mysql".to_owned(),
        schema: None,
        user: servers.mysql.admin.user.clone(),
        tls: TlsPolicy::Verify {
            ca_file: Some(servers.ca_file.clone()),
        },
        ssh: None,
    }
}
