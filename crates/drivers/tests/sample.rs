//! The made-up shop that Mirno writes for a person who wants to look around.

#![allow(clippy::unwrap_used, reason = "tests")]

use chrono::NaiveDate;
use mirno_drivers::write_sample;
use rusqlite::Connection;

const TODAY: &str = "2026-12-26";

fn today() -> NaiveDate {
    TODAY.parse().unwrap()
}

fn one<T: rusqlite::types::FromSql>(db: &Connection, sql: &str) -> T {
    db.query_row(sql, [], |row| row.get(0)).unwrap()
}

#[tokio::test]
async fn the_orders_end_yesterday_and_every_row_fits_the_others() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shop.sqlite");
    write_sample(&path, today()).await.unwrap();
    let db = Connection::open(&path).unwrap();
    let last: String = one(&db, "SELECT max(date(ordered_at)) FROM orders");
    assert_eq!(last, "2026-12-25");
    let broken: i64 = one(&db, "SELECT count(*) FROM pragma_foreign_key_check");
    assert_eq!(broken, 0);
    let too_early: i64 = one(
        &db,
        "SELECT count(*) FROM orders o JOIN customers c ON c.id = o.customer_id
         WHERE o.ordered_at < c.joined_at",
    );
    assert_eq!(too_early, 0);
    let empty: i64 = one(
        &db,
        "SELECT count(*) FROM orders WHERE id NOT IN (SELECT order_id FROM order_items)",
    );
    assert_eq!(empty, 0);
    // Every week has sales, so a chart of them has no holes.
    let weeks: i64 = one(&db, "SELECT count(*) FROM weekly_sales");
    assert_eq!(weeks, 27);
    let elsewhere: i64 = one(
        &db,
        "SELECT count(*) FROM customers WHERE email NOT LIKE '%@example.com'",
    );
    assert_eq!(elsewhere, 0);
    // Nothing that was only needed to write it is left.
    let names: String = one(
        &db,
        "SELECT group_concat(name, ' ') FROM (SELECT name FROM sqlite_schema
         WHERE type IN ('table', 'view') ORDER BY name)",
    );
    assert_eq!(names, "customers order_items orders products weekly_sales");
}

#[tokio::test]
async fn it_leaves_one_file_and_takes_the_place_of_what_a_stopped_attempt_left() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shop.sqlite");
    std::fs::write(&path, "half a file").unwrap();
    write_sample(&path, today()).await.unwrap();
    write_sample(&path, today()).await.unwrap();
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    let customers: i64 = one(
        &Connection::open(&path).unwrap(),
        "SELECT count(*) FROM customers",
    );
    assert_eq!(customers, 240);
}

#[tokio::test]
async fn a_folder_that_is_not_there_gives_a_reason_without_a_path() {
    let dir = tempfile::tempdir().unwrap();
    let error = write_sample(&dir.path().join("gone").join("shop.sqlite"), today())
        .await
        .unwrap_err();
    assert!(!error.to_string().contains("gone"), "{error}");
}
