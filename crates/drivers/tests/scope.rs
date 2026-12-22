#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]

mod common;

use common::*;
use mirno_contracts::{Cell, ErrorCode, TableRef};
use mirno_drivers::{DeniedColumn, DriverError, ReadScope, Session};
use std::time::Duration;

const SCHEMA: &str = r"
CREATE TABLE t (
  id INTEGER PRIMARY KEY, name TEXT, secret TEXT,
  gen TEXT GENERATED ALWAYS AS (secret || '!') VIRTUAL,
  gen2 TEXT GENERATED ALWAYS AS (name || '?') STORED,
  note TEXT
);
CREATE TABLE u (id INTEGER PRIMARY KEY, tid INTEGER REFERENCES t (id), secret TEXT, label TEXT);
CREATE TABLE pk (secret INTEGER PRIMARY KEY, label TEXT);
CREATE INDEX t_lower ON t (lower(secret));
CREATE INDEX t_partial ON t (name) WHERE secret IS NOT NULL;
CREATE VIEW v AS SELECT id, name, secret AS s FROM t;
CREATE VIEW w AS SELECT * FROM t;
CREATE VIEW safe AS SELECT id, name FROM t;
CREATE VIEW vv AS SELECT s FROM v;
CREATE VIRTUAL TABLE ft USING fts5(name, secret, content='t', content_rowid='id');
CREATE VIRTUAL TABLE rt USING rtree(id, x0, x1);
";

fn seed(tag: &str) -> String {
    format!(
        "INSERT INTO t (id, name, secret, note) VALUES (1, 'ann', 'S1-{tag}', 'n1'), (2, 'bob', 'S2-{tag}', 'n2'), (3, 'cy', NULL, 'n3');
         INSERT INTO u VALUES (1, 1, 'U1-{tag}', 'l1'), (2, 2, 'U2-{tag}', 'l2');
         INSERT INTO pk VALUES ({}, 'p1'), ({}, 'p2');
         INSERT INTO ft (rowid, name, secret) SELECT id, name, secret FROM t;
         INSERT INTO rt VALUES (1, 0.0, 1.0);",
        tag.len() * 1000 + 7,
        tag.len() * 1000 + 9
    )
}

struct Pair {
    _dir: tempfile::TempDir,
    a: Box<dyn Session>,
    b: Box<dyn Session>,
}

async fn pair() -> Pair {
    let dir = tempfile::tempdir().expect("dir");
    let pa = make_db(
        dir.path(),
        "a.sqlite",
        &format!("{SCHEMA}{}", seed("alpha")),
    );
    let pb = make_db(
        dir.path(),
        "b.sqlite",
        &format!("{SCHEMA}{}", seed("zz-different-length")),
    );
    Pair {
        a: open(&pa).await,
        b: open(&pb).await,
        _dir: dir,
    }
}

fn table(name: &str) -> TableRef {
    TableRef {
        schema: "main".to_owned(),
        name: name.to_owned(),
    }
}

fn denied() -> ReadScope {
    ReadScope {
        tables: None,
        denied_columns: ["t", "u", "pk"]
            .iter()
            .map(|t| DeniedColumn {
                table: Some(table(t)),
                column: "SeCrEt".to_owned(),
            })
            .collect(),
    }
}

async fn with_scope(
    session: &mut dyn Session,
    sql: &str,
    scope: &ReadScope,
) -> Result<Vec<Vec<Cell>>, DriverError> {
    let mut query = read_query(sql);
    query.scope = scope.clone();
    run_query(session, query).await.map(|c| c.rows)
}

const REFUSED: &[&str] = &[
    "SELECT secret FROM t",
    "SELECT SECRET FROM T",
    "SELECT \"secret\" FROM main.t",
    "SELECT * FROM t",
    "SELECT t.* FROM t",
    "SELECT a.* FROM t AS a",
    "SELECT gen FROM t",
    "SELECT count(secret) FROM t",
    "SELECT id FROM t WHERE secret = 'S1-alpha'",
    "SELECT id FROM t WHERE secret IS NOT NULL",
    "SELECT id FROM t WHERE lower(secret) = 's1-alpha'",
    "SELECT id FROM t ORDER BY secret",
    "SELECT id FROM t ORDER BY 1, lower(secret)",
    "SELECT count(*) FROM t GROUP BY secret",
    "SELECT id FROM t GROUP BY id HAVING max(secret) > 'a'",
    "SELECT s FROM v",
    "SELECT * FROM v",
    "SELECT id FROM v WHERE s = 'x'",
    "SELECT * FROM w",
    "SELECT s FROM vv",
    "WITH c AS (SELECT secret AS x FROM t) SELECT x FROM c",
    "SELECT x FROM (SELECT secret AS x FROM t)",
    "SELECT json_object('k', secret) FROM t",
    "SELECT (SELECT secret FROM t LIMIT 1)",
    "SELECT EXISTS (SELECT 1 FROM t WHERE secret LIKE 'S%')",
    "SELECT id FROM t UNION SELECT secret FROM t",
    "SELECT length(secret) FROM t",
    "SELECT row_number() OVER (ORDER BY secret) FROM t",
    "SELECT * FROM u",
    "SELECT secret FROM pk",
    "SELECT rowid FROM pk",
    "SELECT _rowid_ FROM pk",
    "SELECT oid FROM pk",
    "SELECT * FROM pk",
    "SELECT a.id FROM t a JOIN u b ON a.secret = b.secret",
    "SELECT a.id FROM t a JOIN u b USING (secret)",
    "SELECT a.id FROM t a NATURAL JOIN u b",
    "SELECT a.id FROM t a natural\njoin u b",
    "SELECT * FROM ft",
    "SELECT name FROM ft WHERE ft MATCH 'ann'",
    "SELECT rowid FROM ft",
    "SELECT * FROM ft_data",
    "SELECT * FROM ft_config",
    "SELECT * FROM rt",
    "SELECT * FROM dbstat",
    // The keyword scan ignores quoting on purpose, so even a string literal is refused.
    "SELECT 'a USING b'",
];

const ALLOWED: &[&str] = &[
    "SELECT id, name FROM t ORDER BY id",
    "SELECT count(*) FROM t",
    "SELECT count(*) FROM pk",
    "SELECT rowid, name FROM t",
    "SELECT id, name FROM safe ORDER BY id",
    "SELECT * FROM safe",
    "SELECT id, tid, label FROM u ORDER BY id",
    "SELECT label FROM pk ORDER BY label",
    "SELECT a.id, b.label FROM t a JOIN u b ON a.id = b.tid ORDER BY a.id",
    "WITH c AS (SELECT id, name FROM t) SELECT * FROM c ORDER BY id",
    "SELECT name, (SELECT count(*) FROM u WHERE u.tid = t.id) FROM t ORDER BY id",
];

#[tokio::test]
async fn a_column_denied_in_any_table_is_refused_like_one_denied_by_table() {
    let mut p = pair().await;
    let anywhere = ReadScope {
        tables: None,
        denied_columns: vec![DeniedColumn {
            table: None,
            column: "SeCrEt".to_owned(),
        }],
    };
    for sql in REFUSED {
        let error = with_scope(p.a.as_mut(), sql, &anywhere)
            .await
            .expect_err(sql);
        assert_eq!(error.code, ErrorCode::PermissionDenied, "{sql}");
        assert!(!error.message.contains("alpha"), "{sql}");
    }
    for sql in ALLOWED {
        with_scope(p.a.as_mut(), sql, &anywhere).await.expect(sql);
    }
}

#[tokio::test]
async fn denied_columns_are_refused_by_the_engine_in_every_shape() {
    let mut p = pair().await;
    for sql in REFUSED {
        for session in [&mut p.a, &mut p.b] {
            let error = with_scope(session.as_mut(), sql, &denied())
                .await
                .expect_err(sql);
            assert_eq!(
                error.code,
                ErrorCode::PermissionDenied,
                "{sql}: {}",
                error.message
            );
            assert!(
                !error.message.contains("S1-") && !error.message.contains("alpha"),
                "{sql}"
            );
            assert!(!error.session_lost, "{sql}");
        }
        let planned =
            p.a.explain(mirno_drivers::ExplainRequest {
                sql: (*sql).to_owned(),
                params: Vec::new(),
                scope: denied(),
                names: None,
                timeout: Duration::from_secs(5),
            })
            .await;
        assert!(planned.is_err(), "explain must refuse too: {sql}");
    }
    // Refusals name the thing, never a value.
    let error = with_scope(p.a.as_mut(), "SELECT secret FROM t", &denied())
        .await
        .expect_err("x");
    assert_eq!(
        error.message,
        "Reading column t.secret is not allowed here."
    );
    let error = with_scope(p.a.as_mut(), "SELECT * FROM ft", &denied())
        .await
        .expect_err("x");
    assert!(
        error.message.starts_with("Reading table "),
        "{}",
        error.message
    );
}

#[tokio::test]
async fn independent_queries_still_run_and_never_see_the_denied_values() {
    let mut p = pair().await;
    for sql in ALLOWED {
        let a = with_scope(p.a.as_mut(), sql, &denied())
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"));
        let b = with_scope(p.b.as_mut(), sql, &denied())
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"));
        assert_eq!(a, b, "output depends on denied values: {sql}");
    }
}

#[tokio::test]
async fn differential_denied_values_never_change_any_output() {
    // Every shape runs on two databases whose denied values differ. Either both are refused,
    // or both succeed with identical output.
    let mut p = pair().await;
    let extra = [
        "SELECT id FROM t WHERE id IN (SELECT id FROM t)",
        "SELECT id, note FROM t WHERE note != 'x' ORDER BY id DESC",
        "SELECT count(*), min(id), max(id) FROM t",
        "SELECT id FROM t INDEXED BY t_partial",
        "SELECT id FROM t INDEXED BY t_lower",
        "SELECT name FROM t NOT INDEXED",
        "SELECT * FROM t WHERE rowid = 1",
        "SELECT sum(rowid) FROM pk",
        "SELECT json_group_array(name) FROM t",
        "SELECT t.id FROM t, u WHERE t.id = u.tid",
        "SELECT id FROM t EXCEPT SELECT tid FROM u",
        "SELECT typeof(gen2), id FROM t",
        "SELECT hex(x'0000'), id FROM t",
    ];
    let mut compared = 0;
    for sql in REFUSED.iter().chain(ALLOWED).chain(&extra) {
        let a = with_scope(p.a.as_mut(), sql, &denied()).await;
        let b = with_scope(p.b.as_mut(), sql, &denied()).await;
        match (a, b) {
            (Ok(a), Ok(b)) => {
                assert_eq!(a, b, "output depends on a denied value: {sql}");
                compared += 1;
            }
            (Err(a), Err(b)) => assert_eq!(a.code, b.code, "{sql}"),
            (a, b) => panic!("{sql}: {:?} vs {:?}", a.err(), b.err()),
        }
    }
    assert!(compared >= ALLOWED.len());
}

#[tokio::test]
async fn the_table_list_is_enforced_and_views_need_listing() {
    let mut p = pair().await;
    let only = |names: &[&str]| ReadScope {
        tables: Some(names.iter().map(|n| table(n)).collect()),
        denied_columns: Vec::new(),
    };
    let s = p.a.as_mut();
    assert!(
        with_scope(s, "SELECT id FROM t", &only(&["t"]))
            .await
            .is_ok()
    );
    for sql in [
        "SELECT id FROM u",
        "SELECT * FROM sqlite_schema",
        "SELECT t.id FROM t JOIN u ON u.tid = t.id",
        "SELECT (SELECT count(*) FROM u)",
    ] {
        let error = with_scope(s, sql, &only(&["t"])).await.expect_err(sql);
        assert_eq!(
            error.code,
            ErrorCode::PermissionDenied,
            "{sql}: {}",
            error.message
        );
    }
    // A view must be listed itself, even when its base table is listed.
    let error = with_scope(s, "SELECT id FROM safe", &only(&["t"]))
        .await
        .expect_err("view");
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    // A listed view may read its base tables.
    let rows = with_scope(s, "SELECT id, name FROM safe ORDER BY id", &only(&["safe"]))
        .await
        .expect("listed view");
    assert_eq!(rows.len(), 3);
    assert!(
        with_scope(s, "SELECT id FROM t", &only(&["safe"]))
            .await
            .is_err()
    );
    // The schema must match, and names compare case-insensitively.
    let wrong_schema = ReadScope {
        tables: Some(vec![TableRef {
            schema: "other".to_owned(),
            name: "t".to_owned(),
        }]),
        denied_columns: Vec::new(),
    };
    assert!(
        with_scope(s, "SELECT id FROM t", &wrong_schema)
            .await
            .is_err()
    );
    assert!(
        with_scope(s, "SELECT id FROM T", &only(&["t"]))
            .await
            .is_ok()
    );
    // Denied columns win over a listed view.
    let both = ReadScope {
        tables: Some(vec![table("safe"), table("v")]),
        denied_columns: denied().denied_columns,
    };
    assert!(
        with_scope(s, "SELECT id, name FROM safe", &both)
            .await
            .is_ok()
    );
    // A view that mentions a denied column anywhere in its body is refused whole, even when the
    // outer query asks only for other columns: the engine reports every column the view reads.
    for sql in ["SELECT s FROM v", "SELECT id, name FROM v"] {
        let error = with_scope(s, sql, &both).await.expect_err(sql);
        assert_eq!(error.code, ErrorCode::PermissionDenied, "{sql}");
    }
}

#[tokio::test]
async fn a_scope_never_leaks_into_the_next_query() {
    let mut p = pair().await;
    let s = p.a.as_mut();
    assert!(
        with_scope(s, "SELECT secret FROM t", &denied())
            .await
            .is_err()
    );
    let plain = run(s, "SELECT secret FROM t ORDER BY id")
        .await
        .expect("unscoped read works again");
    assert_eq!(plain.rows[0][0], Cell::text("S1-alpha"));
    assert!(
        s.explain(mirno_drivers::ExplainRequest {
            sql: "SELECT secret FROM t".to_owned(),
            params: Vec::new(),
            scope: ReadScope::default(),
            names: None,
            timeout: Duration::from_secs(5)
        })
        .await
        .is_ok()
    );
    // The driver's own catalog reads are never scoped.
    let tables = s.catalog(Duration::from_secs(5)).await.expect("catalog");
    assert!(tables.iter().any(|t| t.name == "t"));
    // A scoped query that fails for another reason does not leave its scope behind either.
    assert!(with_scope(s, "SELEC", &denied()).await.is_err());
    assert!(run(s, "SELECT secret FROM t").await.is_ok());
}

#[tokio::test]
async fn catalog_marks_virtual_and_shadow_tables() {
    use mirno_contracts::RelationKind;
    let mut p = pair().await;
    let tables = p.a.catalog(Duration::from_secs(5)).await.expect("catalog");
    let kind = |name: &str| tables.iter().find(|t| t.name == name).map(|t| t.kind);
    assert_eq!(kind("t"), Some(RelationKind::Table));
    assert_eq!(kind("v"), Some(RelationKind::View));
    for name in [
        "ft",
        "ft_data",
        "ft_idx",
        "ft_config",
        "rt",
        "rt_node",
        "rt_rowid",
    ] {
        assert_eq!(kind(name), Some(RelationKind::Virtual), "{name}");
    }
}

/// Table-valued functions read no table. A grant limited to some tables must not make them fail,
/// and a real table that carries the same name must still need a grant of its own.
#[tokio::test]
async fn table_functions_work_under_a_grant_and_a_table_of_the_same_name_does_not() {
    let dir = tempfile::tempdir().expect("dir");
    let path = make_db(
        dir.path(),
        "tf.sqlite",
        "CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT);
         INSERT INTO t VALUES (1, 'ann');
         CREATE TABLE json_tree (value TEXT);
         INSERT INTO json_tree VALUES ('shadow');",
    );
    let mut session = open(&path).await;
    let scope = ReadScope {
        tables: Some(vec![table("t")]),
        denied_columns: vec![],
    };
    for sql in [
        "SELECT value FROM json_each('[1,2]')",
        "SELECT t.name, e.value FROM t, json_each('[1,2]') AS e",
        "SELECT value FROM jsonb_each('{\"a\":1}')",
        "SELECT v FROM (SELECT value AS v FROM json_each('[1,2]'))",
        "WITH c AS (SELECT value FROM json_each('[1]')) SELECT * FROM c",
    ] {
        let rows = with_scope(session.as_mut(), sql, &scope).await;
        assert!(rows.is_ok(), "{sql}: {:?}", rows.err());
    }
    // The table of that name is a real table here, so it needs its own grant.
    let error = with_scope(session.as_mut(), "SELECT value FROM json_tree", &scope)
        .await
        .expect_err("not granted");
    assert_eq!(error.code, ErrorCode::PermissionDenied, "{error:?}");
    let listed = ReadScope {
        tables: Some(vec![table("t"), table("json_tree")]),
        denied_columns: vec![],
    };
    let rows = with_scope(session.as_mut(), "SELECT value FROM json_tree", &listed)
        .await
        .expect("granted");
    assert_eq!(rows, vec![vec![Cell::text("shadow")]]);
}
