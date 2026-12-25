//! Every MySQL type becomes a cell without losing meaning.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]

mod common;
mod my_support;

use common::{read_query, run, run_query, untyped};
use mirno_contracts::{Cell, ColumnType, ErrorCode};
use my_support::Scratch;

const SETUP: &str = r#"
SET SESSION sql_mode = '';;
SET SESSION time_zone = '+00:00';;
CREATE TABLE v (
  id INT PRIMARY KEY, ti TINYINT, tu TINYINT UNSIGNED, flag TINYINT(1), wide TINYINT(4),
  bu BIGINT UNSIGNED, bi BIGINT, mi MEDIUMINT, bit1 BIT(1), bit12 BIT(12), bit64 BIT(64),
  dec_ DECIMAL(30,10), dec0 DECIMAL(10,0), f FLOAT, d DOUBLE, c VARCHAR(20), ch CHAR(3),
  bin VARBINARY(10), bn BINARY(4), bl BLOB, tx TEXT, j JSON, dt DATE, dttm DATETIME(3),
  ts TIMESTAMP(0) NULL, tm TIME(3), yr YEAR, en ENUM('a','b'), st SET('x','y','z'), pt POINT
);;
INSERT INTO v VALUES (
  1, -128, 255, 1, 5,
  18446744073709551615, -9223372036854775808, -8388608, b'1', b'101010101010', b'1111111111111111111111111111111111111111111111111111111111111111',
  12345678901234567890.0123456789, 9999999999, 0.1, 0.30000000000000004, 'héllo', 'ab',
  0x00FF10, 0x01020304, 0xDEADBEEF, 'text value', '{"a": [1, 2, {"b": null}], "k": "v"}', '2026-12-22', '2026-12-22 09:00:00.123',
  '2026-12-22 09:00:00', '-838:59:58.500', 2026, 'b', 'x,z', ST_GeomFromText('POINT(1 2)')
);;
INSERT INTO v (id, dt, dttm, ts, tm, flag, wide) VALUES (2, '0000-00-00', '0000-00-00 00:00:00', '0000-00-00 00:00:00', '838:59:59', 2, 1);;
INSERT INTO v (id, dt, tm, flag, wide) VALUES (3, '2024-00-15', '-00:00:01', 0, 0);;
INSERT INTO v (id, f, d, flag, wide) VALUES (4, 3.4028235e38, -1.7976931348623157e308, -1, -1)
"#;

fn t(v: &str) -> Cell {
    Cell::text(v)
}

fn int(v: &str) -> Cell {
    Cell::Int { v: v.to_owned() }
}

#[tokio::test]
#[ignore = "needs a server"]
async fn every_type_keeps_its_meaning() {
    let scratch = Scratch::with(SETUP).await;
    let mut session = scratch.agent().await;
    let result = run(session.as_mut(), "SELECT * FROM v ORDER BY id")
        .await
        .expect("rows");
    let names: Vec<&str> = result.columns.iter().map(|c| c.name.as_str()).collect();
    let col = |name: &str| names.iter().position(|n| *n == name).expect(name);
    let one = &result.rows[0];
    let cell = |name: &str| one[col(name)].clone();

    assert_eq!(cell("ti"), int("-128"));
    assert_eq!(cell("tu"), int("255"));
    assert_eq!(cell("flag"), Cell::Bool { v: true });
    assert_eq!(cell("wide"), int("5"));
    assert_eq!(cell("bu"), int("18446744073709551615"));
    assert_eq!(cell("bi"), int("-9223372036854775808"));
    assert_eq!(cell("mi"), int("-8388608"));
    assert_eq!(cell("bit1"), Cell::Bool { v: true });
    assert_eq!(cell("bit12"), int("2730"));
    assert_eq!(cell("bit64"), int("18446744073709551615"));
    assert_eq!(
        cell("dec_"),
        Cell::Decimal {
            v: "12345678901234567890.0123456789".to_owned()
        }
    );
    assert_eq!(
        cell("dec0"),
        Cell::Decimal {
            v: "9999999999".to_owned()
        }
    );
    assert_eq!(
        cell("f"),
        Cell::Float {
            v: "0.1".to_owned()
        }
    );
    assert_eq!(
        cell("d"),
        Cell::Float {
            v: "0.30000000000000004".to_owned()
        }
    );
    assert_eq!(cell("c"), t("héllo"));
    assert_eq!(cell("ch"), t("ab"));
    assert_eq!(cell("bin"), Cell::Bytes { size: 3 });
    assert_eq!(cell("bn"), Cell::Bytes { size: 4 });
    assert_eq!(cell("bl"), Cell::Bytes { size: 4 });
    assert_eq!(cell("tx"), t("text value"));
    assert!(matches!(cell("j"), Cell::Json { .. }));
    assert_eq!(
        cell("dt"),
        Cell::Date {
            v: "2026-12-22".to_owned()
        }
    );
    assert_eq!(
        cell("dttm"),
        Cell::Timestamp {
            v: "2026-12-22T09:00:00.123".to_owned(),
            zoned: false
        }
    );
    assert_eq!(
        cell("ts"),
        Cell::Timestamp {
            v: "2026-12-22T09:00:00Z".to_owned(),
            zoned: true
        }
    );
    assert_eq!(
        cell("tm"),
        Cell::Time {
            v: "-838:59:58.500".to_owned()
        }
    );
    assert_eq!(cell("yr"), int("2026"));
    assert_eq!(cell("en"), t("b"));
    assert_eq!(cell("st"), t("x,z"));
    assert!(matches!(cell("pt"), Cell::Unsupported { .. }));

    // Column types as the client shows them.
    let kind = |name: &str| result.columns[col(name)].column_type;
    assert_eq!(kind("flag"), ColumnType::Bool);
    assert_eq!(kind("wide"), ColumnType::Int);
    assert_eq!(kind("dec_"), ColumnType::Decimal);
    assert_eq!(kind("d"), ColumnType::Float);
    assert_eq!(kind("bin"), ColumnType::Bytes);
    assert_eq!(kind("j"), ColumnType::Json);
    assert_eq!(kind("dttm"), ColumnType::Timestamp);

    // A flag column holding something other than 0 or 1 is a number, not a boolean.
    assert_eq!(result.rows[1][col("flag")], int("2"));
    assert_eq!(result.rows[3][col("flag")], int("-1"));
    assert_eq!(result.rows[2][col("flag")], Cell::Bool { v: false });
    // Zero and partial dates are shown as they are, not invented into valid ones.
    assert_eq!(
        result.rows[1][col("dt")],
        Cell::Date {
            v: "0000-00-00".to_owned()
        }
    );
    assert_eq!(
        result.rows[2][col("dt")],
        Cell::Date {
            v: "2024-00-15".to_owned()
        }
    );
    assert!(matches!(
        result.rows[1][col("dttm")],
        Cell::Timestamp { zoned: false, .. }
    ));
    assert_eq!(
        result.rows[1][col("tm")],
        Cell::Time {
            v: "838:59:59.000".to_owned()
        }
    );
    assert_eq!(
        result.rows[2][col("tm")],
        Cell::Time {
            v: "-00:00:01.000".to_owned()
        }
    );
    // The ends of the float ranges survive.
    assert_eq!(
        result.rows[3][col("f")],
        Cell::Float {
            v: "3.4028235e38".to_owned()
        }
    );
    assert_eq!(
        result.rows[3][col("d")],
        Cell::Float {
            v: "-1.7976931348623157e308".to_owned()
        }
    );
    // Missing values are null.
    assert_eq!(result.rows[1][col("c")], Cell::Null);
    drop(session);
    scratch.cleanup().await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_timestamp_is_an_instant_whatever_the_server_zone_is() {
    let scratch = Scratch::with(
        "CREATE TABLE z (id INT PRIMARY KEY, ts TIMESTAMP NULL, dt DATETIME);;\
         SET SESSION time_zone = '+05:00';;\
         INSERT INTO z VALUES (1, '2026-06-01 12:00:00', '2026-06-01 12:00:00')",
    )
    .await;
    let mut session = scratch.agent().await;
    let result = run(
        session.as_mut(),
        "SELECT ts, dt, @@session.time_zone FROM z",
    )
    .await
    .expect("rows");
    // The row was written in +05:00, so the instant is 07:00 UTC. The session reads in UTC.
    assert_eq!(
        result.rows[0][0],
        Cell::Timestamp {
            v: "2026-06-01T07:00:00Z".to_owned(),
            zoned: true
        }
    );
    assert_eq!(
        result.rows[0][1],
        Cell::Timestamp {
            v: "2026-06-01T12:00:00".to_owned(),
            zoned: false
        }
    );
    assert_eq!(result.rows[0][2], t("+00:00"));
    drop(session);
    scratch.cleanup().await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn long_values_are_cut_for_the_preview_and_keep_their_size() {
    let scratch =
        Scratch::with("CREATE TABLE big (id INT PRIMARY KEY, t LONGTEXT, b LONGBLOB, j JSON)")
            .await;
    scratch
        .admin_script(
            "INSERT INTO big VALUES (1, REPEAT('é', 3000000), REPEAT(0x41, 6000000), \
             JSON_ARRAY(REPEAT('x', 100000)))",
        )
        .await;
    let mut session = scratch.agent().await;
    let mut query = read_query("SELECT t, b, j FROM big");
    query.cell_preview_bytes = 4096;
    let result = run_query(session.as_mut(), query).await.expect("rows");
    match &result.rows[0][0] {
        Cell::Text {
            v,
            truncated,
            bytes,
        } => {
            assert!(*truncated);
            assert_eq!(*bytes, 6_000_000);
            assert!(v.len() <= 4096 && std::str::from_utf8(v.as_bytes()).is_ok());
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(result.rows[0][1], Cell::Bytes { size: 6_000_000 });
    // The text is longer than one value may be. The JSON is not.
    let json = format!("[\"{}\"]", "x".repeat(100_000));
    assert_eq!(result.long, [(0, 2, json)]);
    assert!(matches!(
        &result.rows[0][2],
        Cell::Text {
            truncated: true,
            ..
        }
    ));
    drop(session);
    scratch.cleanup().await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn parameters_keep_their_type_and_missing_or_extra_ones_are_errors() {
    let scratch = Scratch::with("CREATE TABLE p (id BIGINT UNSIGNED PRIMARY KEY, name VARCHAR(20), at DATETIME, n DECIMAL(20,5))").await;
    scratch
        .admin_script("INSERT INTO p VALUES (18446744073709551615, 'x', '2026-01-02 03:04:05', 1.50000), (7, 'y', '2026-01-02 03:04:06', 2.25000)")
        .await;
    let mut session = scratch.agent().await;

    let mut query = read_query("SELECT name FROM p WHERE id = ?");
    query.params = vec![untyped(int("18446744073709551615"))];
    let result = run_query(session.as_mut(), query).await.expect("rows");
    assert_eq!(result.rows, vec![vec![t("x")]]);

    let mut query = read_query("SELECT name FROM p WHERE at = ? AND n = ?");
    query.params = vec![
        untyped(Cell::Timestamp {
            v: "2026-01-02T03:04:06".to_owned(),
            zoned: false,
        }),
        untyped(Cell::Decimal {
            v: "2.25".to_owned(),
        }),
    ];
    let result = run_query(session.as_mut(), query).await.expect("rows");
    assert_eq!(result.rows, vec![vec![t("y")]]);

    let mut query = read_query("SELECT ?, ?, ?");
    query.params = vec![
        untyped(Cell::Bool { v: true }),
        untyped(Cell::Float {
            v: "0.1".to_owned(),
        }),
        untyped(t("ünï")),
    ];
    let result = run_query(session.as_mut(), query).await.expect("rows");
    assert_eq!(result.rows[0][0], int("1"));
    assert_eq!(
        result.rows[0][1],
        Cell::Float {
            v: "0.1".to_owned()
        }
    );
    assert_eq!(result.rows[0][2], t("ünï"));

    let missing = run_query(session.as_mut(), read_query("SELECT ?"))
        .await
        .expect_err("missing");
    assert_eq!(missing.code, ErrorCode::MissingBinding);
    let mut query = read_query("SELECT 1");
    query.params = vec![untyped(int("1"))];
    let extra = run_query(session.as_mut(), query).await.expect_err("extra");
    assert_eq!(extra.code, ErrorCode::InvalidRequest);
    let mut query = read_query("SELECT ?");
    query.params = vec![untyped(Cell::Bytes { size: 3 })];
    let bytes = run_query(session.as_mut(), query).await.expect_err("bytes");
    assert_eq!(bytes.code, ErrorCode::InvalidRequest);
    // The session is fine afterwards.
    assert_eq!(
        run(session.as_mut(), "SELECT 1").await.expect("again").rows,
        vec![vec![int("1")]]
    );
    drop(session);
    scratch.cleanup().await;
}
