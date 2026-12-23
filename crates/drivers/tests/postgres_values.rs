//! Every PostgreSQL type must reach the result as a cell that keeps its meaning.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]

mod common;
mod pg_support;

use mirno_contracts::{Cell, ColumnType};
use pg_support::*;

const SETUP: &str = r"
CREATE SCHEMA app;
CREATE TYPE app.mood AS ENUM ('sad', 'ok', 'happy');
CREATE TYPE app.pair AS (a integer, b text);
CREATE DOMAIN app.posint AS integer CHECK (VALUE > 0);
CREATE DOMAIN app.label AS text;
CREATE TYPE app.span AS RANGE (subtype = integer);
CREATE EXTENSION IF NOT EXISTS citext WITH SCHEMA app;
GRANT USAGE ON SCHEMA app TO {reader};
";

fn int(v: &str) -> Cell {
    Cell::Int { v: v.to_owned() }
}
fn dec(v: &str) -> Cell {
    Cell::Decimal { v: v.to_owned() }
}
fn flt(v: &str) -> Cell {
    Cell::Float { v: v.to_owned() }
}
fn ts(v: &str, zoned: bool) -> Cell {
    Cell::Timestamp {
        v: v.to_owned(),
        zoned,
    }
}

struct Case {
    sql: &'static str,
    cell: Cell,
    kind: ColumnType,
}

fn case(sql: &'static str, cell: Cell, kind: ColumnType) -> Case {
    Case { sql, cell, kind }
}

#[tokio::test]
#[ignore = "needs a server"]
async fn every_type_keeps_its_meaning() {
    let db = TestDb::new(SETUP).await;
    let mut session = db.agent("app").await;
    use ColumnType as K;
    let cases = vec![
        case("true", Cell::Bool { v: true }, K::Bool),
        case("false", Cell::Bool { v: false }, K::Bool),
        case("(-32768)::int2", int("-32768"), K::Int),
        case("2147483647::int4", int("2147483647"), K::Int),
        case(
            "9223372036854775807::int8",
            int("9223372036854775807"),
            K::Int,
        ),
        case(
            "(-9223372036854775808)::int8",
            int("-9223372036854775808"),
            K::Int,
        ),
        case("4294967295::oid", int("4294967295"), K::Int),
        case("'1.5'::float4", flt("1.5"), K::Float),
        case("0.1::float4", flt("0.1"), K::Float),
        case("0.1::float8", flt("0.1"), K::Float),
        case("'NaN'::float8", flt("NaN"), K::Float),
        case("'Infinity'::float8", flt("Infinity"), K::Float),
        case("'-Infinity'::float4", flt("-Infinity"), K::Float),
        case("1e300::float8", flt("1e300"), K::Float),
        case(
            "12345678901234567890.123456789012345678::numeric",
            dec("12345678901234567890.123456789012345678"),
            K::Decimal,
        ),
        case("(-0.0050)::numeric(10,4)", dec("-0.0050"), K::Decimal),
        case("0::numeric", dec("0"), K::Decimal),
        case(
            "100000000000000000000::numeric",
            dec("100000000000000000000"),
            K::Decimal,
        ),
        case("'NaN'::numeric", dec("NaN"), K::Decimal),
        case("'Infinity'::numeric", dec("Infinity"), K::Decimal),
        case("'-Infinity'::numeric", dec("-Infinity"), K::Decimal),
        case("12.50::money", Cell::text("$12.50"), K::Text),
        case("'héllo'::text", Cell::text("héllo"), K::Text),
        case("'abc'::varchar(5)", Cell::text("abc"), K::Text),
        case("'ab'::char(4)", Cell::text("ab  "), K::Text),
        case("'x'::\"char\"", Cell::text("x"), K::Text),
        case("'name'::name", Cell::text("name"), K::Text),
        case("''::text", Cell::text(""), K::Text),
        case(
            "'{\"a\": [1, 2]}'::json",
            Cell::Json {
                v: "{\"a\": [1, 2]}".to_owned(),
            },
            K::Json,
        ),
        case(
            "'{\"a\": [1, 2]}'::jsonb",
            Cell::Json {
                v: "{\"a\": [1, 2]}".to_owned(),
            },
            K::Json,
        ),
        case("'$.a'::jsonpath", Cell::text("$.\"a\""), K::Text),
        case(
            "'2025-12-22'::date",
            Cell::Date {
                v: "2025-12-22".to_owned(),
            },
            K::Date,
        ),
        case(
            "'0044-03-15 BC'::date",
            Cell::Date {
                v: "0044-03-15 BC".to_owned(),
            },
            K::Date,
        ),
        case(
            "'infinity'::date",
            Cell::Date {
                v: "infinity".to_owned(),
            },
            K::Date,
        ),
        case(
            "'12:34:56.789'::time",
            Cell::Time {
                v: "12:34:56.789".to_owned(),
            },
            K::Time,
        ),
        case(
            "'24:00:00'::time",
            Cell::Time {
                v: "24:00:00".to_owned(),
            },
            K::Time,
        ),
        case(
            "'12:34:56+02'::timetz",
            Cell::Time {
                v: "12:34:56+02:00".to_owned(),
            },
            K::Time,
        ),
        case(
            "'2025-12-22 10:11:12.5'::timestamp",
            ts("2025-12-22T10:11:12.5", false),
            K::Timestamp,
        ),
        case(
            "'2025-12-22 10:11:12+02'::timestamptz",
            ts("2025-12-22T08:11:12Z", true),
            K::Timestamp,
        ),
        case(
            "'infinity'::timestamptz",
            ts("infinity", true),
            K::Timestamp,
        ),
        case(
            "'-infinity'::timestamp",
            ts("-infinity", false),
            K::Timestamp,
        ),
        case(
            "'10000-01-01'::timestamp",
            ts("10000-01-01 00:00:00", false),
            K::Timestamp,
        ),
        case(
            "'0044-03-15 BC'::timestamptz",
            ts("0044-03-15 00:00:00+00 BC", true),
            K::Timestamp,
        ),
        case(
            "'1 year 2 mons 3 days 04:05:06.7'::interval",
            Cell::text("P1Y2M3DT4H5M6.7S"),
            K::Text,
        ),
        case("'-3 days'::interval", Cell::text("P-3D"), K::Text),
        case(
            "'a0eebc99-9c0b-4ef8-bb6d-6bb9bd380a11'::uuid",
            Cell::Uuid {
                v: "a0eebc99-9c0b-4ef8-bb6d-6bb9bd380a11".to_owned(),
            },
            K::Uuid,
        ),
        case("'\\xdeadbeef'::bytea", Cell::Bytes { size: 4 }, K::Bytes),
        case("''::bytea", Cell::Bytes { size: 0 }, K::Bytes),
        case(
            "'192.168.1.5/24'::inet",
            Cell::text("192.168.1.5/24"),
            K::Text,
        ),
        case("'::1'::inet", Cell::text("::1"), K::Text),
        case("'10.0.0.0/8'::cidr", Cell::text("10.0.0.0/8"), K::Text),
        case(
            "'08:00:2b:01:02:03'::macaddr",
            Cell::text("08:00:2b:01:02:03"),
            K::Text,
        ),
        case(
            "'08:00:2b:01:02:03:04:05'::macaddr8",
            Cell::text("08:00:2b:01:02:03:04:05"),
            K::Text,
        ),
        case("B'10110'::bit(5)", Cell::text("10110"), K::Text),
        case("B'101'::varbit", Cell::text("101"), K::Text),
        case("'(1,2)'::point", Cell::text("(1,2)"), K::Text),
        case("'<(1,2),3>'::circle", Cell::text("<(1,2),3>"), K::Text),
        case(
            "'[(0,0),(1,1)]'::path",
            Cell::text("[(0,0),(1,1)]"),
            K::Text,
        ),
        case("'((0,0),(1,1))'::box", Cell::text("(1,1),(0,0)"), K::Text),
        case("'fat & rat'::tsquery", Cell::text("'fat' & 'rat'"), K::Text),
        case(
            "to_tsvector('simple', 'a b a')",
            Cell::text("'a':1,3 'b':2"),
            K::Text,
        ),
        case("'1/2'::pg_lsn", Cell::text("1/2"), K::Text),
        case("'(1,2)'::tid", Cell::text("(1,2)"), K::Text),
        case("'<a>1</a>'::xml", Cell::text("<a>1</a>"), K::Text),
        case("'int4'::regtype", Cell::text("integer"), K::Text),
        case("ARRAY[1,2,3]", Cell::text("{1,2,3}"), K::Text),
        case("ARRAY[1,NULL,3]", Cell::text("{1,NULL,3}"), K::Text),
        case(
            "ARRAY['a b','c\"d','NULL','',NULL]",
            Cell::text("{\"a b\",\"c\\\"d\",\"NULL\",\"\",NULL}"),
            K::Text,
        ),
        case("ARRAY[[1,2],[3,4]]", Cell::text("{{1,2},{3,4}}"), K::Text),
        case("'{}'::int[]", Cell::text("{}"), K::Text),
        case(
            "ARRAY['2025-01-01'::date]",
            Cell::text("{2025-01-01}"),
            K::Text,
        ),
        case("'[2:3]={5,6}'::int[]", Cell::text("[2:3]={5,6}"), K::Text),
        case("int4range(1, 10)", Cell::text("[1,10)"), K::Text),
        case("'empty'::int4range", Cell::text("empty"), K::Text),
        case(
            "tstzrange('2025-01-01', NULL)",
            Cell::text("[2025-01-01T00:00:00Z,)"),
            K::Text,
        ),
        case(
            "int4multirange(int4range(1, 3), int4range(5, 9))",
            Cell::text("{[1,3),[5,9)}"),
            K::Text,
        ),
        case("ROW(1, 'a b', NULL)", Cell::text("(1,\"a b\",)"), K::Text),
        case("'sad'::mood", Cell::text("sad"), K::Text),
        case(
            "ARRAY['ok','happy']::mood[]",
            Cell::text("{ok,happy}"),
            K::Text,
        ),
        case("ROW(1, 'x')::pair", Cell::text("(1,x)"), K::Text),
        case("5::posint", int("5"), K::Int),
        case("'t'::label", Cell::text("t"), K::Text),
        case("span(1,2)", Cell::text("[1,2)"), K::Text),
        case("'AbC'::citext", Cell::text("AbC"), K::Text),
        case("NULL::int", Cell::Null, K::Int),
        case("NULL::text", Cell::Null, K::Text),
    ];
    for case in cases {
        let sql = format!("SELECT {}", case.sql);
        let result = run(&mut *session, &sql)
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e:?}"));
        assert_eq!(result.rows.len(), 1, "{sql}");
        assert_eq!(result.rows[0][0], case.cell, "{sql}");
        assert_eq!(result.columns[0].column_type, case.kind, "{sql}");
    }
}

/// A `SQL_ASCII` database stores any bytes as text. The connection asks for UTF-8, and the server
/// then refuses to send bytes that are not, so text is never shown damaged: the statement fails
/// with a plain reason, and text that is valid UTF-8 comes through.
#[tokio::test]
#[ignore = "needs a server"]
async fn text_that_is_not_utf8_in_a_sql_ascii_database_is_refused_not_damaged() {
    let db = TestDb::in_sql_ascii(
        "CREATE SCHEMA app;
         CREATE TABLE app.t (id integer, s text, c varchar(10), arr text[]);
         INSERT INTO app.t VALUES (1, convert_from('\\x61ff62'::bytea, 'SQL_ASCII'),
                                   convert_from('\\xe9'::bytea, 'SQL_ASCII'),
                                   ARRAY[convert_from('\\xff'::bytea, 'SQL_ASCII')]),
                                  (2, 'plain', 'é', ARRAY['ok']);
         GRANT USAGE ON SCHEMA app TO {reader};
         GRANT SELECT ON app.t TO {reader};",
    )
    .await;
    // Agents are not given such a database, so this is a person's console.
    let mut session = db
        .open("app", mirno_drivers::SessionRole::Console)
        .await
        .expect("console");
    for column in ["s", "c", "arr::text"] {
        let error = run(
            &mut *session,
            &format!("SELECT {column} FROM t WHERE id = 1"),
        )
        .await
        .expect_err("bytes that are not UTF-8");
        assert_eq!(error.code, mirno_contracts::ErrorCode::DatabaseError);
        assert!(
            error.message.contains("not valid text"),
            "{}",
            error.message
        );
    }
    let result = run(&mut *session, "SELECT s, c, arr::text FROM t WHERE id = 2")
        .await
        .expect("valid UTF-8 is sent as it is");
    assert_eq!(result.rows[0][0], Cell::text("plain"));
    assert_eq!(result.rows[0][1], Cell::text("é"));
}
