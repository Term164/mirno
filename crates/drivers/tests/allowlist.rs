#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]

mod common;

use common::*;
use mirno_contracts::{Cell, ErrorCode, TableRef};
use mirno_drivers::{DeniedColumn, DriverError, ReadScope, Session};

const SCHEMA: &str = r"
CREATE TABLE a (id INTEGER PRIMARY KEY, v TEXT, k TEXT);
CREATE TABLE g (id INTEGER PRIMARY KEY, s TEXT, k TEXT);
CREATE TABLE g1 (s TEXT);
CREATE TABLE gw (k TEXT PRIMARY KEY, s TEXT) WITHOUT ROWID;
CREATE INDEX g_s ON g (s);
CREATE INDEX g_e ON g (lower(s));
CREATE INDEX g_p ON g (k) WHERE s IS NOT NULL;
CREATE VIEW va AS SELECT id, v FROM a;
CREATE VIEW vg AS SELECT id, s FROM g;
CREATE VIEW vn AS SELECT id, v FROM va;
CREATE VIEW vgn AS SELECT id, s FROM vg;
CREATE VIEW vmix AS SELECT a.id, g.s FROM a JOIN g ON a.id = g.id;
";

fn seed(tag: &str) -> String {
    format!(
        "INSERT INTO a VALUES (1, 'av1', 'k1'), (2, 'av2', 'k2');
         INSERT INTO g VALUES (1, 'G1-{tag}', 'k1'), (2, 'G2-{tag}', 'k2');
         INSERT INTO g1 VALUES ('G1-{tag}'), ('G2-{tag}');
         INSERT INTO gw VALUES ('k1', 'W-{tag}'), ('k2', 'W2-{tag}');
         ANALYZE;"
    )
}

fn table(name: &str) -> TableRef {
    TableRef {
        schema: "main".to_owned(),
        name: name.to_owned(),
    }
}

fn granted(names: &[&str]) -> ReadScope {
    ReadScope {
        tables: Some(names.iter().map(|n| table(n)).collect()),
        denied_columns: Vec::new(),
    }
}

async fn go(
    s: &mut dyn Session,
    sql: &str,
    scope: &ReadScope,
) -> Result<Vec<Vec<Cell>>, DriverError> {
    let mut q = read_query(sql);
    q.scope = scope.clone();
    run_query(s, q).await.map(|c| c.rows)
}

/// Every way to put `body` (a SELECT over something ungranted) in front of the engine.
fn wrappers(body: &str) -> Vec<String> {
    let mut out = vec![
        body.to_owned(),
        format!("WITH x AS ({body}) SELECT * FROM x"),
        format!("WITH y AS ({body}), x AS (SELECT * FROM y) SELECT * FROM x"),
        format!("WITH x AS (WITH y AS ({body}) SELECT * FROM y) SELECT * FROM x"),
        format!("SELECT * FROM ({body})"),
        format!("SELECT * FROM ({body}) AS q"),
        format!("SELECT * FROM (SELECT * FROM ({body}))"),
        format!("SELECT (SELECT count(*) FROM ({body}))"),
        format!("SELECT 1 WHERE EXISTS ({body})"),
        format!("{body} UNION ALL SELECT 1, 2"),
    ];
    // A CTE or subquery that reuses the name of a granted view, spelled every way.
    for name in ["va", "vn", "\"va\"", "[va]", "`va`", "VA", "\"v\"\"a\""] {
        out.push(format!("WITH {name} AS ({body}) SELECT * FROM {name}"));
        out.push(format!(
            "WITH {name} (id, s) AS ({body}) SELECT * FROM {name}"
        ));
        out.push(format!(
            "WITH {name} /* ' */ AS ({body}) SELECT * FROM {name}"
        ));
        out.push(format!(
            "WITH {name} -- '\nAS ({body}) SELECT * FROM {name}"
        ));
        out.push(format!(
            "WITH {name} AS /* \" */ ({body}) SELECT * FROM {name}"
        ));
        out.push(format!(
            "WITH /* ' */ {name} AS ({body}) SELECT * FROM {name}"
        ));
        out.push(format!("SELECT * FROM ({body}) AS {name}"));
        out.push(format!("SELECT * FROM ({body}) {name}"));
        out.push(format!("SELECT {name}.* FROM ({body}) {name}"));
        out.push(format!(
            "SELECT * FROM a WHERE id IN (WITH {name} AS ({body}) SELECT id FROM {name})"
        ));
        out.push(format!(
            "WITH {name} AS (SELECT 1 AS id, 2 AS v) SELECT * FROM va, ({body})"
        ));
    }
    out
}

const UNGRANTED: &[&str] = &[
    "SELECT id, s FROM g",
    "SELECT * FROM g",
    "SELECT id, s FROM main.g",
    "SELECT id, s FROM vg",
    "SELECT id, s FROM vgn",
    "SELECT id, s FROM vmix",
    "SELECT id, s FROM \"g\"",
    "SELECT id, s FROM [g]",
    "SELECT s, 1 FROM g1",
    "SELECT k, s FROM gw",
    "SELECT count(*), 1 FROM g",
    "SELECT id, s FROM g INDEXED BY g_s",
    "SELECT id, s FROM g WHERE lower(s) = 'x'",
    "SELECT id, k FROM g WHERE s IS NOT NULL",
    "SELECT id, 1 FROM a WHERE id IN (SELECT id FROM g)",
    "SELECT id, 1 FROM a WHERE v IN g1",
    "SELECT id, 1 FROM a WHERE (id, k) = (SELECT id, k FROM g)",
    "SELECT id, 1 FROM a WHERE EXISTS (SELECT 1 FROM g)",
    "SELECT a.id, 1 FROM a, g",
    "SELECT a.id, 1 FROM a JOIN g USING (id)",
    "SELECT a.id, 1 FROM a NATURAL JOIN g",
    "SELECT a.id, 1 FROM a LEFT JOIN g ON a.id = g.id",
    "SELECT id, 1 FROM va, vg",
];

const GRANTED: &[&str] = &[
    "SELECT id, v FROM a",
    "SELECT id, v FROM va",
    "SELECT id, v FROM vn",
];

#[tokio::test]
async fn a_table_that_is_not_granted_never_influences_an_accepted_query() {
    let dir = tempfile::tempdir().expect("dir");
    let one = make_db(
        dir.path(),
        "one.sqlite",
        &format!("{SCHEMA}{}", seed("alpha")),
    );
    let two = make_db(
        dir.path(),
        "two.sqlite",
        &format!("{SCHEMA}{}", seed("a-longer-second-value")),
    );
    let mut a = open(&one).await;
    let mut b = open(&two).await;
    let scope = granted(&["a", "va", "vn"]);
    let mut accepted = 0;
    for body in UNGRANTED {
        for sql in wrappers(body) {
            let ra = go(a.as_mut(), &sql, &scope).await;
            let rb = go(b.as_mut(), &sql, &scope).await;
            match (&ra, &rb) {
                (Err(x), Err(y)) => assert_eq!(x.code, y.code, "{sql}"),
                (Ok(x), Ok(y)) => {
                    assert_eq!(x, y, "output depends on an ungranted table: {sql}");
                    accepted += 1;
                }
                _ => panic!("{sql}: {:?} vs {:?}", ra.err(), rb.err()),
            }
            // Every one of these reads an ungranted table, so none may be accepted at all.
            let error = ra.expect_err(&sql);
            // A column list of the wrong width fails at prepare time, which is also a refusal.
            let width = error.message.contains("values for");
            assert!(
                width || error.code == ErrorCode::PermissionDenied,
                "{sql}: {}",
                error.message
            );
        }
    }
    assert_eq!(accepted, 0);
}

#[tokio::test]
async fn granted_tables_and_views_still_work_in_every_wrapper() {
    let dir = tempfile::tempdir().expect("dir");
    let one = make_db(
        dir.path(),
        "one.sqlite",
        &format!("{SCHEMA}{}", seed("alpha")),
    );
    let mut a = open(&one).await;
    let scope = granted(&["a", "va", "vn"]);
    for body in GRANTED {
        for sql in [
            (*body).to_owned(),
            format!("WITH x AS ({body}) SELECT * FROM x"),
            format!("WITH y AS ({body}), x AS (SELECT * FROM y) SELECT * FROM x"),
            format!("SELECT * FROM ({body})"),
            format!("SELECT * FROM ({body}) AS q"),
            format!("SELECT 1 WHERE EXISTS ({body})"),
        ] {
            let rows = go(a.as_mut(), &sql, &scope)
                .await
                .unwrap_or_else(|e| panic!("{sql}: {e}"));
            assert!(!rows.is_empty(), "{sql}");
        }
    }
    // A comment or string that merely mentions the word WITH is not a CTE.
    let sql = "SELECT id, v FROM va -- with va as\n";
    assert!(go(a.as_mut(), sql, &scope).await.is_ok());
}

#[tokio::test]
async fn nested_views_need_every_view_in_the_chain_to_be_granted() {
    let dir = tempfile::tempdir().expect("dir");
    let one = make_db(
        dir.path(),
        "one.sqlite",
        &format!("{SCHEMA}{}", seed("alpha")),
    );
    let mut a = open(&one).await;
    // vn reads va, which reads a. Granting only the outer view is not enough.
    for names in [&["vn"][..], &["va"], &["vn", "a"], &["a", "vn"]] {
        let result = go(a.as_mut(), "SELECT id, v FROM vn", &granted(names)).await;
        assert!(result.is_err(), "{names:?} must not open vn");
    }
    assert!(
        go(a.as_mut(), "SELECT id, v FROM vn", &granted(&["vn", "va"]))
            .await
            .is_ok()
    );
    assert!(
        go(
            a.as_mut(),
            "SELECT id, v FROM vn",
            &granted(&["vn", "va", "a"])
        )
        .await
        .is_ok()
    );
}

#[tokio::test]
async fn denied_columns_hide_behind_no_keyword_trick() {
    let dir = tempfile::tempdir().expect("dir");
    let one = make_db(
        dir.path(),
        "one.sqlite",
        &format!("{SCHEMA}{}", seed("alpha")),
    );
    let mut a = open(&one).await;
    let scope = ReadScope {
        tables: None,
        denied_columns: vec![DeniedColumn {
            table: table("g"),
            column: "s".to_owned(),
        }],
    };
    let hidden = [
        "SELECT a.id FROM a JOIN g -- '\n USING (s)",
        "SELECT a.id FROM a JOIN g /* ' */ USING (id)",
        "SELECT a.id FROM a JOIN g USING /* ' */ (k)",
        "SELECT [x], a.id FROM a JOIN g USING (id) -- ]",
        "SELECT a.id FROM a NATURAL /* \" */ JOIN g",
        "SELECT a.id FROM a /* ' */ NATURAL JOIN g",
        "SELECT a.id FROM a nAtUrAl JOIN g",
        "SELECT a.id FROM a JOIN g uSiNg (k)",
        "SELECT a.id FROM a JOIN g\nUSING(k)",
        "SELECT a.id FROM a JOIN g\tUSING(k)",
        "SELECT [a.id FROM a NATURAL JOIN g]",
        "SELECT 'x', a.id FROM a NATURAL JOIN g",
    ];
    for sql in hidden {
        let error = go(a.as_mut(), sql, &scope).await.expect_err(sql);
        assert_eq!(error.code, ErrorCode::PermissionDenied, "{sql}");
    }
    // Other uses the authorizer might not report must still be refused or harmless.
    for sql in [
        "SELECT id FROM g INDEXED BY g_s WHERE s = 'x'",
        "SELECT id FROM g WHERE lower(s) = 'x'",
        "SELECT k FROM g WHERE s IS NOT NULL",
        "SELECT k FROM gw WHERE s = 'W'",
        "SELECT k FROM gw ORDER BY s",
        "SELECT count(*) FROM g WHERE s IS NOT NULL",
        "SELECT id FROM a WHERE (id, k) IN (SELECT id, s FROM g)",
        "SELECT id FROM a WHERE k IN g1",
        "SELECT * FROM g",
        "SELECT * FROM vg",
        "SELECT * FROM vgn",
        "SELECT * FROM vmix",
    ] {
        let denied_table = sql.contains("gw") || sql.contains("g1");
        let result = go(a.as_mut(), sql, &scope).await;
        if !denied_table {
            assert_eq!(
                result.expect_err(sql).code,
                ErrorCode::PermissionDenied,
                "{sql}"
            );
        }
    }
}
