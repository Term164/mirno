#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "tests"
)]
//! Walking from one row to the rows it is connected to, on real files.

mod common;

use common::*;
use mirno_contracts::*;

/// One order is a gift for a customer who is not there, as in a database that never checked.
const SHOP: &str = "PRAGMA foreign_keys = OFF;
  CREATE TABLE customers (id INTEGER PRIMARY KEY, name TEXT, pin TEXT);
  INSERT INTO customers VALUES (1, 'Ada', 'p1'), (2, 'Ben''s', 'p2');
  CREATE TABLE orders (id INTEGER PRIMARY KEY, customer_id INT REFERENCES customers (id),
    gift_for INT REFERENCES customers, total DECIMAL(6,2));
  INSERT INTO orders VALUES (10, 1, 2, 5.5), (11, 1, NULL, 6), (12, 2, 99, 7);
  CREATE TABLE lines (order_id INT REFERENCES orders (id), nr INT, item TEXT, PRIMARY KEY (order_id, nr));
  INSERT INTO lines VALUES (10, 1, 'a'), (10, 2, 'b'), (11, 1, 'c');
  CREATE TABLE parts (id INTEGER PRIMARY KEY, order_id INT, nr INT, parent INT REFERENCES parts (id),
    FOREIGN KEY (order_id, nr) REFERENCES lines (order_id, nr));
  INSERT INTO parts VALUES (1, 10, 2, NULL), (2, 10, 2, 1), (3, 10, 1, 1);
  CREATE VIEW totals AS SELECT id, total FROM orders;";

async fn bench() -> Bench {
    let b = Bench::new().await;
    for id in [LOCAL, SANDBOX, PROD] {
        b.sql(id, SHOP);
    }
    b
}

/// The key in these columns of `table`, which points at the other one.
fn link(side: LinkSide, table: &str, columns: &[&str], points_at: &str) -> RowLink {
    let named = |name: &str| TableRef {
        schema: "main".into(),
        name: name.into(),
    };
    RowLink {
        side,
        table: named(table),
        columns: columns.iter().map(|&name| name.to_owned()).collect(),
        points_at: named(points_at),
    }
}

async fn follow(
    b: &Bench,
    result: &ResultId,
    row: u32,
    link: Option<RowLink>,
) -> Result<FoundRows, ServiceError> {
    let request = Request::FollowRow {
        result_id: result.clone(),
        row,
        link,
    };
    match b.h.req(request).await? {
        Response::FollowRow { found } => Ok(found),
        other => panic!("{other:?}"),
    }
}

async fn rows_of(b: &Bench, result: &ResultId) -> Option<TableRef> {
    let request = Request::GetEditing {
        result_id: result.clone(),
    };
    match b.h.req(request).await.unwrap() {
        Response::GetEditing { rows_of, .. } => rows_of,
        other => panic!("{other:?}"),
    }
}

fn text(found: &FoundRows) -> Vec<String> {
    let shown = |cell: &Cell| cell.as_text().unwrap_or("NULL").to_owned();
    let line = |row: &Vec<Cell>| row.iter().map(shown).collect::<Vec<_>>().join(" ");
    found.rows.iter().map(line).collect()
}

#[tokio::test]
async fn a_row_is_read_as_a_whole_and_leads_to_the_row_it_belongs_to() {
    let mut b = bench().await;
    let result = b
        .read(PROD, "SELECT total, id FROM orders ORDER BY id")
        .await;
    let order = follow(&b, &result.result_id, 0, None).await.unwrap();
    assert_eq!(order.table.name, "orders");
    assert_eq!(text(&order), ["10 1 2 5.5"]);
    assert!(!order.more);
    assert_eq!(order.sql, "SELECT *\nFROM \"orders\"\nWHERE \"id\" = 10");

    let to = |column| Some(link(LinkSide::BelongsTo, "orders", &[column], "customers"));
    let customer = follow(&b, &order.result_id, 0, to("customer_id")).await;
    let customer = customer.unwrap();
    assert_eq!(customer.table.name, "customers");
    assert_eq!(text(&customer), ["1 Ada p1"]);
    // A key that names no column of the other table means its primary key.
    let other = follow(&b, &order.result_id, 0, to("gift_for")).await;
    assert_eq!(text(&other.unwrap()), ["2 Ben's p2"]);

    // Each row that was found leads on.
    let from = link(
        LinkSide::PointsHere,
        "orders",
        &["customer_id"],
        "customers",
    );
    let orders = follow(&b, &customer.result_id, 0, Some(from)).await;
    let orders = orders.unwrap();
    assert_eq!(text(&orders), ["10 1 2 5.5", "11 1 NULL 6"]);
    let second = follow(&b, &orders.result_id, 1, None).await.unwrap();
    assert_eq!(text(&second), ["11 1 NULL 6"]);
}

#[tokio::test]
async fn a_key_of_several_columns_and_a_table_that_points_at_itself_are_followed() {
    let mut b = bench().await;
    let result = b
        .read(LOCAL, "SELECT * FROM lines ORDER BY order_id, nr")
        .await;
    let from = link(LinkSide::PointsHere, "parts", &["order_id", "nr"], "lines");
    let parts = follow(&b, &result.result_id, 1, Some(from)).await.unwrap();
    assert_eq!(text(&parts), ["1 10 2 NULL", "2 10 2 1"]);
    let own = |side| Some(link(side, "parts", &["parent"], "parts"));
    let parent = follow(&b, &parts.result_id, 1, own(LinkSide::BelongsTo)).await;
    assert_eq!(text(&parent.unwrap()), ["1 10 2 NULL"]);
    let children = follow(&b, &parts.result_id, 0, own(LinkSide::PointsHere)).await;
    assert_eq!(text(&children.unwrap()), ["2 10 2 1", "3 10 1 1"]);
}

#[tokio::test]
async fn only_a_few_rows_are_read_and_the_statement_gives_all_of_them() {
    let mut b = bench().await;
    b.sql(
        LOCAL,
        "WITH RECURSIVE n (i) AS (SELECT 100 UNION ALL SELECT i + 1 FROM n WHERE i < 150)
         INSERT INTO orders SELECT i, 2, NULL, 1 FROM n;",
    );
    let result = b.read(LOCAL, "SELECT * FROM customers WHERE id = 2").await;
    let from = link(
        LinkSide::PointsHere,
        "orders",
        &["customer_id"],
        "customers",
    );
    let found = follow(&b, &result.result_id, 0, Some(from)).await.unwrap();
    assert_eq!(found.rows.len(), defaults().limits.follow.max_rows as usize);
    assert!(found.more);
    assert_eq!(
        found.sql,
        "SELECT *\nFROM \"orders\"\nWHERE \"customer_id\" = 2\nORDER BY \"id\""
    );
    assert_eq!(b.read(LOCAL, &found.sql).await.rows, 52);
}

#[tokio::test]
async fn nothing_is_read_where_there_is_no_value_or_no_row() {
    let mut b = bench().await;
    let result = b.read(LOCAL, "SELECT * FROM orders ORDER BY id").await;
    let to = || {
        Some(link(
            LinkSide::BelongsTo,
            "orders",
            &["gift_for"],
            "customers",
        ))
    };
    let empty = follow(&b, &result.result_id, 1, to()).await.unwrap_err();
    assert_eq!(empty.code, ErrorCode::InvalidRequest);
    assert_eq!(empty.message, "This row has no value in gift_for.");
    let gone = follow(&b, &result.result_id, 2, to()).await.unwrap();
    assert!(gone.rows.is_empty(), "the row it points at is not there");
    b.sql(
        LOCAL,
        "PRAGMA foreign_keys = OFF; DELETE FROM orders WHERE id = 12;",
    );
    let deleted = follow(&b, &result.result_id, 2, None).await.unwrap();
    assert!(deleted.rows.is_empty());
    let beyond = follow(&b, &result.result_id, 99, None).await.unwrap_err();
    assert_eq!(beyond.code, ErrorCode::ResultExpired);
}

#[tokio::test]
async fn a_link_has_to_be_a_foreign_key_of_the_table() {
    let mut b = bench().await;
    let result = b.read(LOCAL, "SELECT * FROM orders ORDER BY id").await;
    for wrong in [
        link(LinkSide::BelongsTo, "orders", &["total"], "customers"),
        link(LinkSide::BelongsTo, "orders", &["customer_id"], "parts"),
        link(LinkSide::BelongsTo, "parts", &["parent"], "parts"),
        link(
            LinkSide::PointsHere,
            "orders",
            &["customer_id"],
            "customers",
        ),
        link(LinkSide::PointsHere, "accounts", &["id"], "orders"),
        link(LinkSide::PointsHere, "nowhere", &["id"], "orders"),
    ] {
        let error = follow(&b, &result.result_id, 0, Some(wrong)).await;
        let error = error.unwrap_err();
        assert_eq!(error.code, ErrorCode::NotFound, "{}", error.message);
    }
}

#[tokio::test]
async fn a_result_says_which_table_its_rows_are_of() {
    let mut b = bench().await;
    for (sql, expected) in [
        ("SELECT * FROM orders", Some("orders")),
        ("SELECT id FROM orders WHERE total > 5", Some("orders")),
        ("SELECT total FROM orders", None),
        ("SELECT count(*) FROM orders", None),
        (
            "SELECT o.id FROM orders o JOIN customers c ON c.id = o.customer_id",
            None,
        ),
        ("SELECT * FROM totals", None),
        ("SELECT * FROM keyless", None),
    ] {
        let result = b.read(LOCAL, sql).await;
        let table = rows_of(&b, &result.result_id).await;
        assert_eq!(table.map(|table| table.name).as_deref(), expected, "{sql}");
        if expected.is_none() {
            let refused = follow(&b, &result.result_id, 0, None).await.unwrap_err();
            assert_eq!(refused.code, ErrorCode::CapabilityDisabled, "{sql}");
        }
    }
}

#[tokio::test]
async fn rows_can_be_followed_where_nothing_can_be_changed() {
    let mut b = bench().await;
    let result = b.read(OTHER, "SELECT * FROM accounts").await;
    assert!(matches!(
        b.editing(&result.result_id).await.unwrap(),
        ResultEditing::Editable { .. }
    ));
    b.sql(
        LOCAL,
        "CREATE TABLE doubled (id INTEGER PRIMARY KEY, a INT, b INT GENERATED ALWAYS AS (a * 2));
      INSERT INTO doubled (id, a) VALUES (1, 4);",
    );
    let result = b.read(LOCAL, "SELECT * FROM doubled").await;
    assert!(matches!(
        b.editing(&result.result_id).await.unwrap(),
        ResultEditing::ReadOnly { .. }
    ));
    assert_eq!(
        rows_of(&b, &result.result_id).await.unwrap().name,
        "doubled"
    );
    let row = follow(&b, &result.result_id, 0, None).await.unwrap();
    assert_eq!(text(&row), ["1 4 8"]);
}
