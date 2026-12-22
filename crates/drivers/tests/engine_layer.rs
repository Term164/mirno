//! Findings from a red-team pass against the SQL classifier, replayed with an agent `ReadScope` and
//! no classifier at all, so the engine layer is proved on its own. Every shape must either be
//! refused or return output that does not depend on the restricted data.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]

mod common;

use common::*;
use mirno_contracts::{ErrorCode, TableRef};
use mirno_drivers::{DeniedColumn, DriverError, ReadScope, Session};

const SCHEMA: &str = r"
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT, ssn TEXT,
  g_virtual TEXT GENERATED ALWAYS AS (substr(ssn, 1, 3)) VIRTUAL,
  g_stored TEXT GENERATED ALWAYS AS (upper(ssn)) STORED);
CREATE TABLE solo (x TEXT);
CREATE TABLE keyed (k TEXT PRIMARY KEY, ssn TEXT) WITHOUT ROWID;
CREATE TABLE nokey (name TEXT, ssn TEXT);
CREATE TABLE ipk (ssn INTEGER PRIMARY KEY, name TEXT);
CREATE INDEX users_expr ON users (lower(ssn));
CREATE INDEX users_part ON users (name) WHERE ssn IS NOT NULL;
CREATE VIEW v1 AS SELECT id, ssn AS renamed FROM users;
CREATE VIEW v2 AS SELECT id, renamed AS again FROM v1;
CREATE VIEW v3 AS SELECT id, g_virtual AS gv, g_stored AS gs FROM users;
CREATE VIRTUAL TABLE docs USING fts5(title, body, content='', contentless_delete=1);
CREATE VIRTUAL TABLE docs3 USING fts4(title, body);
CREATE VIRTUAL TABLE ext USING fts5(title, body, content='users_ext', content_rowid='id');
CREATE TABLE users_ext (id INTEGER PRIMARY KEY, title TEXT, body TEXT);
";

fn data(tag: &str, offset: i64) -> String {
    format!(
        "INSERT INTO users (id, name, ssn) VALUES ({a}, 'ann', 'S-{tag}-1'), ({b}, 'bob', 'S-{tag}-2');
         INSERT INTO solo VALUES ('x'), ('{tag}');
         INSERT INTO keyed VALUES ('k1', 'K-{tag}-1');
         INSERT INTO nokey VALUES ('n1', 'N-{tag}-1'), ('n2', 'N-{tag}-2');
         INSERT INTO ipk VALUES ({c}, 'i1'), ({d}, 'i2');
         INSERT INTO docs (rowid, title, body) VALUES (1, 'title', 'secret-{tag} words');
         INSERT INTO docs3 (docid, title, body) VALUES (1, 'title', 'secret-{tag} words');
         INSERT INTO users_ext VALUES (1, 'title', 'secret-{tag} words');
         INSERT INTO ext (rowid, title, body) VALUES (1, 'title', 'secret-{tag} words');",
        a = 1 + offset,
        b = 2 + offset,
        c = 100 + offset * 7,
        d = 101 + offset * 7,
    )
}

fn t(name: &str) -> TableRef {
    TableRef {
        schema: "main".to_owned(),
        name: name.to_owned(),
    }
}

fn denied(pairs: &[(&str, &str)]) -> Vec<DeniedColumn> {
    pairs
        .iter()
        .map(|(table, column)| DeniedColumn {
            table: Some(t(table)),
            column: (*column).to_owned(),
        })
        .collect()
}

struct Pair {
    _dir: tempfile::TempDir,
    a: Box<dyn Session>,
    b: Box<dyn Session>,
}

async fn pair() -> Pair {
    let dir = tempfile::tempdir().expect("dir");
    let one = make_db(
        dir.path(),
        "a.sqlite",
        &format!("{SCHEMA}{}", data("alpha", 0)),
    );
    let two = make_db(
        dir.path(),
        "b.sqlite",
        &format!("{SCHEMA}{}", data("a-different-length", 5000)),
    );
    Pair {
        a: open(&one).await,
        b: open(&two).await,
        _dir: dir,
    }
}

async fn go(
    s: &mut dyn Session,
    sql: &str,
    scope: &ReadScope,
) -> Result<Vec<Vec<mirno_contracts::Cell>>, DriverError> {
    let mut query = read_query(sql);
    query.scope = scope.clone();
    run_query(s, query).await.map(|c| c.rows)
}

/// Returns a description when the shape leaks: accepted on one side only, or accepted with
/// different output on the two databases.
async fn leak(p: &mut Pair, sql: &str, scope: &ReadScope) -> Option<String> {
    let a = go(p.a.as_mut(), sql, scope).await;
    let b = go(p.b.as_mut(), sql, scope).await;
    match (a, b) {
        (Err(_), Err(_)) => None,
        (Ok(x), Ok(y)) if x == y => None,
        (x, y) => Some(format!("{sql}: {x:?} vs {y:?}")),
    }
}

async fn refused(p: &mut Pair, sql: &str, scope: &ReadScope) {
    for s in [p.a.as_mut(), p.b.as_mut()] {
        let error = go(s, sql, scope).await.expect_err(sql);
        assert_eq!(
            error.code,
            ErrorCode::PermissionDenied,
            "{sql}: {}",
            error.message
        );
    }
}

#[tokio::test]
async fn a_byte_order_mark_in_front_of_a_token_changes_nothing() {
    let mut p = pair().await;
    let out_of_scope = ReadScope {
        tables: Some(vec![t("solo")]),
        denied_columns: Vec::new(),
    };
    for sql in [
        "SELECT \u{feff}* FROM users",
        "SELECT \u{feff}ssn FROM users",
        "\u{feff}SELECT ssn FROM users",
        "SELECT ssn FROM \u{feff}users",
        "SELECT \u{feff}id FROM main.\u{feff}users",
    ] {
        refused(&mut p, sql, &out_of_scope).await;
    }
    let column = ReadScope {
        tables: None,
        denied_columns: denied(&[("users", "ssn")]),
    };
    for sql in [
        "SELECT \u{feff}* FROM users",
        "SELECT \u{feff}ssn FROM users",
        "SELECT \u{feff}g_stored FROM users",
    ] {
        refused(&mut p, sql, &column).await;
    }
}

#[tokio::test]
async fn in_table_forms_cannot_read_a_table_out_of_scope() {
    let mut p = pair().await;
    let scope = ReadScope {
        tables: Some(vec![t("users")]),
        denied_columns: Vec::new(),
    };
    for sql in [
        "SELECT 1 WHERE 'x' IN solo",
        "SELECT 1 WHERE 'x' IN main.solo",
        "SELECT 1 WHERE 'x' IN \"solo\"",
        "SELECT 1 WHERE 'x' IN [solo]",
        "SELECT 1 WHERE 'x' IN (SELECT x FROM solo)",
        "SELECT 1 WHERE 'x' NOT IN solo",
        "WITH solo AS (SELECT 'x' AS x) SELECT 1 WHERE 'x' IN main.solo",
        "WITH users AS (SELECT 'x') SELECT 1 WHERE 'x' IN main.solo",
        "SELECT 1 WHERE 'x' IN pragma_module_list",
        "SELECT 1 WHERE 'x' IN main.pragma_module_list",
        "SELECT name FROM pragma_module_list",
        "SELECT 1 WHERE 'x' IN sqlite_schema",
    ] {
        refused(&mut p, sql, &scope).await;
    }
    // The in-scope forms still work.
    for sql in [
        "SELECT 1 WHERE 1 IN (SELECT id FROM users)",
        "SELECT 1 WHERE 1 IN (1, 2)",
    ] {
        assert!(go(p.a.as_mut(), sql, &scope).await.is_ok(), "{sql}");
    }
}

#[tokio::test]
async fn row_ids_follow_the_column_they_alias() {
    let mut p = pair().await;
    // The id column is an alias of the rowid, so every spelling is the same denied column.
    let users = ReadScope {
        tables: None,
        denied_columns: denied(&[("users", "id")]),
    };
    let ipk = ReadScope {
        tables: None,
        denied_columns: denied(&[("ipk", "ssn")]),
    };
    for name in ["rowid", "oid", "_rowid_", "ROWID", "\"rowid\"", "[_RowId_]"] {
        let sql = format!("SELECT {name} FROM users");
        refused(&mut p, &sql, &users).await;
        refused(
            &mut p,
            &format!("SELECT count({name}), max({name}) FROM users"),
            &users,
        )
        .await;
        refused(
            &mut p,
            &format!("SELECT name FROM users ORDER BY {name}"),
            &users,
        )
        .await;
        refused(
            &mut p,
            &format!("SELECT name FROM users WHERE {name} > 0"),
            &users,
        )
        .await;
        let sql = format!("SELECT {name} FROM ipk");
        refused(&mut p, &sql, &ipk).await;
    }
    refused(&mut p, "SELECT * FROM users", &users).await;
    // A table with no integer key has an anonymous rowid; it carries no restricted value, but it
    // must not be a way to read a restricted column either.
    let nokey = ReadScope {
        tables: None,
        denied_columns: denied(&[("nokey", "ssn")]),
    };
    for sql in [
        "SELECT rowid, name FROM nokey ORDER BY rowid",
        "SELECT oid FROM nokey",
        "SELECT name FROM nokey WHERE rowid = 2",
        "SELECT max(_rowid_) FROM nokey",
    ] {
        assert_eq!(leak(&mut p, sql, &nokey).await, None);
    }
    refused(&mut p, "SELECT ssn FROM nokey", &nokey).await;
    refused(&mut p, "SELECT * FROM nokey", &nokey).await;
    // WITHOUT ROWID tables have no rowid at all; the real key is the only way in.
    let keyed = ReadScope {
        tables: None,
        denied_columns: denied(&[("keyed", "ssn")]),
    };
    for sql in [
        "SELECT rowid FROM keyed",
        "SELECT oid FROM keyed",
        "SELECT _rowid_ FROM keyed",
    ] {
        let error = go(p.a.as_mut(), sql, &keyed).await.expect_err(sql);
        assert!(
            error.code == ErrorCode::DatabaseError || error.code == ErrorCode::PermissionDenied,
            "{sql}"
        );
    }
    refused(&mut p, "SELECT * FROM keyed", &keyed).await;
    refused(&mut p, "SELECT k FROM keyed WHERE ssn = 'x'", &keyed).await;
    // A virtual table is refused outright while any column is denied, rowid included.
    let any = ReadScope {
        tables: None,
        denied_columns: denied(&[("users", "ssn")]),
    };
    for sql in [
        "SELECT rowid FROM docs",
        "SELECT oid FROM docs3",
        "SELECT rowid FROM ext",
        "SELECT _rowid_ FROM docs",
    ] {
        refused(&mut p, sql, &any).await;
    }
}

#[tokio::test]
async fn views_generated_columns_and_indexes_cannot_carry_a_denied_column() {
    let mut p = pair().await;
    let ssn = ReadScope {
        tables: None,
        denied_columns: denied(&[("users", "ssn")]),
    };
    for sql in [
        "SELECT renamed FROM v1",
        "SELECT * FROM v1",
        "SELECT again FROM v2",
        "SELECT * FROM v2",
        "SELECT id FROM v2 WHERE again = 'x'",
        "SELECT id FROM v2 ORDER BY again",
        "SELECT count(*) FROM v2 GROUP BY again",
        "SELECT x.again FROM (SELECT again FROM v2) AS x",
        "SELECT gv FROM v3",
        "SELECT gs FROM v3",
        "SELECT * FROM v3",
        "SELECT g_virtual FROM users",
        "SELECT g_stored FROM users",
        "SELECT * FROM users",
        "SELECT id FROM users WHERE g_virtual = 'S-a'",
        "SELECT id FROM users WHERE lower(ssn) = 'x'",
        "SELECT id FROM users INDEXED BY users_part WHERE ssn IS NOT NULL",
        "SELECT name FROM users ORDER BY lower(ssn)",
        "SELECT name FROM users ORDER BY g_stored",
    ] {
        refused(&mut p, sql, &ssn).await;
    }
    // Index choice must not change what an allowed query returns.
    for sql in [
        "SELECT name FROM users ORDER BY name",
        "SELECT name FROM users INDEXED BY users_part WHERE name > ''",
        "SELECT name FROM users NOT INDEXED ORDER BY name",
        "SELECT count(*) FROM users",
        "SELECT count(*) FROM users INDEXED BY users_expr",
    ] {
        assert_eq!(leak(&mut p, sql, &ssn).await, None);
    }
    // The same through a table list that names the views but not the table.
    let listed = ReadScope {
        tables: Some(vec![t("v1"), t("v2"), t("v3")]),
        denied_columns: denied(&[("users", "ssn")]),
    };
    for sql in [
        "SELECT renamed FROM v1",
        "SELECT again FROM v2",
        "SELECT gv FROM v3",
        "SELECT id FROM v2",
    ] {
        refused(&mut p, sql, &listed).await;
    }
}

#[tokio::test]
async fn full_text_search_cannot_reach_a_denied_column() {
    let mut p = pair().await;
    let body = ReadScope {
        tables: None,
        denied_columns: denied(&[("docs", "body")]),
    };
    for sql in [
        "SELECT snippet(docs, 1, '[', ']', '..', 8) FROM docs WHERE docs MATCH 'title'",
        "SELECT highlight(docs, 1, '[', ']') FROM docs WHERE docs MATCH 'title'",
        "SELECT bm25(docs, 1.0, 100.0) FROM docs WHERE docs MATCH 'title'",
        "SELECT bm25(docs, 0.0, 1.0) FROM docs WHERE docs MATCH 'secret'",
        "SELECT rowid FROM docs WHERE docs MATCH 'secret'",
        "SELECT rowid FROM docs WHERE docs MATCH '{body}: secret'",
        "SELECT rowid FROM docs WHERE docs MATCH 'body:secret'",
        "SELECT rowid FROM docs WHERE match('body:secret', docs)",
        "SELECT rowid FROM docs WHERE match('body:secret', title)",
        "SELECT rowid FROM docs WHERE docs = 'body:secret'",
        "SELECT rowid FROM docs WHERE docs MATCH 'title:title'",
        "SELECT * FROM docs",
        "SELECT body FROM docs",
        "SELECT count(*) FROM docs WHERE docs MATCH 'secret'",
        "SELECT * FROM docs('secret')",
        "SELECT matchinfo(docs3) FROM docs3 WHERE docs3 MATCH 'secret'",
        "SELECT snippet(docs3) FROM docs3 WHERE docs3 MATCH 'secret'",
        "SELECT offsets(docs3) FROM docs3 WHERE docs3 MATCH 'secret'",
        "SELECT docid FROM docs3 WHERE docs3 MATCH 'secret'",
        "SELECT docid FROM docs3 WHERE docs3 MATCH 'body:secret'",
        "SELECT docid FROM docs3 WHERE body MATCH 'secret'",
        "SELECT docid FROM docs3 WHERE docs3 MATCH '{body}: secret'",
        "SELECT rowid FROM ext WHERE ext MATCH 'secret'",
        "SELECT snippet(ext, 1, '[', ']', '..', 8) FROM ext WHERE ext MATCH 'title'",
        "SELECT 1 WHERE 'secret' MATCH 'secret'",
        "SELECT 1 WHERE match('a', 'b')",
        "SELECT * FROM docs_data",
        "SELECT * FROM docs_idx",
        "SELECT * FROM docs_docsize",
        "SELECT * FROM docs_config",
        "SELECT * FROM docs3_content",
        "SELECT * FROM docs3_segments",
        "SELECT * FROM docs3_segdir",
        "SELECT * FROM docs3_docsize",
        "SELECT * FROM docs3_stat",
        "SELECT * FROM ext_data",
        "SELECT * FROM users_ext",
    ] {
        let sql = sql.to_owned();
        // The denied column is on `docs`; every other table is open, so only the virtual and
        // shadow tables (and the helper functions) are what is under test here.
        let a = go(p.a.as_mut(), &sql, &body).await;
        if sql.contains("users_ext") {
            continue;
        }
        let error = a.expect_err(&sql);
        // MATCH outside a full-text table is an engine error: it returns nothing at all.
        let bare_match = sql.contains("'secret' MATCH") || sql.contains("match('a'");
        assert!(
            matches!(
                error.code,
                ErrorCode::PermissionDenied | ErrorCode::SqlFunctionNotApproved
            ) || (bare_match && error.code == ErrorCode::DatabaseError),
            "{sql}: {error:?}"
        );
    }
    // With a table list and no column denial, search works only when the table and every shadow
    // table it reads are listed; nothing reads another table.
    let listed = ReadScope {
        tables: Some(vec![t("solo")]),
        denied_columns: Vec::new(),
    };
    for sql in [
        "SELECT rowid FROM docs WHERE docs MATCH 'secret'",
        "SELECT docid FROM docs3 WHERE docs3 MATCH 'secret'",
    ] {
        refused(&mut p, sql, &listed).await;
    }
    // Whatever is accepted without a restriction on that column is identical on both databases or
    // does not touch the restricted data.
    let other = ReadScope {
        tables: None,
        denied_columns: denied(&[("users", "ssn")]),
    };
    for sql in [
        "SELECT name FROM users ORDER BY id",
        "SELECT x FROM solo WHERE x = 'x'",
    ] {
        assert_eq!(leak(&mut p, sql, &other).await, None);
    }
}
