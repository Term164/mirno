//! The sample shop: a made-up database for a person who wants to look around first.

use crate::common::*;
use crate::support::*;
use mirno_contracts::*;
use rusqlite::Connection as Sqlite;
use std::path::PathBuf;

fn file(h: &Harness) -> PathBuf {
    h.dir.join(&defaults::defaults().sample.file_name)
}

async fn add(h: &Harness) -> Result<Connection, ServiceError> {
    match h.req(Request::AddSample).await? {
        Response::AddSample { connection } => Ok(connection),
        other => panic!("{other:?}"),
    }
}

async fn remove(h: &Harness, id: &ConnectionId) {
    let connection_id = id.clone();
    call(h, SetupRequest::RemoveConnection { connection_id })
        .await
        .unwrap();
}

/// The projects a person made.
async fn projects(h: &Harness) -> Vec<Project> {
    let built_in = [PROJECT.into(), OTHER_PROJECT.into()];
    match h.req(Request::Bootstrap).await.unwrap() {
        Response::Bootstrap { mut projects, .. } => {
            projects.retain(|p| !built_in.contains(&p.id));
            projects
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn the_sample_is_a_local_connection_like_any_other_and_agents_still_have_to_ask() {
    let h = Harness::new().await;
    let p = project(&h, "Mine").await;
    let connection = add(&h).await.unwrap();
    assert_eq!(connection.project_id, p);
    assert_eq!(connection.environment, Environment::Local);
    assert_eq!(connection.agent_reads, AgentReads::Ask);
    // The setup window can open it, and it is the one new tabs use.
    let (draft, _) = load(&h, &connection.id).await;
    assert_eq!(draft.name, defaults::defaults().sample.name);
    assert_eq!(
        projects(&h).await[0].default_connection_id,
        Some(connection.id)
    );
    let orders: i64 = Sqlite::open(file(&h))
        .unwrap()
        .query_row("SELECT count(*) FROM orders", [], |row| row.get(0))
        .unwrap();
    assert!(orders > 1000);
}

#[tokio::test]
async fn without_a_project_of_its_own_the_sample_makes_the_first_one() {
    let h = Harness::new().await;
    let first = add(&h).await.unwrap();
    let made = projects(&h).await;
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].name, defaults::defaults().sample.project_name);
    assert_eq!(made[0].id, first.project_id);
}

#[tokio::test]
async fn asking_twice_gives_the_same_one_also_at_the_same_time() {
    let h = Harness::new().await;
    let (a, b) = tokio::join!(add(&h), add(&h));
    let (a, b) = (a.unwrap(), b.unwrap());
    assert_eq!(a.id, b.id);
    // What a person changed in it stays.
    Sqlite::open(file(&h))
        .unwrap()
        .execute_batch("UPDATE products SET name = 'Changed' WHERE id = 1")
        .unwrap();
    assert_eq!(add(&h).await.unwrap().id, a.id);
    let name: String = Sqlite::open(file(&h))
        .unwrap()
        .query_row("SELECT name FROM products WHERE id = 1", [], |r| r.get(0))
        .unwrap();
    assert_eq!(name, "Changed");
}

#[tokio::test]
async fn it_never_stands_beside_a_database_of_the_person() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let sample = &defaults::defaults().sample;
    // The name is taken as well, by a project that is in use.
    let p = project(&h, &sample.name).await;
    save(&h, draft(&p, "Own"), keep()).await.unwrap();
    let connection = add(&h).await.unwrap();
    assert_ne!(connection.project_id, p);
    let made = projects(&h).await;
    assert_eq!(made.len(), 2);
    let home = made.iter().find(|p| p.id == connection.project_id).unwrap();
    assert_eq!(home.name, format!("{} 2", sample.name));
    // Once it is gone, its project is free for the next one.
    remove(&h, &connection.id).await;
    assert_eq!(add(&h).await.unwrap().project_id, connection.project_id);
}

#[tokio::test]
async fn removing_it_says_that_its_file_goes_and_deletes_it() {
    let h = Harness::new().await;
    let connection = add(&h).await.unwrap();
    remove(&h, &connection.id).await;
    assert!(h.confirm.removals.lock().unwrap()[0].deletes_file);
    assert!(!file(&h).exists());
    // It can come back, as new.
    let again = add(&h).await.unwrap();
    assert_ne!(again.id, connection.id);
    assert!(file(&h).exists());
}

#[tokio::test]
async fn removing_any_other_connection_leaves_its_file_alone() {
    let h = Harness::new().await;
    let p = project(&h, "Mine").await;
    let own = h.dir.join("own.sqlite");
    Sqlite::open(&own)
        .unwrap()
        .execute_batch("CREATE TABLE t (a)")
        .unwrap();
    let mut d = draft(&p, "Own");
    d.environment = Environment::Local;
    d.endpoint = DraftEndpoint::Sqlite {
        path: own.to_string_lossy().into(),
    };
    let (connection, _, _) = save(&h, d, keep()).await.unwrap();
    remove(&h, &connection.id).await;
    assert!(!h.confirm.removals.lock().unwrap()[0].deletes_file);
    assert!(own.exists());
}

#[tokio::test]
async fn a_file_that_could_not_be_deleted_goes_at_the_next_start() {
    let h = Harness::new().await;
    std::fs::write(file(&h), "left behind").unwrap();
    let h = h.restart().await;
    assert!(!file(&h).exists());
    let connection = add(&h).await.unwrap();
    let h = h.restart().await;
    assert!(file(&h).exists());
    assert!(
        connections_of(&h, &connection.project_id)
            .await
            .iter()
            .any(|c| c.id == connection.id)
    );
}
