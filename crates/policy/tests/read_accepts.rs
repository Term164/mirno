#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{ALL, read, refusal};
use mirno_contracts::Dialect::{Mysql, Postgres, Sqlite};

/// Queries every dialect accepts.
const EVERYWHERE: &[&str] = &[
    "SELECT 1",
    "select 1;",
    "SELECT 1 ;  ",
    "SELECT * FROM users",
    "SELECT id, name FROM users WHERE id = 1 AND name LIKE 'a%' ORDER BY name DESC LIMIT 10 OFFSET 5",
    "SELECT u.id, o.total FROM users u LEFT JOIN orders o ON o.user_id = u.id",
    "SELECT u.id FROM users u INNER JOIN orders o USING (id)",
    "SELECT customer_id, COUNT(*) AS n, SUM(total) AS revenue, AVG(total) FROM orders GROUP BY customer_id HAVING COUNT(*) > 2",
    "SELECT CASE WHEN total > 100 THEN 'big' WHEN total > 10 THEN 'mid' ELSE 'small' END AS size FROM orders",
    "SELECT id FROM users WHERE id IN (SELECT user_id FROM orders)",
    "SELECT id FROM users WHERE EXISTS (SELECT 1 FROM orders o WHERE o.user_id = users.id)",
    "SELECT id FROM users UNION SELECT id FROM admins",
    "SELECT id FROM users UNION ALL SELECT id FROM admins EXCEPT SELECT id FROM banned",
    "SELECT id FROM users INTERSECT SELECT id FROM admins",
    "VALUES (1, 'a'), (2, 'b')",
    "(SELECT 1) UNION (SELECT 2)",
    "SELECT * FROM (SELECT id FROM users) AS t",
    "WITH c AS (SELECT id FROM users) SELECT * FROM c",
    "SELECT id, ROW_NUMBER() OVER (PARTITION BY customer_id ORDER BY created_at) AS rn FROM orders",
    "SELECT id, SUM(total) OVER (PARTITION BY customer_id ORDER BY created_at ROWS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW) FROM orders",
    "SELECT id, LAG(total, 1) OVER w, LEAD(total) OVER w FROM orders WINDOW w AS (PARTITION BY customer_id ORDER BY created_at)",
    "SELECT RANK() OVER (ORDER BY total DESC), DENSE_RANK() OVER (ORDER BY total), NTILE(4) OVER (ORDER BY total) FROM orders",
    "SELECT COALESCE(a, b, 0), NULLIF(a, 0), UPPER(name), LOWER(name), LENGTH(name), SUBSTR(name, 1, 3), TRIM(name), ROUND(total, 2), ABS(total) FROM t",
    "SELECT DISTINCT status FROM orders",
    "SELECT COUNT(DISTINCT customer_id) FROM orders",
    "SELECT a FROM t WHERE b BETWEEN 1 AND 10 AND c IS NOT NULL AND d NOT IN (1, 2, 3)",
    "SELECT CAST(total AS INTEGER) FROM orders",
    "SELECT a || b FROM t",
    "SELECT 1 + 2 * 3 - 4 / 5",
    "SELECT id FROM orders WHERE total > (SELECT AVG(total) FROM orders)",
    "SELECT MAX(total), MIN(total) FROM orders",
    "SELECT * FROM a, b WHERE a.id = b.id",
    "SELECT /* a harmless comment */ 1 -- trailing",
    "SELECT 'it''s' AS quoted",
    "SELECT 'a;b' AS semi",
    "SELECT 1 FROM t WHERE x = 'DROP TABLE users'",
];

#[test]
fn accepted_in_every_dialect() {
    for dialect in ALL {
        for sql in EVERYWHERE {
            read(dialect, sql);
        }
    }
}

#[test]
fn sqlite_analytics() {
    let queries = [
        "SELECT strftime('%Y-%m', created_at) AS month, COUNT(*) AS orders, SUM(total) AS revenue FROM orders GROUP BY 1 ORDER BY 1",
        "WITH RECURSIVE weeks(week_start) AS (
             SELECT date('2024-01-01', 'weekday 1', '-7 days')
             UNION ALL
             SELECT date(week_start, '+7 days') FROM weeks WHERE week_start < date('2024-12-30')
         )
         SELECT w.week_start, COUNT(o.id) AS orders
         FROM weeks w LEFT JOIN orders o ON date(o.created_at, 'weekday 1', '-7 days') = w.week_start
         GROUP BY w.week_start ORDER BY w.week_start",
        "SELECT COUNT(*) FILTER (WHERE status = 'paid') AS paid, COUNT(*) FILTER (WHERE status = 'refunded') AS refunded FROM orders",
        "SELECT customer_id, total, SUM(total) OVER (PARTITION BY customer_id ORDER BY created_at) AS running FROM orders",
        "SELECT datetime('now', '-7 days'), julianday('now') - julianday(created_at) FROM orders",
        "SELECT json_extract(payload, '$.user.id') AS uid, json_array_length(payload, '$.items') FROM events",
        "SELECT value FROM events, json_each(events.payload, '$.tags')",
        "SELECT payload ->> '$.name' FROM events",
        "SELECT ?, ?2, ?",
        "SELECT group_concat(name, ', ') FROM users",
        "SELECT typeof(x), printf('%.2f', total), iif(total > 0, 'a', 'b'), ifnull(a, 0) FROM t",
        "SELECT main.users.id FROM main.users",
    ];
    for sql in queries {
        read(Sqlite, sql);
    }
}

#[test]
fn postgres_analytics() {
    let queries = [
        "SELECT date_trunc('week', created_at) AS week, COUNT(*) AS orders FROM orders GROUP BY 1 ORDER BY 1",
        "WITH RECURSIVE weeks AS (
             SELECT date_trunc('week', DATE '2024-01-01') AS week_start
             UNION ALL
             SELECT week_start + INTERVAL '1 week' FROM weeks WHERE week_start < DATE '2024-12-30'
         )
         SELECT w.week_start, COUNT(o.id) AS orders
         FROM weeks w LEFT JOIN orders o ON date_trunc('week', o.created_at) = w.week_start
         GROUP BY w.week_start ORDER BY w.week_start",
        "SELECT week_start::date FROM generate_series(DATE '2024-01-01', DATE '2024-12-31', INTERVAL '1 week') AS week_start",
        "SELECT COUNT(*) FILTER (WHERE status = 'paid') AS paid, SUM(total) FILTER (WHERE status = 'paid') FROM orders",
        "SELECT customer_id, percentile_cont(0.5) WITHIN GROUP (ORDER BY total) FROM orders GROUP BY customer_id",
        "SELECT string_agg(name, ', ' ORDER BY name), array_agg(DISTINCT id) FROM users",
        "SELECT * FROM users WHERE id = $1 AND created_at > $2",
        "SELECT payload->'user'->>'id' AS uid, jsonb_array_length(payload->'items') FROM events",
        "SELECT e.id, t.value FROM events e CROSS JOIN LATERAL jsonb_array_elements_text(e.payload->'tags') AS t(value)",
        "SELECT e.id, x FROM events e, LATERAL (SELECT 1 AS x) s",
        "SELECT pg_catalog.date_trunc('day', now()), pg_catalog.lower(name) FROM users",
        "SELECT created_at AT TIME ZONE 'UTC', EXTRACT(EPOCH FROM created_at), to_char(created_at, 'YYYY-MM') FROM orders",
        "SELECT id FROM users WHERE name ~* '^a' AND tags @> ARRAY['x'] AND email ILIKE '%@example.com'",
        "SELECT unnest(ARRAY[1, 2, 3])",
        "SELECT DISTINCT ON (customer_id) customer_id, total FROM orders ORDER BY customer_id, total DESC",
        "SELECT * FROM ONLY users",
        "SELECT x::numeric(10, 2), y::text[], z::timestamptz FROM t",
        "SELECT * FROM users TABLESAMPLE SYSTEM (10)",
        "SELECT a FROM t GROUP BY GROUPING SETS ((a), ())",
        "SELECT a FROM t GROUP BY ROLLUP (a, b)",
        "SELECT * FROM t WHERE a = ANY($1)",
    ];
    for sql in queries {
        read(Postgres, sql);
    }
}

#[test]
fn mysql_analytics() {
    let queries = [
        "SELECT DATE_FORMAT(created_at, '%Y-%m') AS month, COUNT(*) FROM orders GROUP BY month ORDER BY month",
        "WITH RECURSIVE weeks (week_start) AS (
             SELECT DATE('2024-01-01')
             UNION ALL
             SELECT DATE_ADD(week_start, INTERVAL 7 DAY) FROM weeks WHERE week_start < '2024-12-30'
         )
         SELECT w.week_start, COUNT(o.id) FROM weeks w LEFT JOIN orders o ON YEARWEEK(o.created_at, 1) = YEARWEEK(w.week_start, 1) GROUP BY w.week_start",
        "SELECT `id`, `name` FROM `users` WHERE `id` = ? LIMIT 10, 5",
        "SELECT IFNULL(a, 0), IF(a > 1, 'x', 'y'), GROUP_CONCAT(name SEPARATOR ',') FROM t GROUP BY b",
        "SELECT JSON_EXTRACT(payload, '$.user.id'), payload->>'$.name', JSON_UNQUOTE(JSON_EXTRACT(payload, '$.x')) FROM events",
        "SELECT SUM(total) OVER (PARTITION BY customer_id ORDER BY created_at) FROM orders",
        "SELECT SQL_NO_CACHE id FROM users",
        "SELECT TIMESTAMPDIFF(DAY, a, b), DATEDIFF(a, b), NOW(), CURDATE(), YEAR(a), MONTH(a), WEEK(a) FROM t",
        "SELECT * FROM users WHERE name REGEXP '^a' AND MATCH(bio) AGAINST ('x')",
        "SELECT CONCAT(first, ' ', last), SUBSTRING_INDEX(email, '@', -1), LEFT(name, 2), RIGHT(name, 2), REPLACE(name, 'a', 'b') FROM users",
        "SELECT @a",
        "SELECT * FROM db1.users",
    ];
    for sql in queries {
        read(Mysql, sql);
    }
}

#[test]
fn reports_what_the_query_touches() {
    let found = read(
        Postgres,
        "WITH recent AS (SELECT id, total FROM public.orders WHERE total > $2) \
         SELECT u.name, count(*) AS n FROM users u JOIN recent r ON r.id = u.id WHERE u.id = $1 GROUP BY u.name",
    );
    let tables: Vec<(&str, &str)> = found
        .tables
        .iter()
        .map(|t| (t.schema.as_str(), t.name.as_str()))
        .collect();
    assert_eq!(tables, [("public", "orders"), ("", "users")]);
    assert_eq!(found.parameters, 2);
    assert!(found.columns.contains(&"name".to_owned()));
    assert!(found.columns.contains(&"total".to_owned()));
    assert!(found.functions.contains(&"count".to_owned()));
    assert!(
        !found.columns.contains(&"*".to_owned()),
        "count(*) does not read a column"
    );
}

#[test]
fn wildcards_are_reported() {
    for dialect in ALL {
        assert!(
            read(dialect, "SELECT * FROM t")
                .columns
                .contains(&"*".to_owned())
        );
        assert!(
            read(dialect, "SELECT t.* FROM t")
                .columns
                .contains(&"*".to_owned())
        );
    }
}

#[test]
fn join_using_columns_are_reported() {
    for dialect in ALL {
        let found = read(dialect, "SELECT 1 FROM a JOIN b USING (secret)");
        assert!(found.columns.contains(&"secret".to_owned()), "{dialect:?}");
    }
}

#[test]
fn identifiers_fold_the_way_each_engine_does() {
    let found = read(
        Postgres,
        r#"SELECT Name FROM Users u JOIN "Orders" o ON true"#,
    );
    let names: Vec<&str> = found.tables.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["users", "Orders"]);
    assert_eq!(found.columns, ["name"]);
}

#[test]
fn ctes_hide_only_where_they_are_visible() {
    for dialect in ALL {
        // Not recursive: the CTE body reads the real table.
        let found = read(
            dialect,
            "WITH users AS (SELECT * FROM users) SELECT * FROM users",
        );
        assert_eq!(found.tables.len(), 1, "{dialect:?}");
        assert_eq!(found.tables[0].name, "users");

        // The CTE name is not visible to an earlier sibling.
        let found = read(
            dialect,
            "WITH a AS (SELECT * FROM b), b AS (SELECT 1) SELECT * FROM a",
        );
        assert_eq!(
            found
                .tables
                .iter()
                .map(|t| t.name.as_str())
                .collect::<Vec<_>>(),
            ["b"],
            "{dialect:?}"
        );

        // Visible to a later sibling and the body.
        let found = read(
            dialect,
            "WITH a AS (SELECT 1), b AS (SELECT * FROM a) SELECT * FROM b, a",
        );
        assert!(found.tables.is_empty(), "{dialect:?}");

        // A CTE in one subquery does not hide a real table of the same name outside it.
        let found = read(
            dialect,
            "SELECT * FROM (WITH secrets AS (SELECT 1) SELECT * FROM secrets) s, secrets",
        );
        assert_eq!(
            found
                .tables
                .iter()
                .map(|t| t.name.as_str())
                .collect::<Vec<_>>(),
            ["secrets"],
            "{dialect:?}"
        );

        // A schema-qualified name is never a CTE.
        let found = read(dialect, "WITH users AS (SELECT 1) SELECT * FROM main.users");
        assert_eq!(found.tables.len(), 1, "{dialect:?}");

        // Recursive CTEs see themselves.
        let found = read(
            dialect,
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 5) SELECT i FROM n",
        );
        assert!(found.tables.is_empty(), "{dialect:?}");

        // Nested CTEs shadow within their own query only.
        let found = read(
            dialect,
            "WITH outer_cte AS (WITH inner_cte AS (SELECT 1) SELECT * FROM inner_cte) SELECT * FROM outer_cte, inner_cte",
        );
        assert_eq!(
            found
                .tables
                .iter()
                .map(|t| t.name.as_str())
                .collect::<Vec<_>>(),
            ["inner_cte"],
            "{dialect:?}"
        );
    }
}

#[test]
fn parameters_are_counted_per_dialect() {
    assert_eq!(read(Postgres, "SELECT $1, $3, $2, $3").parameters, 3);
    assert_eq!(read(Postgres, "SELECT 1").parameters, 0);
    assert_eq!(read(Sqlite, "SELECT ?, ?, ?").parameters, 3);
    assert_eq!(read(Sqlite, "SELECT ?3, ?").parameters, 4);
    assert_eq!(read(Sqlite, "SELECT ?1, ?1").parameters, 1);
    assert_eq!(read(Mysql, "SELECT ?, ? FROM t WHERE a = ?").parameters, 3);
    // A placeholder inside a string or comment is not a parameter.
    for dialect in ALL {
        assert_eq!(
            read(dialect, "SELECT '?' /* ? */ -- ?\n").parameters,
            0,
            "{dialect:?}"
        );
    }
}

#[test]
fn functions_are_reported_lower_case_without_schema() {
    let found = read(Postgres, "SELECT PG_CATALOG.Lower(a), COUNT(*) FROM t");
    assert_eq!(found.functions, ["lower", "count"]);
}

#[test]
fn postgres_reports_every_name_the_statement_spells() {
    let names = |sql: &str| read(Postgres, sql).identifiers;
    let found = names(
        r#"SELECT CEIL(x), "MixedCase", t.f, (t).g, substring(a FROM 1), now() AT TIME ZONE 'UTC' FROM app.t -- hidden
           /* hidden2 */ WHERE a = 'in_string'"#,
    );
    for name in [
        "select",
        "ceil",
        "x",
        "MixedCase",
        "t",
        "f",
        "g",
        "substring",
        "from",
        "at",
        "time",
        "zone",
        "app",
        "now",
    ] {
        assert!(found.contains(&name.to_owned()), "{name}: {found:?}");
    }
    for name in ["hidden", "hidden2", "in_string", "CEIL"] {
        assert!(!found.contains(&name.to_owned()), "{name}: {found:?}");
    }
    // PostgreSQL cuts a name at 63 bytes.
    let long = "a".repeat(80);
    assert!(names(&format!("SELECT {long} FROM t")).contains(&"a".repeat(63)));
    // Other engines do not need it.
    assert!(read(Mysql, "SELECT 1").identifiers.is_empty());
}

#[test]
fn a_unicode_escaped_name_is_refused() {
    refusal(Postgres, r#"SELECT U&"d\0061ta" FROM t"#);
    refusal(Postgres, r#"SELECT u&"x" FROM t"#);
    // Bit-and of a column called u and a quoted column is still fine.
    read(Postgres, r#"SELECT u & "x" FROM t"#);
}

#[test]
fn postgres_reports_the_names_after_a_dot_that_may_be_calls() {
    let after = |sql: &str| read(Postgres, sql).after_dot;
    let found = after(
        r#"SELECT (1).pg_sleep, ('x'::text) . current_setting, x.pg_cancel_backend, t.row_to_json,
                  t /* c */ . "To_JSONB", u.name, app.t.f, s.count, s.upper, lower(u.id)
           FROM generate_series(1,1) x, app.t, (SELECT 1 AS count) s"#,
    );
    for name in [
        "pg_sleep",
        "current_setting",
        "pg_cancel_backend",
        "row_to_json",
        "To_JSONB",
        "name",
        "t",
        "f",
        "id",
    ] {
        assert!(found.contains(&name.to_owned()), "{name}: {found:?}");
    }
    // Approved functions that read one value cannot show more than the value they get, and a
    // name followed by a parenthesis is a call the tree shows.
    for name in ["count", "upper", "lower", "generate_series"] {
        assert!(!found.contains(&name.to_owned()), "{name}: {found:?}");
    }
}

#[test]
fn postgres_names_are_cut_where_the_server_cuts_them() {
    // 62 ASCII bytes and a two-byte letter: the letter would end at byte 64.
    let split = format!("{}é", "a".repeat(62));
    let found = read(Postgres, &format!("SELECT {split}x FROM t")).identifiers;
    assert!(found.contains(&"a".repeat(62)), "{found:?}");
    // The cut is at 63 bytes when that is the end of a letter.
    let exact = format!("{}é", "a".repeat(61));
    let found = read(Postgres, &format!("SELECT {exact} FROM t")).identifiers;
    assert!(found.contains(&exact), "{found:?}");
    // Only A to Z are folded: the server does not fold other letters.
    let found = read(Postgres, "SELECT É, Ab FROM t").identifiers;
    assert!(found.contains(&"É".to_owned()), "{found:?}");
    assert!(found.contains(&"ab".to_owned()), "{found:?}");
}
