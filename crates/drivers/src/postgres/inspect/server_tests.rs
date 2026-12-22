use super::*;
use mirno_fixtures::Servers;
use tokio_postgres::NoTls;

async fn connect(user: &str, password: &str) -> (Client, i32) {
    let servers = Servers::from_env().expect("MIRNO_SERVERS describes the fixture servers");
    let mut config = tokio_postgres::Config::new();
    config
        .host(&servers.postgres.host)
        .port(servers.postgres.port)
        .user(user)
        .password(password)
        .dbname("lumen_local");
    let (client, connection) = config.connect(NoTls).await.expect("connect");
    tokio::spawn(connection);
    let pid = client
        .query_one("SELECT pg_backend_pid()", &[])
        .await
        .expect("pid")
        .get(0);
    (client, pid)
}

async fn reader() -> (Client, i32) {
    let servers = Servers::from_env().expect("MIRNO_SERVERS");
    let login = servers.postgres.readers.get("lumen_local").expect("reader");
    connect(&login.user, &login.password).await
}

#[tokio::test]
#[ignore = "needs a server"]
async fn the_lock_list_of_a_backend_without_a_transaction_is_not_an_answer() {
    let (inspector, _) = reader().await;
    let (_idle, idle_pid) = reader().await;
    let outcome = read_locks(&inspector, idle_pid).await;
    assert!(
        matches!(outcome, Err(Failure::Unavailable(_))),
        "{outcome:?}"
    );
    // A pid that belongs to nobody is the same.
    let outcome = read_locks(&inspector, 2_000_000_000).await;
    assert!(
        matches!(outcome, Err(Failure::Unavailable(_))),
        "{outcome:?}"
    );
    // The full check refuses to pass it, whatever the scope.
    let outcome = check(&inspector, idle_pid, &ReadScope::default()).await;
    assert!(
        matches!(outcome, Err(Failure::Unavailable(_))),
        "{outcome:?}"
    );
}

#[tokio::test]
#[ignore = "needs a server"]
async fn the_lock_list_of_a_backend_in_a_transaction_is_read() {
    let (inspector, _) = reader().await;
    let (busy, pid) = reader().await;
    busy.batch_execute("BEGIN READ ONLY").await.expect("begin");
    let empty = read_locks(&inspector, pid)
        .await
        .expect("open, nothing locked");
    assert!(empty.locked.is_empty());
    busy.batch_execute("SELECT id FROM core.accounts LIMIT 1")
        .await
        .expect("read");
    let locks = read_locks(&inspector, pid).await.expect("locks");
    assert!(
        locks
            .locked
            .iter()
            .filter_map(|oid| locks.info(*oid))
            .any(|i| i.schema == "core" && i.name == "accounts"),
        "{locks:?}"
    );
    busy.batch_execute("ROLLBACK").await.expect("rollback");
    let outcome = read_locks(&inspector, pid).await;
    assert!(
        matches!(outcome, Err(Failure::Unavailable(_))),
        "{outcome:?}"
    );
}
