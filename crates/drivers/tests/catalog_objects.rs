#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]

//! Checks, and the statements that made a view or a trigger. A SQLite file holds no functions.

mod common;

use common::*;
use mirno_contracts::{DatabaseObjects, DefinedObject, RoutineKind};
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(5);

#[tokio::test]
async fn checks_are_listed_and_a_view_and_a_trigger_give_their_statement() {
    let dir = tempfile::tempdir().expect("dir");
    let path = make_db(
        dir.path(),
        "objects.sqlite",
        "CREATE TABLE jobs (id INTEGER PRIMARY KEY, a INTEGER CHECK (a > 0), b INTEGER,
           CONSTRAINT ordered CHECK (a < b));
         CREATE VIEW busy AS SELECT id FROM jobs WHERE a > 1;
         CREATE TRIGGER jobs_touch AFTER INSERT ON jobs BEGIN UPDATE jobs SET a = 1; END;",
    );
    let mut session = open(&path).await;
    let tables = session.catalog(TIMEOUT).await.expect("catalog");
    let checks: Vec<_> = tables
        .iter()
        .flat_map(|table| &table.checks)
        .map(|check| (check.name.as_deref(), check.condition.as_str()))
        .collect();
    assert_eq!(checks, [(None, "a > 0"), (Some("ordered"), "a < b")]);
    assert_eq!(
        session.objects(TIMEOUT).await.expect("objects"),
        DatabaseObjects::default()
    );

    let main = || "main".to_owned();
    for (object, expected) in [
        (
            DefinedObject::View {
                schema: main(),
                name: "busy".into(),
            },
            Some("CREATE VIEW busy AS SELECT id FROM jobs WHERE a > 1"),
        ),
        (
            DefinedObject::Trigger {
                schema: main(),
                table: "jobs".into(),
                name: "jobs_touch".into(),
            },
            Some("CREATE TRIGGER jobs_touch AFTER INSERT ON jobs BEGIN UPDATE jobs SET a = 1; END"),
        ),
        (
            DefinedObject::View {
                schema: main(),
                name: "jobs".into(),
            },
            None,
        ),
        (
            DefinedObject::Routine {
                schema: main(),
                name: "busy".into(),
                routine: RoutineKind::Function,
                arguments: String::new(),
            },
            None,
        ),
    ] {
        let found = session.definition(object, TIMEOUT).await.expect("read");
        assert_eq!(found.as_deref(), expected);
    }
}
