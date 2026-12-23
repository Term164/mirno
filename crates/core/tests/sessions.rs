#![allow(clippy::unwrap_used, clippy::expect_used, reason = "tests")]
//! How database sessions are kept, checked and closed.

mod common;
use common::*;
use mirno_contracts::*;
use mirno_drivers::DriverError;
use std::{sync::atomic::Ordering, time::Duration};

const SQL: &str = "select id, name from accounts";

async fn finish(h: &mut Harness, artifact: &ArtifactId) -> Option<QueryEvent> {
    let (query, _) = h.run(artifact, SQL).await.unwrap();
    let mut seen = watch_query(&mut h.rx, Some(&h.session), &query, true).await;
    seen.terminals.pop()
}

/// Waits up to ten seconds, well past the idle time and the pause between two looks for it.
async fn eventually(what: &str, condition: impl Fn() -> bool) {
    for _ in 0..1000 {
        if condition() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never happened: {what}");
}

#[tokio::test]
async fn a_session_the_server_closed_is_replaced_and_the_query_runs() {
    let mut h = Harness::new().await;
    let tab = h.artifact(SANDBOX).await;
    let db = h.db(SANDBOX);
    assert!(matches!(
        finish(&mut h, &tab.id).await,
        Some(QueryEvent::Finished { .. })
    ));
    let opened = db.connects.load(Ordering::SeqCst);
    // Overnight, or after a restart of the server.
    db.closed_up_to.store(opened, Ordering::SeqCst);
    assert!(matches!(
        finish(&mut h, &tab.id).await,
        Some(QueryEvent::Finished { .. })
    ));
    assert_eq!(db.connects.load(Ordering::SeqCst), opened + 1);
}

#[tokio::test]
async fn another_database_behind_a_reused_session_is_still_refused() {
    let mut h = Harness::new().await;
    let tab = h.artifact(SANDBOX).await;
    finish(&mut h, &tab.id).await;
    *h.db(SANDBOX).fingerprint.lock().unwrap() = "another".into();
    let Some(QueryEvent::Failed { error, .. }) = finish(&mut h, &tab.id).await else {
        panic!("it ran on another database");
    };
    assert_eq!(error.code, ErrorCode::IdentityMismatch);
    assert_eq!(h.db(SANDBOX).executed().len(), 1);
}

#[tokio::test]
async fn disconnecting_stops_the_running_query_and_keeps_no_session() {
    let mut h = Harness::new().await;
    let tab = h.artifact(SANDBOX).await;
    let db = h.db(SANDBOX);
    db.set_behavior(|_| Behavior::Hang);
    let (query, _) = h.run(&tab.id, SQL).await.unwrap();
    eventually("the query starts", || !db.executed().is_empty()).await;
    h.req(Request::Disconnect {
        connection_id: SANDBOX.into(),
    })
    .await
    .unwrap();
    let seen = watch_query(&mut h.rx, None, &query, false).await;
    let [QueryEvent::Failed { error, .. }] = &seen.terminals[..] else {
        panic!("{:?}", seen.terminals);
    };
    assert_eq!(error.code, ErrorCode::Disconnected);
    eventually("every session is closed", || {
        db.open.load(Ordering::SeqCst) == 0
    })
    .await;
}

#[tokio::test]
async fn tab_sessions_are_limited_and_closed_when_nobody_uses_them() {
    let mut h = Harness::build(
        None,
        |options| {
            options.limits.sessions.consoles_max = 2;
            options.limits.sessions.console_idle_ms = 1500;
        },
        false,
    )
    .await;
    let db = h.db(SANDBOX);
    let mut tabs = Vec::new();
    for _ in 0..5 {
        let tab = h.artifact(SANDBOX).await;
        finish(&mut h, &tab.id).await;
        tabs.push(tab.id);
    }
    // Two are kept beside the one that was just used. One more reads the definitions.
    assert!(
        db.open.load(Ordering::SeqCst) <= 4,
        "{}",
        db.open.load(Ordering::SeqCst)
    );
    // A tab whose session was closed simply gets another.
    assert!(matches!(
        finish(&mut h, &tabs[0]).await,
        Some(QueryEvent::Finished { .. })
    ));
    // Nothing runs any more, and the sessions of the tabs still go.
    eventually("the tab sessions are closed", || {
        db.open.load(Ordering::SeqCst) <= 1
    })
    .await;
}

#[tokio::test]
async fn an_old_agent_session_is_replaced_so_its_rights_are_checked_again() {
    let connects = |max_age: u64| async move {
        let mut h = Harness::build(
            None,
            |options| options.limits.sessions.agent_max_age_ms = max_age,
            false,
        )
        .await;
        let thread = h.thread().await;
        let host = h.service.tool_host(h.agent_actor(&thread));
        for _ in 0..3 {
            host.call(ToolCall::RunReadQuery {
                connection_id: LOCAL.into(),
                sql: SQL.into(),
                params: vec![],
                title: "Check".into(),
                note: None,
            })
            .await
            .unwrap();
            while h.rx.try_recv().is_ok() {}
        }
        h.db(LOCAL).connects.load(Ordering::SeqCst)
    };
    let (kept, replaced) = (connects(60_000).await, connects(0).await);
    assert_eq!(replaced, kept + 2);
}

async fn status(h: &Harness) -> ConnectionStatus {
    let Response::Bootstrap { connections, .. } = h.req(Request::Bootstrap).await.unwrap() else {
        panic!("a different response")
    };
    let local = |c: &&Connection| c.id == LOCAL.into();
    let found = connections.iter().find(local);
    found.unwrap().status.clone()
}

#[tokio::test]
async fn a_connection_never_stays_at_indexing_when_its_tables_cannot_be_read() {
    let h = Harness::new().await;
    let refresh = || {
        h.req(Request::GetCatalog {
            connection_id: LOCAL.into(),
            refresh: true,
        })
    };
    let fail = |failure| *h.db(LOCAL).catalog_failure.lock().unwrap() = failure;
    let broken = || Some(DriverError::new(ErrorCode::TimedOut, "Too slow."));
    fail(broken());
    refresh().await.unwrap_err();
    assert!(matches!(status(&h).await, ConnectionStatus::Failed { .. }));
    fail(None);
    refresh().await.unwrap();
    assert!(matches!(
        status(&h).await,
        ConnectionStatus::Connected { .. }
    ));
    // Queries have sessions of their own, so the connection is still in use.
    fail(broken());
    refresh().await.unwrap_err();
    assert!(matches!(
        status(&h).await,
        ConnectionStatus::Connected { .. }
    ));
}
