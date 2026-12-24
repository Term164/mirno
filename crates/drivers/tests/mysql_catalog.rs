//! Catalog and explain.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]

mod common;
mod my_support;

use mirno_contracts::{DefinedObject, ErrorCode, RelationKind, RoutineKind, TableRef};
use mirno_drivers::{ReadScope, SessionRole};
use my_support::*;
use std::time::{Duration, Instant};

const SETUP: &str = "CREATE TABLE parent (id INT PRIMARY KEY, code VARCHAR(10) NOT NULL COMMENT 'Short code.', UNIQUE KEY parent_code (code)) COMMENT='Parents.';;\
    CREATE TABLE child (a INT NOT NULL, b INT NOT NULL, parent_id INT, note TEXT, \
      doubled INT GENERATED ALWAYS AS (a * 2) VIRTUAL, \
      PRIMARY KEY (b, a), KEY child_parent (parent_id, a), KEY child_expr ((a + b)), \
      CONSTRAINT child_fk FOREIGN KEY (parent_id) REFERENCES parent (id)) ENGINE=InnoDB;;\
    CREATE TABLE Mixed_Case (Id INT PRIMARY KEY) ENGINE=MyISAM;;\
    CREATE VIEW v_child AS SELECT a, b FROM child;;\
    CREATE TRIGGER child_audit BEFORE INSERT ON child FOR EACH ROW SET NEW.note = 'x';;\
    INSERT INTO parent VALUES (1, 'p1'), (2, 'p2')";

#[tokio::test]
#[ignore = "needs a server"]
async fn catalog_describes_tables_views_keys_and_generated_columns() {
    let scratch = Scratch::with(SETUP).await;
    let mut session = scratch.agent().await;
    let tables = session
        .catalog(Duration::from_secs(10))
        .await
        .expect("catalog");
    let names: Vec<&str> = tables.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["Mixed_Case", "child", "parent", "v_child"]);
    assert!(tables.iter().all(|t| t.schema == scratch.database));

    let parent = tables.iter().find(|t| t.name == "parent").unwrap();
    assert_eq!(parent.kind, RelationKind::Table);
    assert_eq!(parent.comment.as_deref(), Some("Parents."));
    assert_eq!(parent.columns[0].name, "id");
    assert_eq!(parent.columns[0].primary_key_position, Some(1));
    assert!(!parent.columns[1].nullable);
    assert_eq!(parent.columns[1].comment.as_deref(), Some("Short code."));
    assert!(
        parent
            .indexes
            .iter()
            .any(|i| i.name == "parent_code" && i.unique && i.columns == ["code"])
    );

    let child = tables.iter().find(|t| t.name == "child").unwrap();
    let column = |n: &str| child.columns.iter().find(|c| c.name == n).unwrap();
    assert_eq!(column("b").primary_key_position, Some(1));
    assert_eq!(column("a").primary_key_position, Some(2));
    assert!(column("doubled").generated);
    assert!(!column("a").generated);
    assert!(column("parent_id").nullable);
    assert_eq!(child.foreign_keys.len(), 1);
    assert_eq!(child.foreign_keys[0].referenced_table, "parent");
    assert_eq!(child.foreign_keys[0].referenced_columns, ["id"]);
    let expression = child
        .indexes
        .iter()
        .find(|i| i.name == "child_expr")
        .expect("functional index");
    assert_eq!(expression.columns.len(), 1);
    assert!(expression.columns[0].starts_with('('));
    // A trigger is invisible to an account that cannot read triggers: a known limit.
    assert!(child.triggers.is_empty());

    let view = tables.iter().find(|t| t.name == "v_child").unwrap();
    assert_eq!(view.kind, RelationKind::View);
    assert_eq!(view.approximate_rows, None);
    assert_eq!(view.comment, None);
    // Names keep their case and a binary-collated information schema does not hide them.
    let mixed = tables.iter().find(|t| t.name == "Mixed_Case").unwrap();
    assert_eq!(mixed.columns[0].name, "Id");
    drop(session);
    scratch.cleanup().await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_column_says_which_values_it_takes_when_the_definition_lists_them() {
    let scratch = Scratch::with(
        "CREATE TABLE picks (id INT PRIMARY KEY, \
           mood ENUM('fine', 'it''s ok') NOT NULL, \
           state VARCHAR(16) CHECK (state IN ('on', 'it''s off')), \
           phase VARCHAR(16) CHECK (phase IN ('open', 'on hold')), \
           level INT, plain VARCHAR(16), \
           loose VARCHAR(16), CONSTRAINT loose_list CHECK (loose IN ('a')) NOT ENFORCED, \
           CONSTRAINT levels CHECK (level IN (-1, 0, 1)), \
           CONSTRAINT other CHECK (plain <> 'x'))",
    )
    .await;
    let mut session = scratch.agent().await;
    let tables = session.catalog(Duration::from_secs(10)).await.unwrap();
    let choices: Vec<_> = tables[0]
        .columns
        .iter()
        .map(|c| (c.name.as_str(), c.choices.join("|")))
        .filter(|(_, choices)| !choices.is_empty())
        .collect();
    // MySQL gives the check of `state` with backslashes that could mean two things, because one of
    // its values has a quote. No list is better than a wrong one.
    let expected = [
        ("mood", "fine|it's ok"),
        ("phase", "open|on hold"),
        ("level", "-1|0|1"),
    ];
    let found: Vec<_> = choices
        .iter()
        .map(|(name, all)| (*name, all.as_str()))
        .collect();
    assert_eq!(found, expected);
    drop(session);
    scratch.cleanup().await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn catalog_never_lists_the_server_schemas_or_other_databases_and_hides_unreadable_columns() {
    let scratch = Scratch::bare().await;
    scratch
        .admin_script("CREATE TABLE t (id INT PRIMARY KEY, name TEXT, secret TEXT)")
        .await;
    for grant in [
        "GRANT SELECT (id, name) ON `{db}`.t TO '{user}'@'%'",
        "GRANT SELECT ON performance_schema.metadata_locks TO '{user}'@'%'",
    ] {
        scratch.grant(grant).await;
    }
    let mut session = scratch.agent().await;
    let tables = session
        .catalog(Duration::from_secs(10))
        .await
        .expect("catalog");
    assert_eq!(tables.len(), 1);
    assert!(tables[0].schema == scratch.database);
    let columns: Vec<&str> = tables[0].columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(columns, ["id", "name"]);
    drop(session);
    scratch.cleanup().await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn the_row_counts_are_estimates_and_the_big_table_is_cheap() {
    let mut session = fixture("lumen_production").await;
    let started = Instant::now();
    let tables = session
        .catalog(Duration::from_secs(10))
        .await
        .expect("catalog");
    assert!(started.elapsed() < Duration::from_secs(5));
    let samples = tables
        .iter()
        .find(|t| t.name == "activity_samples")
        .expect("samples");
    assert!(samples.approximate_rows.unwrap_or(0) > 100_000);
    let accounts = tables.iter().find(|t| t.name == "accounts").unwrap();
    assert!(!accounts.columns.iter().any(|c| c.name == "recovery_code"));
}

#[tokio::test]
#[ignore = "needs a server"]
async fn explain_returns_a_plan_without_running_the_statement() {
    let scratch = Scratch::with(SETUP).await;
    let mut session = scratch.agent().await;
    let started = Instant::now();
    let mirno_drivers::Plan { nodes, raw } = session
        .explain(mirno_drivers::ExplainRequest { sql: "SELECT p.code FROM parent p JOIN child c ON c.parent_id = p.id WHERE p.id = ? AND SLEEP(30) = 0".to_owned(), params: vec![mirno_contracts::QueryParam {
                label: "id".to_owned(),
                param_type: mirno_contracts::ColumnType::Int,
                value: Some(mirno_contracts::Cell::Int { v: "1".to_owned() }),
            }], scope: ReadScope::default(), names: None, timeout: Duration::from_secs(10) })
        .await
        .expect("explain");
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "the statement was run"
    );
    assert!(!nodes.is_empty());
    assert!(raw.starts_with("->"), "{raw}");
    fn walk(nodes: &[mirno_contracts::ExplainNode], depth: usize) -> usize {
        nodes
            .iter()
            .map(|n| depth.max(walk(&n.children, depth + 1)))
            .max()
            .unwrap_or(depth)
    }
    assert!(walk(&nodes, 1) >= 2);

    // What is not a plain read is not explained, and nothing is changed.
    let before = scratch.snapshot().await;
    for sql in [
        "INSERT INTO parent VALUES (9, 'z')",
        "DELETE FROM parent",
        "EXPLAIN ANALYZE SELECT * FROM parent",
        "SET @a = 1",
        "SELECT 1; SELECT 2",
    ] {
        let result = session
            .explain(mirno_drivers::ExplainRequest {
                sql: sql.to_owned(),
                params: Vec::new(),
                scope: ReadScope::default(),
                names: None,
                timeout: Duration::from_secs(5),
            })
            .await;
        assert!(result.is_err(), "{sql}");
    }
    assert_eq!(scratch.snapshot().await, before);
    // A statement outside the scope is not explained either.
    let scope = ReadScope {
        tables: Some(vec![TableRef {
            schema: scratch.database.clone(),
            name: "parent".to_owned(),
        }]),
        denied_columns: Vec::new(),
    };
    let error = session
        .explain(mirno_drivers::ExplainRequest {
            sql: "SELECT * FROM child".to_owned(),
            params: Vec::new(),
            scope,
            names: None,
            timeout: Duration::from_secs(5),
        })
        .await
        .expect_err("outside the scope");
    assert_eq!(error.code, ErrorCode::PermissionDenied, "{error:?}");
    drop(session);
    scratch.cleanup().await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn functions_and_code_are_shown_to_an_account_with_rights_on_them() {
    let scratch = Scratch::with(
        "CREATE TABLE jobs (id INT PRIMARY KEY, a INT, b INT, CONSTRAINT ordered CHECK (a < b));;\
         CREATE VIEW busy AS SELECT id FROM jobs WHERE a > 1;;\
         CREATE TRIGGER jobs_touch BEFORE INSERT ON jobs FOR EACH ROW SET NEW.a = 1;;\
         CREATE FUNCTION plus_one(n INT) RETURNS INT DETERMINISTIC RETURN n + 1;;\
         CREATE PROCEDURE tidy(IN most INT, OUT gone INT) SET gone = most",
    )
    .await;
    let limit = Duration::from_secs(10);
    let mut session = scratch.agent().await;
    let tables = session.catalog(limit).await.unwrap();
    let jobs = tables.iter().find(|t| t.name == "jobs").unwrap();
    assert_eq!(jobs.checks[0].name.as_deref(), Some("ordered"));
    assert!(jobs.checks[0].condition.contains("`a` < `b`"));
    // An account that may only read does not see them, and the list says so.
    let objects = session.objects(limit).await.unwrap();
    assert!(objects.routines.is_empty());
    assert!(objects.incomplete.is_some());
    let function = DefinedObject::Routine {
        schema: scratch.database.clone(),
        name: "plus_one".into(),
        routine: RoutineKind::Function,
        arguments: "n int".into(),
    };
    assert_eq!(
        session.definition(function.clone(), limit).await.unwrap(),
        None
    );
    drop(session);

    scratch
        .grant("GRANT SHOW_ROUTINE ON *.* TO '{user}'@'%'")
        .await;
    scratch
        .grant("GRANT TRIGGER ON `{db}`.* TO '{user}'@'%'")
        .await;
    let mut session = scratch.open(SessionRole::Console).await.unwrap();
    let objects = session.objects(limit).await.unwrap();
    let routines: Vec<_> = objects
        .routines
        .iter()
        .map(|r| (r.name.as_str(), r.kind, r.arguments.as_str()))
        .collect();
    assert_eq!(
        routines,
        [
            ("plus_one", RoutineKind::Function, "n int"),
            ("tidy", RoutineKind::Procedure, "IN most int, OUT gone int"),
        ]
    );
    assert_eq!(objects.routines[0].returns.as_deref(), Some("int"));
    let database = || scratch.database.clone();
    for (object, part) in [
        (function, "n + 1"),
        (
            DefinedObject::View {
                schema: database(),
                name: "busy".into(),
            },
            "`jobs`",
        ),
        (
            DefinedObject::Trigger {
                schema: database(),
                table: "jobs".into(),
                name: "jobs_touch".into(),
            },
            "SET NEW.a = 1",
        ),
    ] {
        let found = session.definition(object.clone(), limit).await.unwrap();
        assert!(found.is_some_and(|sql| sql.contains(part)), "{object:?}");
    }
    drop(session);
    scratch.cleanup().await;
}
