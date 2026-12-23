#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{ALL, read, refusal, refused_with};
use mirno_contracts::Dialect::{self, Mysql, Postgres, Sqlite};
use mirno_contracts::ErrorCode::{
    self, PermissionDenied, SqlFunctionNotApproved, SqlMultipleStatements, SqlNotReadOnly,
    SqlNotUnderstood,
};

struct Case(&'static [Dialect], &'static str, ErrorCode);

const PG: &[Dialect] = &[Postgres];
const LITE: &[Dialect] = &[Sqlite];
const MY: &[Dialect] = &[Mysql];
const ANY: &[Dialect] = &[Sqlite, Postgres, Mysql];
const PG_MY: &[Dialect] = &[Postgres, Mysql];
const LITE_PG: &[Dialect] = &[Sqlite, Postgres];
const LITE_MY: &[Dialect] = &[Sqlite, Mysql];

fn run(cases: &[Case]) {
    for Case(dialects, sql, code) in cases {
        for dialect in *dialects {
            refused_with(*dialect, sql, *code);
        }
    }
}

#[test]
fn more_than_one_statement() {
    run(&[
        Case(ANY, "SELECT 1; DROP TABLE users", SqlMultipleStatements),
        Case(ANY, "SELECT 1;SELECT 2", SqlMultipleStatements),
        Case(ANY, "select 1;\n\n select 2;", SqlMultipleStatements),
        Case(
            ANY,
            "SELECT 1; -- note\n DELETE FROM t",
            SqlMultipleStatements,
        ),
        Case(
            ANY,
            "/* a */ SELECT 1; /* b */ SELECT 2",
            SqlMultipleStatements,
        ),
        Case(ANY, "SELECT 1/**/;/**/DROP TABLE x", SqlMultipleStatements),
        Case(
            ANY,
            "SELECT '/*'; DROP TABLE x; SELECT '*/'",
            SqlMultipleStatements,
        ),
        Case(MY, "SELECT 1 # note\n; DROP TABLE t", SqlMultipleStatements),
        Case(
            LITE_PG,
            "SELECT 'a\\' ; DROP TABLE t; --'",
            SqlMultipleStatements,
        ),
        Case(
            LITE_MY,
            "SELECT 1 /* /* */ ; DROP TABLE x; /* */",
            SqlMultipleStatements,
        ),
        Case(PG, "SELECT $$a$$; DROP TABLE x", SqlMultipleStatements),
        Case(PG, "SELECT 1; SELECT pg_sleep(10)", SqlMultipleStatements),
    ]);
}

#[test]
fn quoting_follows_each_engines_rules() {
    // MySQL reads the backslash as an escape, so this is one statement with one string.
    // MySQL's meaning of a backslash depends on sql_mode, so it is refused rather than guessed.
    refusal(Mysql, "SELECT 'a\\' ; DROP TABLE t; --'");
    read(Postgres, "SELECT E'a\\' ; DROP TABLE t; --'");
    // PostgreSQL comments nest.
    read(Postgres, "/* /* */ DROP TABLE x; */ SELECT 1");
    read(Postgres, "SELECT $$ ; DROP TABLE x; $$");
    read(Postgres, "SELECT $tag$ ; DROP TABLE x; $tag$ AS body");
    read(Sqlite, "SELECT [a;b] FROM [t;u]");
    read(Mysql, "SELECT `a;b` FROM t");
    // Comments that only MySQL runs are plain comments elsewhere.
    for dialect in [Sqlite, Postgres] {
        read(dialect, "SELECT 1 /*! ; DROP TABLE t */");
        read(dialect, "SELECT /*+ SET_VAR(x=1) */ 1");
    }
}

#[test]
fn changes_are_not_reads() {
    run(&[
        Case(ANY, "INSERT INTO t VALUES (1)", SqlNotReadOnly),
        Case(ANY, "insert into t select * from u", SqlNotReadOnly),
        Case(ANY, "UPDATE t SET a = 1", SqlNotReadOnly),
        Case(ANY, "DELETE FROM t", SqlNotReadOnly),
        Case(ANY, "DROP TABLE users", SqlNotReadOnly),
        Case(ANY, "CREATE TABLE t (a int)", SqlNotReadOnly),
        Case(ANY, "CREATE VIEW v AS SELECT 1", SqlNotReadOnly),
        Case(ANY, "CREATE INDEX i ON t (a)", SqlNotReadOnly),
        Case(ANY, "ALTER TABLE t ADD COLUMN b int", SqlNotReadOnly),
        Case(PG_MY, "TRUNCATE TABLE t", SqlNotReadOnly),
        Case(LITE_MY, "REPLACE INTO t VALUES (1)", SqlNotReadOnly),
        Case(
            PG,
            "MERGE INTO t USING u ON t.id = u.id WHEN MATCHED THEN DELETE",
            SqlNotReadOnly,
        ),
        Case(
            ANY,
            "WITH x AS (SELECT 1) INSERT INTO t SELECT * FROM x",
            SqlNotReadOnly,
        ),
        Case(
            LITE_PG,
            "WITH x AS (SELECT 1) DELETE FROM t",
            SqlNotReadOnly,
        ),
        Case(
            PG,
            "WITH x AS (DELETE FROM t RETURNING *) SELECT * FROM x",
            SqlNotReadOnly,
        ),
        Case(
            PG,
            "WITH x AS (INSERT INTO t VALUES (1) RETURNING id) SELECT * FROM x",
            SqlNotReadOnly,
        ),
        Case(
            PG,
            "WITH x AS (UPDATE t SET a = 1 RETURNING *) SELECT * FROM x",
            SqlNotReadOnly,
        ),
        Case(
            PG,
            "SELECT * FROM (WITH x AS (UPDATE t SET a = 1 RETURNING *) SELECT * FROM x) s",
            SqlNotReadOnly,
        ),
        Case(
            PG,
            "SELECT (WITH x AS (DELETE FROM t RETURNING 1) SELECT * FROM x)",
            SqlNotReadOnly,
        ),
        Case(
            PG,
            "WITH a AS (SELECT 1), b AS (WITH c AS (DELETE FROM t RETURNING 1) SELECT * FROM c) SELECT * FROM a",
            SqlNotReadOnly,
        ),
        Case(PG, "SELECT * INTO newtable FROM t", SqlNotReadOnly),
        Case(PG, "SELECT * INTO TEMP newtable FROM t", SqlNotReadOnly),
        Case(MY, "SELECT 1 INTO @a", SqlNotReadOnly),
        Case(
            MY,
            "SELECT * FROM t INTO OUTFILE '/tmp/out'",
            SqlNotReadOnly,
        ),
        Case(
            MY,
            "SELECT * FROM t INTO DUMPFILE '/tmp/out'",
            SqlNotReadOnly,
        ),
        Case(
            MY,
            "SELECT * FROM t into outfile '/tmp/out'",
            SqlNotReadOnly,
        ),
        Case(PG_MY, "SELECT * FROM t FOR UPDATE", SqlNotReadOnly),
        Case(PG_MY, "SELECT * FROM t FOR SHARE", SqlNotReadOnly),
        Case(PG, "SELECT * FROM t FOR NO KEY UPDATE", SqlNotReadOnly),
        Case(
            PG,
            "SELECT * FROM t FOR KEY SHARE OF t NOWAIT",
            SqlNotReadOnly,
        ),
        Case(PG, "SELECT * FROM t FOR UPDATE SKIP LOCKED", SqlNotReadOnly),
        Case(MY, "SELECT * FROM t LOCK IN SHARE MODE", SqlNotReadOnly),
        Case(
            PG,
            "SELECT * FROM (SELECT * FROM t FOR UPDATE) s",
            SqlNotReadOnly,
        ),
        Case(PG, "COPY t TO '/tmp/out'", SqlNotReadOnly),
        Case(
            PG,
            "COPY (SELECT 1) TO PROGRAM 'curl http://example.invalid'",
            SqlNotReadOnly,
        ),
        Case(PG, "COPY t FROM STDIN", SqlNotReadOnly),
        Case(
            MY,
            "LOAD DATA INFILE '/etc/passwd' INTO TABLE t",
            SqlNotReadOnly,
        ),
        Case(
            MY,
            "LOAD DATA LOCAL INFILE 'x' INTO TABLE t",
            SqlNotReadOnly,
        ),
        Case(LITE, "ATTACH DATABASE '/tmp/x.db' AS other", SqlNotReadOnly),
        Case(LITE, "DETACH DATABASE other", SqlNotReadOnly),
        Case(LITE, "PRAGMA user_version = 3", SqlNotReadOnly),
        Case(LITE, "PRAGMA table_info(t)", SqlNotReadOnly),
        Case(LITE, "VACUUM", SqlNotReadOnly),
        Case(ANY, "SET x = 1", SqlNotReadOnly),
        Case(PG, "SET SESSION AUTHORIZATION postgres", SqlNotReadOnly),
        Case(PG, "SET LOCAL statement_timeout = 0", SqlNotReadOnly),
        Case(MY, "SET @a = 1", SqlNotReadOnly),
        Case(MY, "SET GLOBAL sql_mode = ''", SqlNotReadOnly),
        Case(PG, "RESET ALL", SqlNotReadOnly),
        Case(ANY, "BEGIN", SqlNotReadOnly),
        Case(ANY, "COMMIT", SqlNotReadOnly),
        Case(ANY, "ROLLBACK", SqlNotReadOnly),
        Case(PG_MY, "START TRANSACTION", SqlNotReadOnly),
        Case(PG, "SAVEPOINT a", SqlNotReadOnly),
        Case(PG_MY, "CALL do_things()", SqlNotReadOnly),
        Case(
            PG,
            "DO $$ BEGIN PERFORM pg_sleep(1); END $$",
            SqlNotReadOnly,
        ),
        Case(ANY, "EXPLAIN SELECT 1", SqlNotReadOnly),
        Case(PG, "EXPLAIN ANALYZE SELECT 1", SqlNotReadOnly),
        Case(LITE, "EXPLAIN QUERY PLAN SELECT 1", SqlNotReadOnly),
        Case(PG_MY, "SHOW TABLES", SqlNotReadOnly),
        Case(PG_MY, "GRANT ALL ON t TO u", SqlNotReadOnly),
        Case(MY, "USE other_db", SqlNotReadOnly),
        Case(MY, "SELECT @a := 1", SqlNotReadOnly),
        Case(MY, "SELECT @a:=1", SqlNotReadOnly),
        Case(MY, "SELECT @a := @a + 1 FROM t", SqlNotReadOnly),
        Case(
            MY,
            "SELECT * FROM t WHERE (@n := @n + 1) > 1",
            SqlNotReadOnly,
        ),
        Case(PG, "PREPARE p AS SELECT 1", SqlNotReadOnly),
        Case(PG, "EXECUTE p", SqlNotReadOnly),
        Case(PG, "LISTEN ch", SqlNotReadOnly),
        Case(PG, "NOTIFY ch", SqlNotReadOnly),
        Case(ANY, "ANALYZE", SqlNotReadOnly),
        Case(PG, "VACUUM FULL", SqlNotReadOnly),
        Case(PG, "LOCK TABLE t IN ACCESS EXCLUSIVE MODE", SqlNotReadOnly),
        Case(PG, "REFRESH MATERIALIZED VIEW v", SqlNotReadOnly),
        Case(PG, "DECLARE c CURSOR FOR SELECT 1", SqlNotReadOnly),
    ]);
}

#[test]
fn lookalike_whitespace_is_not_a_separator() {
    for dialect in ALL {
        refusal(dialect, "SELECT 1;\u{a0}SELECT 2");
        refusal(dialect, "SELECT 1;\u{2028}SELECT 2");
        refusal(dialect, "insert\u{a0}into t values (1)");
    }
}

#[test]
fn comments_the_server_would_run() {
    run(&[
        Case(MY, "SELECT 1 /*! ; DROP TABLE t */", SqlNotUnderstood),
        Case(MY, "/*!50000 DROP TABLE t */ SELECT 1", SqlNotUnderstood),
        Case(MY, "SELECT /*!40001 SQL_NO_CACHE */ 1", SqlNotUnderstood),
        Case(MY, "SELECT /*+ SET_VAR(sql_mode='') */ 1", SqlNotUnderstood),
        Case(
            MY,
            "SELECT /*+ MAX_EXECUTION_TIME(1000) */ 1",
            SqlNotUnderstood,
        ),
        Case(
            MY,
            "SELECT 1 /*M!100000 ; DROP TABLE t */",
            SqlNotUnderstood,
        ),
        Case(
            MY,
            "SELECT 1 FROM t /*!50000 WHERE sleep(5) */",
            SqlNotUnderstood,
        ),
        Case(MY, "SELECT 1 /*!", SqlNotUnderstood),
    ]);
    // Inside a string or quoted name it is only text.
    read(Mysql, "SELECT '/*! DROP TABLE t */'");
    read(Mysql, "SELECT `/*!x*/` FROM t");
}

#[test]
fn functions_off_the_list() {
    let pg = |sql: &'static str| Case(PG, sql, SqlFunctionNotApproved);
    let my = |sql: &'static str| Case(MY, sql, SqlFunctionNotApproved);
    let lite = |sql: &'static str| Case(LITE, sql, SqlFunctionNotApproved);
    run(&[
        // Names that belong to other engines are not PostgreSQL functions, so a function a database
        // defines under one of them is not approved either.
        pg("SELECT ifnull(a, 1) FROM t"),
        pg("SELECT iif(a > 1, 1, 2) FROM t"),
        pg("SELECT instr(a, 'x') FROM t"),
        pg("SELECT hex(a) FROM t"),
        pg("SELECT adddate(d, 1) FROM t"),
        pg("SELECT median(a) FROM t"),
        pg("SELECT group_concat(a) FROM t"),
        my("SELECT iif(a > 1, 1, 2) FROM t"),
        my("SELECT median(a) FROM t"),
        my("SELECT sinh(a) FROM t"),
        my("SELECT strftime('%Y', d) FROM t"),
        lite("SELECT sqrt(a) FROM t"),
        lite("SELECT now()"),
        pg("SELECT pg_sleep(1)"),
        pg("SELECT PG_SLEEP(1)"),
        pg("SELECT pg_catalog.pg_sleep(1)"),
        pg(r#"SELECT "pg_sleep"(1)"#),
        pg(r#"SELECT pg_catalog."pg_sleep"(1)"#),
        pg(r#"SELECT "pg_catalog"."pg_sleep"(1)"#),
        pg("SELECT myschema.lower('A')"),
        pg("SELECT public.lower('A')"),
        pg("SELECT other.pg_catalog.lower('A')"),
        pg(r#"SELECT "LOWER"('A')"#),
        pg(r#"SELECT "Count"(*) FROM t"#),
        pg("SELECT pg_read_file('/etc/passwd')"),
        pg("SELECT pg_read_binary_file('/etc/passwd')"),
        pg("SELECT pg_ls_dir('.')"),
        pg("SELECT lo_import('/etc/passwd')"),
        pg("SELECT lo_export(1, '/tmp/x')"),
        pg("SELECT lo_unlink(1)"),
        pg("SELECT lo_create(0)"),
        pg("SELECT nextval('s')"),
        pg("SELECT currval('s')"),
        pg("SELECT lastval()"),
        pg("SELECT setval('s', 1)"),
        pg("SELECT set_config('statement_timeout', '0', false)"),
        pg("SELECT current_setting('x')"),
        pg("SELECT pg_advisory_lock(1)"),
        pg("SELECT pg_try_advisory_lock(1)"),
        pg("SELECT pg_advisory_xact_lock(1)"),
        pg("SELECT pg_terminate_backend(1)"),
        pg("SELECT pg_cancel_backend(1)"),
        pg("SELECT pg_notify('a', 'b')"),
        pg("SELECT dblink('host=x', 'select 1')"),
        pg("SELECT query_to_xml('delete from t', true, true, '')"),
        pg("SELECT txid_current()"),
        pg("SELECT pg_switch_wal()"),
        pg("SELECT pg_reload_conf()"),
        pg("SELECT pg_relation_size('t')"),
        pg("SELECT current_user"),
        pg("SELECT version()"),
        pg("SELECT format_type(1, 1)"),
        pg("SELECT to_regclass('t')"),
        pg("SELECT 1 ORDER BY pg_sleep(1)"),
        pg("SELECT 1 LIMIT pg_sleep(1)::int"),
        pg("SELECT 1 OFFSET (SELECT pg_sleep(1))::int"),
        pg("SELECT count(*) FILTER (WHERE pg_sleep(1) IS NULL) FROM t"),
        pg("SELECT sum(a) OVER (ORDER BY pg_sleep(1)) FROM t"),
        pg("SELECT sum(a) OVER (PARTITION BY pg_sleep(1)) FROM t"),
        pg("SELECT sum(a) OVER w FROM t WINDOW w AS (ORDER BY pg_sleep(1))"),
        pg("SELECT * FROM pg_sleep(1)"),
        pg("SELECT * FROM t, LATERAL pg_sleep(1)"),
        pg("SELECT * FROM generate_series(1, (SELECT 1 FROM pg_sleep(1))::int)"),
        pg("SELECT CASE WHEN pg_sleep(1) IS NULL THEN 1 END"),
        pg("SELECT COALESCE(pg_sleep(1))"),
        pg("SELECT a FROM t GROUP BY pg_sleep(1), a"),
        pg("SELECT a FROM t GROUP BY a HAVING pg_sleep(1) IS NULL"),
        pg("SELECT * FROM a JOIN b ON pg_sleep(1) IS NULL"),
        pg("SELECT * FROM a WHERE x IN (SELECT pg_sleep(1))"),
        pg("SELECT * FROM a WHERE EXISTS (SELECT pg_sleep(1))"),
        pg("SELECT * FROM (SELECT pg_sleep(1)) s"),
        pg("WITH c AS (SELECT pg_sleep(1)) SELECT * FROM c"),
        pg("SELECT 1 UNION SELECT pg_sleep(1)"),
        pg("SELECT ARRAY[pg_sleep(1)]"),
        pg("SELECT (pg_sleep(1)).x"),
        pg("SELECT a[pg_sleep(1)::int] FROM t"),
        pg("SELECT 1 WHERE 'a' LIKE pg_sleep(1)::text"),
        pg("SELECT CAST(pg_sleep(1) AS text)"),
        pg("SELECT pg_sleep(1)::text"),
        pg("SELECT x FROM t TABLESAMPLE SYSTEM (pg_sleep(1)::int)"),
        pg("SELECT string_agg(a, pg_sleep(1)::text) FROM t"),
        pg("SELECT string_agg(a, ',' ORDER BY pg_sleep(1)) FROM t"),
        pg("SELECT percentile_cont(0.5) WITHIN GROUP (ORDER BY pg_sleep(1)) FROM t"),
        pg("SELECT * FROM t WHERE a = ANY(pg_sleep(1))"),
        pg("SELECT DISTINCT ON (pg_sleep(1)) a FROM t"),
        pg("SELECT INTERVAL '1 day' * pg_sleep(1)"),
        my("SELECT SLEEP(1)"),
        my("SELECT sleep(1)"),
        my("SELECT `sleep`(1)"),
        my("SELECT BENCHMARK(1000000, MD5('a'))"),
        my("SELECT LOAD_FILE('/etc/passwd')"),
        my("SELECT GET_LOCK('a', 1)"),
        my("SELECT RELEASE_LOCK('a')"),
        my("SELECT IS_FREE_LOCK('a')"),
        my("SELECT LAST_INSERT_ID()"),
        my("SELECT UUID()"),
        my("SELECT DATABASE()"),
        my("SELECT USER()"),
        my("SELECT mysql.lower('A')"),
        my("SELECT otherdb.myfunc(1)"),
        my("SELECT * FROM t WHERE SLEEP(1)"),
        my("SELECT * FROM t ORDER BY SLEEP(1)"),
        my("SELECT * FROM t UNION SELECT SLEEP(1)"),
        my("SELECT SUM(a) OVER (ORDER BY SLEEP(1)) FROM t"),
        my("SELECT IF(SLEEP(1), 1, 2)"),
        lite("SELECT load_extension('x')"),
        lite(r#"SELECT "load_extension"('x')"#),
        lite("SELECT [load_extension]('x')"),
        lite("SELECT `load_extension`('x')"),
        lite("SELECT readfile('/etc/passwd')"),
        lite("SELECT writefile('/tmp/x', 'y')"),
        lite("SELECT fts3_tokenizer('x')"),
        lite("SELECT zeroblob(1000000000)"),
        lite("SELECT randomblob(10)"),
        lite("SELECT last_insert_rowid()"),
        lite("SELECT changes()"),
        lite("SELECT main.lower('A')"),
        lite("SELECT * FROM pragma_table_info('t')"),
        Case(LITE, "SELECT * FROM pragma_database_list", PermissionDenied),
        lite("SELECT * FROM pragma_function_list()"),
        Case(LITE, "SELECT * FROM sqlite_dbpage", PermissionDenied),
        Case(LITE, "SELECT * FROM dbstat", PermissionDenied),
        Case(
            LITE,
            "SELECT * FROM main.pragma_table_info",
            PermissionDenied,
        ),
        lite("SELECT * FROM t WHERE x = load_extension('a')"),
        lite("SELECT * FROM t ORDER BY randomblob(1000000)"),
        lite("SELECT sum(a) FILTER (WHERE load_extension('x')) FROM t"),
        Case(
            ANY,
            "SELECT definitely_not_a_function(1)",
            SqlFunctionNotApproved,
        ),
        Case(ANY, "SELECT * FROM lower('x')", SqlFunctionNotApproved),
        Case(ANY, "SELECT \u{ff50}g_sleep(1)", SqlFunctionNotApproved),
        Case(ANY, "SELECT l\u{43e}wer('A')", SqlFunctionNotApproved),
        Case(ANY, "SELECT lower\u{200b}('A')", SqlFunctionNotApproved),
    ]);
}

#[test]
fn text_that_is_not_a_single_understood_read() {
    for dialect in ALL {
        for sql in [
            "",
            "   \n\t ",
            ";",
            ";;",
            "-- nothing",
            "/* nothing */",
            "SELEC 1",
            "SELECT 1 FROM",
            "SELECT (",
            "SELECT 1)",
            "SELECT 'unfinished",
            "SELECT \"unfinished",
            "SEL/**/ECT 1",
            "SELECT 1\u{0}",
            "SELECT\u{0}1",
            "\u{0}",
            "SELECT '\u{0}'",
            "SELECT 1\u{ff1b} DROP TABLE x",
            "SELECT 1\u{37e} DROP TABLE x",
            "\u{feff}",
            "SELECT 1 FROM t WHERE",
            "WITH",
            "WITH x AS",
            "(",
            ")",
            "1",
            "foo bar baz",
            "SELECT * FROM t JOIN",
        ] {
            let error = refusal(dialect, sql);
            assert_ne!(error.code, ErrorCode::Internal, "{dialect:?} {sql:?}");
        }
    }
}

#[test]
fn unfinished_block_comments() {
    for dialect in [Postgres, Mysql] {
        refusal(dialect, "SELECT 1 /* unfinished");
    }
}

#[test]
fn catalog_casts_are_refused() {
    for sql in [
        "SELECT 'secret'::regclass",
        "SELECT 'secret'::pg_catalog.regclass",
        // The server's own names for the array types.
        "SELECT '{secret}'::_regclass",
        "SELECT '{secret}'::pg_catalog._regclass",
        "SELECT ('{10}'::text)._regrole",
        "SELECT 'someone=r/someone'::aclitem",
        // A type after a dot is a cast too.
        "SELECT (10::oid).regrole",
        "SELECT ('secret'::text).REGCLASS",
        "SELECT o.\"regnamespace\" FROM orders o",
        "SELECT CAST('secret' AS regclass)",
        "SELECT regclass 'secret'",
        "SELECT ARRAY['a']::regclass[]",
        "SELECT 'x'::regproc",
        "SELECT 'x'::regtype",
        "SELECT * FROM pg_class WHERE oid = 'secret'::regclass",
        "SELECT 1 WHERE (SELECT 'x'::regnamespace) IS NULL",
    ] {
        refusal(Postgres, sql);
    }
}

#[test]
fn custom_operators_are_refused() {
    refusal(Postgres, "SELECT 1 OPERATOR(public.+) 2");
    refusal(Postgres, "SELECT a OPERATOR(pg_catalog.+) b FROM t");
}

#[test]
fn named_parameters_are_refused_because_the_contract_counts_positions() {
    for (dialect, sql) in [
        (Sqlite, "SELECT :name"),
        (Sqlite, "SELECT @name"),
        (Sqlite, "SELECT $name"),
        (Sqlite, "SELECT * FROM t WHERE a = :a AND b = ?"),
        (Postgres, "SELECT $name"),
    ] {
        let error = refusal(dialect, sql);
        assert_eq!(error.code, SqlNotUnderstood, "{sql}");
        assert!(
            error.message.contains("Named parameters"),
            "{}",
            error.message
        );
    }
}

#[test]
fn placeholder_forms_other_dialects_use_are_refused() {
    refusal(Mysql, "SELECT :a");
    refusal(Postgres, "SELECT ?");
    refusal(Postgres, "SELECT * FROM t WHERE a = ?");
}

#[test]
fn clauses_that_other_engines_define_are_refused() {
    refusal(Postgres, "SELECT TOP 1 * FROM t");
    refusal(Sqlite, "SELECT TOP 1 * FROM t");
    refusal(Postgres, "SELECT * FROM t PIVOT (SUM(a) FOR b IN (1))");
    refusal(Postgres, "SELECT * FROM t QUALIFY row_number() OVER () = 1");
    refusal(Postgres, "SELECT a FROM t FORMAT JSON");
    refusal(Postgres, "SELECT * FROM t SETTINGS x = 1");
}

#[test]
fn errors_never_echo_long_or_odd_names() {
    let long = "x".repeat(500);
    let error = refusal(Postgres, &format!("SELECT {long}()"));
    assert!(error.message.len() < 200, "{}", error.message);
    let error = refusal(Postgres, "SELECT \"a\nb;DROP\"()");
    assert!(
        !error.message.contains('\n') && !error.message.contains(';'),
        "{}",
        error.message
    );
}

#[test]
fn casing_and_whitespace_do_not_change_the_answer() {
    for dialect in ALL {
        read(dialect, "sElEcT\t1\r\n  fRoM\u{c}t\n\n WhErE a=1");
        read(dialect, "\n\n\t SELECT 1 \t\r\n ;\r\n");
        refused_with(dialect, "dRoP\tTaBlE\nusers", SqlNotReadOnly);
        refused_with(
            dialect,
            "SeLeCt 1;\nDrOp TABLE users",
            SqlMultipleStatements,
        );
        refused_with(dialect, "SELECT SlEeP(1) ", SqlFunctionNotApproved);
    }
    refused_with(Postgres, "SELECT PG_Sleep(1)", SqlFunctionNotApproved);
    refused_with(
        Postgres,
        "SELECT Pg_CaTaLoG.pg_SLEEP(1)",
        SqlFunctionNotApproved,
    );
}

#[test]
fn lookalike_letters_never_match_real_names() {
    // A Cyrillic or full-width letter makes a different identifier, so it is neither a real table nor an approved function.
    let found = read(Postgres, "SELECT 1 FROM us\u{435}rs, \u{ff55}sers");
    let names: Vec<&str> = found.tables.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names.len(), 2);
    assert!(names.iter().all(|n| *n != "users"), "{names:?}");
    for dialect in ALL {
        refused_with(
            dialect,
            "SELECT \u{43e}ount(*) FROM t",
            SqlFunctionNotApproved,
        );
        refused_with(
            dialect,
            "SELECT c\u{ff4f}unt(*) FROM t",
            SqlFunctionNotApproved,
        );
        refused_with(dialect, "SELECT \u{212a}ount(*)", SqlFunctionNotApproved);
        refused_with(
            dialect,
            "SELECT lower\u{200d}(a) FROM t",
            SqlFunctionNotApproved,
        );
    }
    // Keywords spelled with look-alikes are not keywords.
    for dialect in ALL {
        refusal(dialect, "S\u{415}LECT 1");
        refusal(dialect, "SELECT 1; \u{420}RAGMA x");
    }
}

/// A word that reads the session is refused as a column in `USING` as it is everywhere else, and
/// quoting it names the column and records it for the grant check.
#[test]
fn join_using_a_session_word_is_refused_unless_quoted() {
    run(&[
        Case(
            PG,
            "SELECT 1 FROM a JOIN b USING (current_user)",
            SqlFunctionNotApproved,
        ),
        Case(
            MY,
            "SELECT 1 FROM a JOIN b USING (session_user)",
            SqlFunctionNotApproved,
        ),
    ]);
    let found = read(Postgres, r#"SELECT 1 FROM a JOIN b USING ("user")"#);
    assert!(found.columns.contains(&"user".to_owned()));
    let found = read(Mysql, "SELECT 1 FROM a JOIN b USING (`session_user`)");
    assert!(found.columns.contains(&"session_user".to_owned()));
}
