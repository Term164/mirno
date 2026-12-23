#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use std::time::Instant;

use common::{ALL, has, read, refusal, star};
use mirno_contracts::Dialect::{Mysql, Postgres, Sqlite};
use mirno_contracts::{ErrorCode, TableRef};
use mirno_policy::classify_read;

#[test]
fn invisible_and_control_characters_are_refused_outside_strings() {
    for dialect in ALL {
        for sql in [
            "SELECT \u{feff}* FROM users",
            "SELECT \u{feff}ssn FROM users",
            "\u{feff}SELECT 1",
            "SELECT 1 FROM \u{feff}users",
            "SELECT 1\u{feff}",
            "SELECT\u{b}1",
            "SELECT\u{1}1",
            "SELECT\u{8}1 FROM t",
            "SELECT 1\u{1f}",
            "SELECT 1\u{7f}",
            "SELECT 1 FROM t WHERE a =\u{15}1",
        ] {
            refusal(dialect, sql);
        }
    }
}

#[test]
fn legitimate_text_keeps_working() {
    for dialect in ALL {
        // Whitespace every engine and the parser agree on.
        read(dialect, "SELECT\t1\u{c}FROM t\r\nWHERE a = 1");
        // Strings, quoted names and comments may hold any character.
        read(dialect, "SELECT '\u{feff}', '\u{1}' FROM t /* \u{feff} */");
        read(dialect, "SELECT 1 -- \u{feff} \u{b}\n");
        // Slovenian, Japanese, Arabic and emoji in strings.
        read(dialect, "SELECT 'Šentjernej', '東京', 'مرحبا', '😀' FROM t");
        read(
            dialect,
            "SELECT * FROM t WHERE name = 'Črnomelj' AND city = '大阪'",
        );
    }
    read(Sqlite, "SELECT \"\u{feff}ssn\", \"😀\" FROM \"顧客\"");
    read(Postgres, "SELECT \"\u{feff}ssn\", \"😀\" FROM \"顧客\"");
    read(Mysql, "SELECT `\u{feff}ssn`, `😀` FROM `顧客`");
    // Unquoted letters from other scripts are ordinary names.
    for dialect in ALL {
        let found = read(dialect, "SELECT ime_č, 名前, اسم FROM zaposlení");
        assert_eq!(found.tables.len(), 1, "{dialect:?}");
        assert!(has(&found, "名前"), "{dialect:?}");
    }
}

#[test]
fn a_function_after_in_does_not_hide_tables_beside_it() {
    for sql in [
        "SELECT 1 WHERE (SELECT id FROM users) IN json_each('[1]')",
        "SELECT 1 WHERE EXISTS (SELECT 1 FROM users) IN json_each('[1]')",
        "SELECT 1 WHERE 1 IN json_each((SELECT id FROM users))",
        "SELECT 1 FROM json_each((SELECT id FROM users))",
        "SELECT 1 FROM json_each('[1]') JOIN users ON 1 = 1",
    ] {
        let names: Vec<String> = read(Sqlite, sql)
            .tables
            .iter()
            .map(|t| t.name.clone())
            .collect();
        assert_eq!(names, ["users"], "{sql}");
    }
    refusal(
        Sqlite,
        "SELECT 1 WHERE (SELECT sql FROM sqlite_master) IN json_each('[1]')",
    );
    refusal(Sqlite, "SELECT 1 WHERE 1 IN pragma_table_info('users')");
}

#[test]
fn in_table_is_walked() {
    let found = read(Sqlite, "SELECT 1 WHERE x IN users");
    assert_eq!(
        found.tables,
        [TableRef {
            schema: String::new(),
            name: "users".into()
        }]
    );
    assert!(has(&found, "*"), "IN table reads every column");
    let found = read(Sqlite, "SELECT 1 WHERE x IN main.users");
    assert_eq!(
        found.tables,
        [TableRef {
            schema: "main".into(),
            name: "users".into()
        }]
    );
    // A CTE of the same name never hides a schema-qualified table.
    let found = read(
        Sqlite,
        "WITH users AS (SELECT 1) SELECT 1 WHERE x IN main.users",
    );
    assert_eq!(found.tables.len(), 1);
    // An unqualified name does refer to the CTE.
    assert!(
        read(Sqlite, "WITH users AS (SELECT 1) SELECT 1 WHERE x IN users")
            .tables
            .is_empty()
    );
    // Table functions go through the function check.
    let found = read(Sqlite, "SELECT 1 WHERE x IN json_each('[1]')");
    assert!(found.tables.is_empty());
    assert!(found.functions.contains(&"json_each".to_owned()));
    for sql in [
        "SELECT 1 WHERE x IN load_extension('x')",
        "SELECT 1 WHERE x IN pragma_table_info('t')",
        "SELECT 1 WHERE x IN sqlite_master",
        "SELECT 1 WHERE x IN main.sqlite_stat1",
        "SELECT 1 WHERE x IN (SELECT 1 FROM sqlite_stat1)",
    ] {
        refusal(Sqlite, sql);
    }
}

#[test]
fn row_id_aliases_are_reported_as_every_column() {
    for sql in [
        "SELECT rowid FROM t",
        "SELECT ROWID FROM t",
        "SELECT _rowid_ FROM t",
        "SELECT oid FROM t",
        "SELECT t.rowid FROM t",
        "SELECT 1 FROM t WHERE rowid = 3",
        "SELECT 1 FROM t ORDER BY oid",
    ] {
        let found = read(Sqlite, sql);
        assert!(has(&found, "*"), "{sql}");
    }
    assert!(!star(Sqlite, "SELECT id FROM t"));
    assert!(!star(Mysql, "SELECT rowid FROM t"));
    assert!(!star(Postgres, "SELECT rowid FROM t"));
}

#[test]
fn full_text_reads_count_as_every_column() {
    for sql in [
        "SELECT snippet(docs, 0, '<', '>', '...', 5) FROM docs WHERE docs MATCH 'x'",
        "SELECT highlight(docs, 0, '<', '>') FROM docs",
        "SELECT bm25(docs) FROM docs",
        "SELECT id FROM docs WHERE docs MATCH 'body:x'",
        "SELECT id FROM docs d WHERE d MATCH 'body:x'",
        "SELECT id FROM docs WHERE title MATCH 'body:x'",
        "SELECT id FROM docs WHERE match('body:x', title)",
        "SELECT id FROM docs WHERE \"MATCH\"('body:x', title)",
        "SELECT snippet(title, 1, '', '', '', 5) FROM docs",
        "SELECT highlight(title, 1, '', '') FROM docs",
        "SELECT bm25(title, 0.0, 10.0) FROM docs",
    ] {
        assert!(star(Sqlite, sql), "{sql}");
    }
    for sql in [
        "SELECT matchinfo(docs) FROM docs",
        "SELECT offsets(docs) FROM docs",
    ] {
        refusal(Sqlite, sql);
    }
    assert!(star(Sqlite, "SELECT id FROM docs WHERE docs = 'x'"));
    assert!(star(Sqlite, "SELECT id FROM docs d WHERE d = 'x'"));
    assert!(star(Sqlite, "SELECT id FROM docs ORDER BY rank"));
    assert!(star(Sqlite, "SELECT docs.docs FROM docs"));
    assert!(!star(Sqlite, "SELECT id FROM docs WHERE title = 'x'"));
}

#[test]
fn operators_that_call_functions_are_reported_and_checked() {
    let found = read(
        Sqlite,
        "SELECT 1 FROM t WHERE a GLOB 'x*' AND b LIKE 'y%' ESCAPE '!'",
    );
    assert!(found.functions.contains(&"glob".to_owned()));
    assert!(found.functions.contains(&"like".to_owned()));
    let found = read(Sqlite, "SELECT a -> '$.x', b ->> '$.y' FROM t");
    assert!(found.functions.contains(&"json_extract".to_owned()));
    for sql in [
        "SELECT 1 FROM t WHERE a REGEXP 'x'",
        "SELECT 1 FROM t WHERE a NOT REGEXP 'x'",
    ] {
        let error = refusal(Sqlite, sql);
        assert_eq!(error.code, ErrorCode::SqlFunctionNotApproved, "{sql}");
    }
    let found = read(
        Mysql,
        "SELECT 1 FROM t WHERE a REGEXP 'x' OR b RLIKE 'y' OR c LIKE 'z'",
    );
    for name in ["regexp", "rlike", "like"] {
        assert!(found.functions.contains(&name.to_owned()), "{name}");
    }
    let found = read(Mysql, "SELECT a->'$.x', b->>'$.y' FROM t");
    assert!(found.functions.contains(&"json_extract".to_owned()));
}

#[test]
fn many_ctes_are_not_quadratic() {
    let fastest = |dialect, count: usize| {
        let ctes: String = (0..count)
            .map(|i| format!("c{i} AS (SELECT {i}), "))
            .collect();
        let uses: Vec<_> = (0..count).map(|i| format!("c{i}")).collect();
        let uses = uses.join(", ");
        let sql = format!("WITH {ctes}last AS (SELECT 1) SELECT * FROM {uses}");
        let once = || {
            let started = Instant::now();
            assert!(read(dialect, &sql).tables.is_empty());
            started.elapsed()
        };
        (0..3).map(|_| once()).min().expect("three runs")
    };
    for dialect in ALL {
        // Each reference used to be compared with every name, which takes 25 times as long for
        // five times as many. The comparison holds on a slow machine too.
        let (few, many) = (fastest(dialect, 1_100), fastest(dialect, 5_500));
        assert!(many < few * 12, "{dialect:?}: {few:?}, then {many:?}");
    }
}

#[test]
fn mysql_match_against_columns_are_reported() {
    let found = read(
        Mysql,
        "SELECT 1 FROM t WHERE MATCH(ssn, t.bio) AGAINST ('x')",
    );
    assert!(has(&found, "ssn"));
    assert!(has(&found, "bio"));
}

#[test]
fn system_variables_and_identity_functions_are_refused() {
    for sql in [
        "SELECT @@datadir",
        "SELECT @@global.secure_file_priv",
        "SELECT @@session.sql_mode",
        "SELECT @@version",
        "SELECT 1 FROM t WHERE a = @@hostname",
    ] {
        assert_eq!(
            refusal(Mysql, sql).code,
            ErrorCode::PermissionDenied,
            "{sql}"
        );
    }
    read(Mysql, "SELECT @a, @b FROM t");
    for dialect in ALL {
        for sql in [
            "SELECT current_user",
            "SELECT session_user",
            "SELECT user()",
            "SELECT current_user()",
            "SELECT version()",
            "SELECT database()",
            "SELECT current_schema",
            "SELECT current_catalog",
        ] {
            // SQLite has no such calls, so a bare word there is only an unknown column.
            let bare = !sql.contains('(');
            let applies = match dialect {
                Sqlite => !bare,
                Mysql => !bare || sql.contains("current_user"),
                Postgres => true,
            };
            if !applies {
                continue;
            }
            if let Ok(found) = classify_read(dialect, sql) {
                panic!("{dialect:?} accepted {sql}: {found:?}");
            }
        }
    }
}

#[test]
fn bare_session_words_are_refused_on_postgres_unless_quoted() {
    for word in [
        "user",
        "current_user",
        "session_user",
        "current_role",
        "current_schema",
        "current_catalog",
        "USER",
    ] {
        assert_eq!(
            refusal(Postgres, &format!("SELECT {word}")).code,
            ErrorCode::SqlFunctionNotApproved,
            "{word}"
        );
    }
    assert!(has(
        &read(Postgres, "SELECT \"user\", t.user FROM t"),
        "user"
    ));
    assert!(has(&read(Mysql, "SELECT user FROM users"), "user"));
}

#[test]
fn order_by_using_is_refused() {
    for sql in [
        "SELECT a FROM t ORDER BY a USING <",
        "SELECT a FROM t ORDER BY a USING >",
        "SELECT a FROM t ORDER BY a USING OPERATOR(public.<)",
        "SELECT a FROM t ORDER BY a ASC, b USING <",
        "SELECT sum(a) OVER (ORDER BY b USING <) FROM t",
        "SELECT array_agg(a ORDER BY a USING <) FROM t",
    ] {
        refusal(Postgres, sql);
    }
    read(Postgres, "SELECT a FROM t ORDER BY a DESC NULLS LAST");
}

#[test]
fn functions_that_can_allocate_without_bound_are_not_approved() {
    for dialect in ALL {
        for sql in [
            "SELECT lpad('a', 1000000000, 'b')",
            "SELECT rpad('a', 1000000000, 'b')",
            "SELECT repeat('a', 1000000000)",
            "SELECT space(1000000000)",
            "SELECT zeroblob(1000000000)",
            "SELECT format('%1000000000s', 'a')",
            "SELECT printf('%1000000000d', 1)",
        ] {
            // MySQL's FORMAT only formats a number. SQLite's limits bound what these can build.
            if (dialect == Mysql && sql.starts_with("SELECT format("))
                || (dialect == Sqlite
                    && (sql.starts_with("SELECT format(") || sql.starts_with("SELECT printf(")))
            {
                continue;
            }
            let error = refusal(dialect, sql);
            assert_eq!(
                error.code,
                ErrorCode::SqlFunctionNotApproved,
                "{dialect:?} {sql}"
            );
        }
    }
    read(Sqlite, "SELECT printf('%.2f', 1.5), format('%d', 2)");
    // Merging two objects compares every key of one with every key of the other.
    for sql in [
        "SELECT json_patch('{}', '{}')",
        "SELECT jsonb_patch('{}', '{}')",
    ] {
        refusal(Sqlite, sql);
    }
    read(Mysql, "SELECT FORMAT(1234.5678, 2)");
}

#[test]
fn padding_is_approved_only_up_to_a_fixed_written_size() {
    for dialect in [Postgres, Mysql] {
        for name in ["lpad", "RPAD"] {
            read(dialect, &format!("SELECT {name}(code, 8, '0') FROM t"));
            read(dialect, &format!("SELECT {name}(code, 10000, '0') FROM t"));
            for size in [
                "10001",
                "99999999999999999999999",
                "1e9",
                "-1",
                "n",
                "4 * 4",
                "(SELECT 5)",
                "'5'",
                "NULL",
            ] {
                let sql = format!("SELECT {name}(code, {size}, '0') FROM t");
                let error = refusal(dialect, &sql);
                assert_eq!(error.code, ErrorCode::SqlFunctionNotApproved, "{sql}");
                assert!(error.message.contains("10000"), "{}", error.message);
            }
            refusal(dialect, &format!("SELECT {name}(code) FROM t"));
            refusal(dialect, &format!("SELECT {name}() FROM t"));
        }
    }
    read(Postgres, "SELECT lpad(code, 8) FROM t");
    refusal(Postgres, "SELECT lpad(length => 8, string => code) FROM t");
    // SQLite has neither function.
    refusal(Sqlite, "SELECT lpad(code, 8, '0') FROM t");
}

#[test]
fn postgres_format_is_approved_only_with_a_written_template_of_bounded_width() {
    for template in [
        "",
        "%s of %s",
        "100%% of %1$s",
        "%-20s|%10s",
        "Order 123456789: %s",
        "%2$-9000s",
    ] {
        read(
            Postgres,
            &format!("SELECT format('{template}', a, b) FROM t"),
        );
    }
    let many = "%9000s%9000s";
    for template in [
        "%1000000000s",
        "%-1000000000s",
        "%1$1000000000s",
        "%*s",
        "%1$*2$s",
        "%-*s",
        "%10001s",
        "%99999999999999999999999s",
        many,
    ] {
        let sql = format!("SELECT format('{template}', a, b) FROM t");
        assert_eq!(
            refusal(Postgres, &sql).code,
            ErrorCode::SqlFunctionNotApproved,
            "{sql}"
        );
    }
    // One long value must not be repeated without bound.
    read(
        Postgres,
        &format!("SELECT format('{}', a) FROM t", "%1$s".repeat(32)),
    );
    for template in ["%1$s", "%s", "%I", "%-5L"] {
        refusal(
            Postgres,
            &format!("SELECT format('{}', a) FROM t", template.repeat(33)),
        );
    }
    for sql in [
        "SELECT format(template, a) FROM t",
        "SELECT format('%' || n || 's', a) FROM t",
        "SELECT format(E'%s', a) FROM t",
        "SELECT format() FROM t",
        "SELECT format(formatstr => '%s') FROM t",
    ] {
        refusal(Postgres, sql);
    }
}

#[test]
fn attribute_style_function_calls_read_the_whole_row() {
    for sql in [
        "SELECT t.row_to_json FROM t",
        "SELECT u.to_jsonb FROM t u",
        "SELECT public.t.to_json FROM public.t",
        "SELECT t.to_jsonb FROM t",
        "SELECT (t).to_jsonb FROM t",
    ] {
        assert!(star(Postgres, sql), "{sql}");
    }
    assert!(!star(Postgres, "SELECT t.a, t.b FROM t"));
    assert!(!star(Postgres, "SELECT t.name FROM t"));
}

#[test]
fn pg_relations_are_refused_in_any_schema() {
    for sql in [
        "SELECT * FROM public.pg_stat_statements",
        "SELECT * FROM extensions.pg_stat_statements",
        "SELECT * FROM myschema.pg_stats",
        "SELECT * FROM \"public\".\"pg_stat_statements\"",
        "SELECT * FROM public.PG_STAT_STATEMENTS",
        "SELECT * FROM pg_stat_statements",
    ] {
        assert_eq!(
            refusal(Postgres, sql).code,
            ErrorCode::PermissionDenied,
            "{sql}"
        );
    }
    read(
        Postgres,
        "SELECT * FROM public.pgx_stats, public.pgbench_accounts, pgq",
    );
}

#[test]
fn a_carriage_return_ends_a_postgres_comment_so_it_is_refused() {
    for sql in [
        "SELECT 1 --\rU&\"d\\0061ta\" FROM t",
        "SELECT 1 --\r FROM secret_table",
        "SELECT 1 -- note\r; DROP TABLE t",
        "SELECT 1 FROM t -- a\rb",
    ] {
        refusal(Postgres, sql);
    }
    // Windows line ends are fine, and the other engines read to the line feed.
    read(Postgres, "SELECT 1 -- note\r\n, 2");
    read(Postgres, "SELECT 1 -- note\r");
    read(Sqlite, "SELECT 1 -- note\r, 2\n");
    read(Mysql, "SELECT 1 -- note\r, 2\n");
    // Block comments are not line comments.
    read(Postgres, "SELECT 1 /* a\rb */");
}
