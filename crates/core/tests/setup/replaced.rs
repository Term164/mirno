//! A database that is dropped and created again, such as a dump that is made anew each day.

use crate::common::*;
use crate::support::*;
use mirno_contracts::*;
use std::sync::{Arc, atomic::Ordering};

const FIRST: &str = "postgres:7001:16384:primary";
const SECOND: &str = "postgres:7001:20001:primary";

struct Dump {
    h: Harness,
    db: Arc<FakeDb>,
    project: ProjectId,
    connection: Connection,
}

/// A stored connection to a dump that was used once.
async fn dump(change: impl FnOnce(&mut ConnectionDraft)) -> Dump {
    let h = Harness::build(None, |_| {}, true).await;
    let db = add_server(&h, "db.test:5432");
    becomes(&db, FIRST);
    let project = project(&h, "Mine").await;
    let mut d = draft(&project, "Shop");
    d.environment = Environment::ProductionDump;
    d.follows_replaced = true;
    change(&mut d);
    if let DraftEndpoint::Postgres { server } = &d.endpoint {
        *db.name.lock().unwrap() = server.database.clone();
    }
    let (connection, _, _) = save(&h, d, password(SENTINEL)).await.unwrap();
    let dump = Dump {
        h,
        db,
        project,
        connection,
    };
    assert_eq!(dump.query().await, None);
    dump
}

fn becomes(db: &FakeDb, fingerprint: &str) {
    *db.fingerprint.lock().unwrap() = fingerprint.into();
}

impl Dump {
    async fn query(&self) -> Option<ErrorCode> {
        let tab = self.h.artifact(self.connection.id.as_str()).await;
        run_to_end(&self.h, &tab.id).await
    }

    async fn now(&self) -> Connection {
        let all = connections_of(&self.h, &self.project).await;
        all.into_iter()
            .find(|c| c.id == self.connection.id)
            .unwrap()
    }

    async fn check(&self, follows: bool) -> CheckReport {
        let mut d = load(&self.h, &self.connection.id).await.0;
        d.follows_replaced = follows;
        check(&self.h, d, keep()).await
    }
}

#[tokio::test]
async fn a_new_copy_is_used_without_a_question_and_said() {
    let dump = dump(|_| {}).await;
    assert_eq!(dump.now().await.replaced_at, None);
    becomes(&dump.db, SECOND);
    assert_eq!(dump.query().await, None);
    let now = dump.now().await;
    assert!(now.replaced_at.is_some());
    // The tabs that were open go on, because the connection itself did not change.
    assert_eq!(now.revision, dump.connection.revision);
    let events = audit_until(&dump.h.service, "connection").await;
    assert!(events.iter().any(|e| e.outcome == "database_replaced"));
    // The new copy is the known one from here on, also after a restart, and so is the choice.
    let Dump { h, db, .. } = dump;
    let h = h.restart().await;
    let id = dump_id(&h, &now).await;
    assert_eq!(id.replaced_at, None);
    becomes(&db, "postgres:7001:30001:primary");
    let tab = h.artifact(now.id.as_str()).await;
    assert_eq!(run_to_end(&h, &tab.id).await, None);
    assert!(dump_id(&h, &now).await.replaced_at.is_some());
}

async fn dump_id(h: &Harness, of: &Connection) -> Connection {
    let all = connections_of(h, &of.project_id).await;
    all.into_iter().find(|c| c.id == of.id).unwrap()
}

#[tokio::test]
async fn only_the_same_name_on_the_same_server_counts_as_a_new_copy() {
    for (what, fingerprint, name) in [
        ("another server", "postgres:7002:20001:primary", None),
        ("a server that replays", "postgres:7001:20001:standby", None),
        ("another name", SECOND, Some("other")),
    ] {
        let dump = dump(|_| {}).await;
        becomes(&dump.db, fingerprint);
        if let Some(name) = name {
            *dump.db.name.lock().unwrap() = name.into();
        }
        let refused = dump.query().await;
        assert_eq!(refused, Some(ErrorCode::IdentityMismatch), "{what}");
        assert_eq!(dump.now().await.replaced_at, None, "{what}");
        let report = dump.check(true).await;
        assert_eq!(report.identity, IdentityFinding::Different, "{what}");
    }
}

#[tokio::test]
async fn without_the_choice_a_new_copy_is_refused_until_it_is_accepted() {
    let dump = dump(|d| d.follows_replaced = false).await;
    becomes(&dump.db, SECOND);
    assert_eq!(dump.query().await, Some(ErrorCode::IdentityMismatch));
    let report = dump.check(false).await;
    assert_eq!(report.identity, IdentityFinding::Different);
    let report = dump.check(true).await;
    assert_eq!(report.identity, IdentityFinding::Replaced);
    // Making the choice is enough. The copy needs no yes of its own.
    let mut d = edit(&dump.connection, load(&dump.h, &dump.connection.id).await.0);
    d.follows_replaced = true;
    save(&dump.h, d, keep()).await.unwrap();
    assert_eq!(dump.query().await, None);
}

#[tokio::test]
async fn the_choice_is_refused_on_production_and_on_other_engines() {
    let h = Harness::build(None, |_| {}, true).await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let mut d = draft(&p, "Shop");
    d.follows_replaced = true;
    for environment in [Environment::Production, Environment::Unclassified] {
        d.environment = environment;
        let refused = save(&h, d.clone(), password(SENTINEL)).await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::InvalidRequest);
    }
    d.environment = Environment::Sandbox;
    let DraftEndpoint::Postgres { server } = d.endpoint.clone() else {
        panic!()
    };
    d.endpoint = DraftEndpoint::Mysql {
        server: DraftServer {
            schema: None,
            ..server
        },
    };
    let refused = save(&h, d, password(SENTINEL)).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::InvalidRequest);
}

#[tokio::test]
async fn no_session_stays_open_that_would_keep_the_server_from_dropping_it() {
    let dump = dump(|_| {}).await;
    let connect = Request::Connect {
        connection_id: dump.connection.id.clone(),
    };
    dump.h.req(connect).await.unwrap();
    wait_until("every session closed", async || {
        dump.db.open.load(Ordering::SeqCst) == 0
    })
    .await;
}

#[tokio::test]
async fn access_ends_with_the_copy_it_was_given_for() {
    let mut dump = dump(|_| {}).await;
    let thread = match dump
        .h
        .req(Request::CreateThread {
            project_id: dump.project.clone(),
            title: None,
        })
        .await
        .unwrap()
    {
        Response::CreateThread { thread } => thread.id,
        other => panic!("{other:?}"),
    };
    let host = dump.h.service.tool_host(dump.h.agent_actor(&thread));
    let call = || run_call(dump.connection.id.as_str(), "select id from accounts");
    let first = spawn_call(&host, call());
    let asked = next_access_request(&mut dump.h.rx).await;
    resolve(&dump.h, &asked, true).await.unwrap();
    first.await.unwrap().unwrap();
    // The second read needs no question, until there is a new copy.
    host.call(call()).await.unwrap();
    let before = dump.db.executed().len();
    becomes(&dump.db, SECOND);
    assert!(host.call(call()).await.is_err());
    assert_eq!(dump.db.executed().len(), before);
    let again = spawn_call(&host, call());
    let asked = next_access_request(&mut dump.h.rx).await;
    resolve(&dump.h, &asked, true).await.unwrap();
    again.await.unwrap().unwrap();
}

/// An agent asked for access, then a person's own query found a new copy.
async fn asked_for_the_old_copy(on_screen: bool) {
    let mut dump = dump(|_| {}).await;
    let request = Request::CreateThread {
        project_id: dump.project.clone(),
        title: None,
    };
    let Response::CreateThread { thread } = dump.h.req(request).await.unwrap() else {
        panic!()
    };
    let host = dump.h.service.tool_host(dump.h.agent_actor(&thread.id));
    let call = || run_call(dump.connection.id.as_str(), "select id from accounts");
    let waiting = spawn_call(&host, call());
    let asked = next_access_request(&mut dump.h.rx).await;
    let confirm = Arc::clone(&dump.h.confirm);
    confirm.gated.store(on_screen, Ordering::SeqCst);
    let answered = {
        let answer = resolve(&dump.h, &asked, true);
        let replace = async {
            if on_screen {
                confirm.entered.notified().await;
            }
            becomes(&dump.db, SECOND);
            assert_eq!(dump.query().await, None);
            assert!(dump.now().await.replaced_at.is_some());
            confirm.release.notify_one();
        };
        if on_screen {
            tokio::join!(answer, replace).0
        } else {
            replace.await;
            answer.await
        }
    };
    assert!(answered.is_err());
    assert!(waiting.await.unwrap().is_err());
    confirm.gated.store(false, Ordering::SeqCst);

    // The yes was for the old copy, so the next read asks again.
    let before = dump.db.executed().len();
    let again = spawn_call(&host, call());
    let asked = next_access_request(&mut dump.h.rx).await;
    assert_eq!(dump.db.executed().len(), before);
    resolve(&dump.h, &asked, true).await.unwrap();
    again.await.unwrap().unwrap();
}

#[tokio::test]
async fn a_question_about_the_old_copy_ends_with_it() {
    asked_for_the_old_copy(false).await;
}

#[tokio::test]
async fn a_yes_in_a_dialog_about_the_old_copy_gives_no_access_to_the_new_one() {
    asked_for_the_old_copy(true).await;
}

#[tokio::test]
async fn an_agent_that_never_asks_does_not_read_a_copy_its_statement_was_not_checked_on() {
    let dump = dump(|d| {
        d.environment = Environment::Local;
        d.agent_reads = AgentReads::WithoutAsking;
    })
    .await;
    let thread = match dump
        .h
        .req(Request::CreateThread {
            project_id: dump.project.clone(),
            title: None,
        })
        .await
        .unwrap()
    {
        Response::CreateThread { thread } => thread.id,
        other => panic!("{other:?}"),
    };
    let host = dump.h.service.tool_host(dump.h.agent_actor(&thread));
    let call = || run_call(dump.connection.id.as_str(), "select id from accounts");
    host.call(call()).await.unwrap();
    becomes(&dump.db, SECOND);
    let before = dump.db.executed().len();
    assert!(host.call(call()).await.is_err());
    assert_eq!(dump.db.executed().len(), before);
    host.call(call()).await.unwrap();
}

#[tokio::test]
async fn a_new_copy_is_not_used_while_the_access_to_the_old_one_cannot_be_ended() {
    let mut dump = dump(|_| {}).await;
    let request = Request::CreateThread {
        project_id: dump.project.clone(),
        title: None,
    };
    let Response::CreateThread { thread } = dump.h.req(request).await.unwrap() else {
        panic!()
    };
    let host = dump.h.service.tool_host(dump.h.agent_actor(&thread.id));
    let call = || run_call(dump.connection.id.as_str(), "select id from accounts");
    let first = spawn_call(&host, call());
    let asked = next_access_request(&mut dump.h.rx).await;
    resolve(&dump.h, &asked, true).await.unwrap();
    first.await.unwrap().unwrap();

    let raw = rusqlite::Connection::open(dump.h.dir.join("mirno.sqlite3")).unwrap();
    raw.execute_batch(
        "CREATE TRIGGER no_end BEFORE UPDATE ON grants BEGIN SELECT RAISE(FAIL, 'no'); END;",
    )
    .unwrap();
    becomes(&dump.db, SECOND);
    let before = dump.db.executed().len();
    for _ in 0..2 {
        assert!(host.call(call()).await.is_err());
    }
    assert_eq!(dump.db.executed().len(), before);
    assert_eq!(dump.now().await.replaced_at, None);

    // Once it can be written down, the copy is used and a person is asked again.
    raw.execute_batch("DROP TRIGGER no_end").unwrap();
    assert!(host.call(call()).await.is_err());
    assert!(dump.now().await.replaced_at.is_some());
    let again = spawn_call(&host, call());
    let asked = next_access_request(&mut dump.h.rx).await;
    resolve(&dump.h, &asked, true).await.unwrap();
    again.await.unwrap().unwrap();
}

#[tokio::test]
async fn the_question_about_reading_says_that_new_copies_are_read_too() {
    for follows in [true, false] {
        let dump = dump(|d| {
            d.environment = Environment::Local;
            d.agent_reads = AgentReads::WithoutAsking;
            d.follows_replaced = follows;
        })
        .await;
        let asked = dump.h.confirm.readings.lock().unwrap();
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].follows_replaced, follows);
    }
}
