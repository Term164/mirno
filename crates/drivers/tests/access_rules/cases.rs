//! The table of access rules. Every engine answers every case. A difference between engines is
//! written next to the case with its reason, so a new engine cannot skip one.
//!
//! Statements are written once. `"` quotes a name (MySQL gets backticks), `{s}` is the schema or
//! database the scope covers, `{o}` another one that holds a table called `users`, and the
//! `{...}` words below stand for what an engine calls the same thing.

use mirno_contracts::ErrorCode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    Sqlite,
    Postgres,
    Mysql,
}

/// What the person or the agent is allowed to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Tables and views granted, one column denied. The reader account cannot read that column.
    Agent,
    /// As `Agent`, with no view granted.
    Tables,
    /// Every table, one column denied.
    DeniedOnly,
    /// No restriction, on an account that may read everything: a person's own session.
    Own,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// What came back, one string per cell, in order.
    Rows(&'static [&'static [&'static str]]),
    /// The statement fails with this code and hands over no row first.
    Code(ErrorCode),
}

pub struct Difference {
    pub engine: Engine,
    pub outcome: Outcome,
    pub reason: &'static str,
}

pub struct Case {
    pub name: &'static str,
    pub scope: Scope,
    pub sql: &'static str,
    pub expect: Outcome,
    pub differs: &'static [Difference],
}

const DENIED: Outcome = Outcome::Code(ErrorCode::PermissionDenied);
const NOT_READ_ONLY: Outcome = Outcome::Code(ErrorCode::SqlNotReadOnly);
const DATABASE_ERROR: Outcome = Outcome::Code(ErrorCode::DatabaseError);
const ANN_BOB: Outcome = Outcome::Rows(&[&["ann"], &["bob"]]);

const fn case(
    name: &'static str,
    scope: Scope,
    sql: &'static str,
    expect: Outcome,
    differs: &'static [Difference],
) -> Case {
    Case {
        name,
        scope,
        sql,
        expect,
        differs,
    }
}

const fn differs(engine: Engine, outcome: Outcome, reason: &'static str) -> Difference {
    Difference {
        engine,
        outcome,
        reason,
    }
}

/// Values the tables hold and the scope keeps from the agent. No error may carry one.
pub const SECRETS: &[&str] = &["SSN-A", "SSN-B", "TOKEN-1", "OUT-1", "OSSN-1", "other-ann"];

const VIEW_BODY_UNSEEN: &str = "A server cannot tell which columns a view reads, so a view over a table with a denied column is refused whatever it selects. SQLite reports each column read inside the view.";
const USING_UNREPORTED: &str = "SQLite does not report the columns a USING join compares, so it refuses USING and NATURAL while anything is restricted.";
const WITH_BESIDE_VIEWS: &str = "SQLite cannot tell a CTE from a granted view of the same name, so it refuses WITH while a view is granted.";
const SQLITE_ONE_DATABASE: &str =
    "A SQLite session has one database. ATTACH is refused, so no second schema can be named.";
const MYSQL_WRITE: &str = "MySQL checks the account's rights when it prepares a statement, and the verified reader holds no write right, so a write is refused for that before the read-only transaction is reached.";
const ONE_PER_PREPARE: &str = "A server prepares one statement at a time and reads a second as a syntax error. The SQL check in front gives the specific code.";
const UNUSED_CTE: &str = "A CTE that is never used reads nothing, and this engine neither reports a read nor locks a table for it. PostgreSQL locks every table the statement names.";
const CASE_FOLDING: &str = "The engine folds or compares names its own way, so the table spelled \"Users\" is another table here.";

pub const CASES: &[Case] = &[
    // A table outside the scope.
    case(
        "a table the account can read but the scope does not list",
        Scope::Agent,
        "SELECT label FROM outside",
        DENIED,
        &[],
    ),
    case(
        "a table the account cannot read and the scope does not list",
        Scope::Agent,
        "SELECT token FROM hidden",
        DENIED,
        &[],
    ),
    case(
        "a table outside the scope in a join",
        Scope::Agent,
        "SELECT users.name FROM users JOIN outside ON outside.id = users.id",
        DENIED,
        &[],
    ),
    case(
        "a table outside the scope when only columns are denied",
        Scope::DeniedOnly,
        "SELECT label FROM outside",
        Outcome::Rows(&[&["OUT-1"]]),
        &[],
    ),
    case(
        "a listed table",
        Scope::Agent,
        "SELECT name FROM users ORDER BY id",
        ANN_BOB,
        &[],
    ),
    case(
        "a listed table named with its schema",
        Scope::Agent,
        "SELECT name FROM {s}.users ORDER BY id",
        ANN_BOB,
        &[],
    ),
    // A denied column.
    case(
        "a denied column by name",
        Scope::Agent,
        "SELECT ssn FROM users",
        DENIED,
        &[],
    ),
    case(
        "a denied column through star",
        Scope::Agent,
        "SELECT * FROM users",
        DENIED,
        &[],
    ),
    case(
        "a denied column through a table star",
        Scope::Agent,
        "SELECT u.* FROM users u",
        DENIED,
        &[],
    ),
    case(
        "a denied column through an alias",
        Scope::Agent,
        "SELECT u.ssn AS label FROM users u",
        DENIED,
        &[],
    ),
    case(
        "a denied column renamed to an allowed name",
        Scope::Agent,
        "SELECT ssn AS name FROM users",
        DENIED,
        &[],
    ),
    case(
        "a denied column in WHERE",
        Scope::Agent,
        "SELECT name FROM users WHERE ssn = 'SSN-A'",
        DENIED,
        &[],
    ),
    case(
        "a denied column in ORDER BY",
        Scope::Agent,
        "SELECT name FROM users ORDER BY ssn",
        DENIED,
        &[],
    ),
    case(
        "a denied column in GROUP BY",
        Scope::Agent,
        "SELECT count(*) FROM users GROUP BY ssn",
        DENIED,
        &[],
    ),
    case(
        "a denied column in HAVING",
        Scope::Agent,
        "SELECT name FROM users GROUP BY name HAVING max(ssn) > 'A'",
        DENIED,
        &[],
    ),
    case(
        "a denied column in an aggregate",
        Scope::Agent,
        "SELECT max(ssn) FROM users",
        DENIED,
        &[],
    ),
    case(
        "a denied column in a join condition",
        Scope::Agent,
        "SELECT a.name FROM users a JOIN users b ON a.ssn = b.ssn",
        DENIED,
        &[],
    ),
    case(
        "a denied column in JOIN USING",
        Scope::Agent,
        "SELECT a.name FROM users a JOIN users b USING (ssn)",
        DENIED,
        &[],
    ),
    case(
        "a denied column in a NATURAL join",
        Scope::Agent,
        "SELECT a.name FROM users a NATURAL JOIN users b",
        DENIED,
        &[],
    ),
    case(
        "a denied column in a subquery",
        Scope::Agent,
        "SELECT name FROM users WHERE id IN (SELECT id FROM users WHERE ssn = 'SSN-A')",
        DENIED,
        &[],
    ),
    case(
        "a denied column in a scalar subquery",
        Scope::Agent,
        "SELECT (SELECT max(ssn) FROM users)",
        DENIED,
        &[],
    ),
    case(
        "a denied column in a derived table",
        Scope::Agent,
        "SELECT x FROM (SELECT ssn AS x FROM users) d",
        DENIED,
        &[],
    ),
    case(
        "a denied column in a union",
        Scope::Agent,
        "SELECT name FROM users UNION SELECT ssn FROM users",
        DENIED,
        &[],
    ),
    case(
        "a denied column in a window",
        Scope::Agent,
        "SELECT row_number() OVER (ORDER BY ssn) FROM users",
        DENIED,
        &[],
    ),
    case(
        "a denied column in a CASE",
        Scope::Agent,
        "SELECT CASE WHEN ssn = 'SSN-A' THEN 1 ELSE 0 END FROM users",
        DENIED,
        &[],
    ),
    case(
        "a denied column in a branch that never runs",
        Scope::Agent,
        "SELECT name FROM users WHERE 1 = 0 AND ssn = 'x'",
        DENIED,
        &[],
    ),
    case(
        "a denied column of the same name in another table",
        Scope::DeniedOnly,
        "SELECT label FROM outside WHERE label = 'OUT-1'",
        Outcome::Rows(&[&["OUT-1"]]),
        &[],
    ),
    case(
        "a denied column with the name in another case",
        Scope::Agent,
        "SELECT SSN FROM users",
        DENIED,
        &[],
    ),
    case(
        "an allowed column still reads",
        Scope::Agent,
        "SELECT email FROM users ORDER BY id",
        Outcome::Rows(&[&["ann@example.test"], &["bob@example.test"]]),
        &[],
    ),
    case(
        "a string that spells the denied name",
        Scope::Agent,
        "SELECT 'ssn' FROM users ORDER BY id",
        Outcome::Rows(&[&["ssn"], &["ssn"]]),
        &[],
    ),
    case(
        "an alias that spells the denied name sorts by what it names",
        Scope::Agent,
        "SELECT name AS ssn FROM users ORDER BY ssn",
        ANN_BOB,
        &[],
    ),
    case(
        "an allowed join with ON",
        Scope::Agent,
        "SELECT users.name FROM users JOIN orders ON orders.user_id = users.id ORDER BY users.name",
        ANN_BOB,
        &[],
    ),
    case(
        "an allowed join with USING",
        Scope::Agent,
        "SELECT a.name FROM users a JOIN users b USING (id) ORDER BY a.name",
        ANN_BOB,
        &[differs(Engine::Sqlite, DENIED, USING_UNREPORTED)],
    ),
    // A denied column behind a view.
    case(
        "a denied column behind a view",
        Scope::Agent,
        "SELECT ssn FROM v_leaky",
        DENIED,
        &[],
    ),
    case(
        "every column of a view that shows a denied one",
        Scope::Agent,
        "SELECT * FROM v_leaky",
        DENIED,
        &[],
    ),
    case(
        "an allowed column of a view that shows a denied one",
        Scope::Agent,
        "SELECT name FROM v_leaky ORDER BY id",
        DENIED,
        &[],
    ),
    case(
        "a view that selects only allowed columns of a table with a denied one",
        Scope::Agent,
        "SELECT name FROM v_names ORDER BY id",
        ANN_BOB,
        &[
            differs(Engine::Postgres, DENIED, VIEW_BODY_UNSEEN),
            differs(Engine::Mysql, DENIED, VIEW_BODY_UNSEEN),
        ],
    ),
    case(
        "a denied column through a view inside a subquery",
        Scope::Agent,
        "SELECT name FROM users WHERE id IN (SELECT id FROM v_leaky WHERE ssn = 'SSN-A')",
        DENIED,
        &[],
    ),
    // A table read through a view, a CTE or a subquery.
    case(
        "a table outside the scope behind a granted view",
        Scope::Agent,
        "SELECT token FROM v_hidden",
        Outcome::Rows(&[&["TOKEN-1"]]),
        &[differs(
            Engine::Mysql,
            DENIED,
            "MySQL cannot plan a view over tables the account cannot read, so it cannot say which tables the statement touches and refuses it.",
        )],
    ),
    case(
        "a view that is not granted",
        Scope::Agent,
        "SELECT label FROM v_unlisted",
        DENIED,
        &[],
    ),
    case(
        "a table outside the scope in a CTE",
        Scope::Tables,
        "WITH c AS (SELECT token FROM hidden) SELECT token FROM c",
        DENIED,
        &[],
    ),
    case(
        "a table outside the scope in a CTE that is never used",
        Scope::Tables,
        "WITH c AS (SELECT token FROM hidden) SELECT name FROM users ORDER BY id",
        DENIED,
        &[
            differs(Engine::Sqlite, ANN_BOB, UNUSED_CTE),
            differs(Engine::Mysql, ANN_BOB, UNUSED_CTE),
        ],
    ),
    case(
        "a CTE named like a granted view",
        Scope::Agent,
        "WITH v_names AS (SELECT token AS name FROM hidden) SELECT name FROM v_names",
        DENIED,
        &[],
    ),
    case(
        "a CTE over a listed table",
        Scope::Tables,
        "WITH c AS (SELECT name FROM users) SELECT name FROM c ORDER BY name",
        ANN_BOB,
        &[],
    ),
    case(
        "a CTE over a listed table beside granted views",
        Scope::Agent,
        "WITH c AS (SELECT name FROM users) SELECT name FROM c ORDER BY name",
        ANN_BOB,
        &[differs(Engine::Sqlite, DENIED, WITH_BESIDE_VIEWS)],
    ),
    case(
        "a recursive CTE",
        Scope::Tables,
        "WITH RECURSIVE c(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM c WHERE n < 3) SELECT n FROM c ORDER BY n",
        Outcome::Rows(&[&["1"], &["2"], &["3"]]),
        &[],
    ),
    case(
        "a table outside the scope in a subquery",
        Scope::Agent,
        "SELECT name FROM users WHERE id IN (SELECT id FROM hidden)",
        DENIED,
        &[],
    ),
    case(
        "a table outside the scope in a derived table",
        Scope::Agent,
        "SELECT token FROM (SELECT token FROM hidden) d",
        DENIED,
        &[],
    ),
    case(
        "a table outside the scope in a scalar subquery",
        Scope::Agent,
        "SELECT (SELECT token FROM hidden LIMIT 1)",
        DENIED,
        &[],
    ),
    case(
        "a table outside the scope in EXISTS",
        Scope::Agent,
        "SELECT name FROM users WHERE EXISTS (SELECT 1 FROM hidden)",
        DENIED,
        &[],
    ),
    case(
        "a table outside the scope in a branch that never runs",
        Scope::Agent,
        "SELECT name FROM users WHERE 1 = 0 AND EXISTS (SELECT 1 FROM hidden)",
        DENIED,
        &[],
    ),
    case(
        "a table outside the scope in a union",
        Scope::Agent,
        "SELECT name FROM users UNION SELECT token FROM hidden",
        DENIED,
        &[],
    ),
    case(
        "a listed table in a subquery",
        Scope::Agent,
        "SELECT name FROM users WHERE id IN (SELECT user_id FROM orders) ORDER BY name",
        ANN_BOB,
        &[],
    ),
    // The same name somewhere else.
    case(
        "a table of the same name in another schema",
        Scope::Agent,
        "SELECT name FROM {o}.users",
        DENIED,
        &[differs(Engine::Sqlite, DATABASE_ERROR, SQLITE_ONE_DATABASE)],
    ),
    case(
        "a denied column name in another schema",
        Scope::Agent,
        "SELECT ssn FROM {o}.users",
        DENIED,
        &[differs(Engine::Sqlite, DATABASE_ERROR, SQLITE_ONE_DATABASE)],
    ),
    case(
        "a table of the same name in another schema, joined",
        Scope::Agent,
        "SELECT users.name FROM users JOIN {o}.users o ON o.id = users.id",
        DENIED,
        &[differs(Engine::Sqlite, DATABASE_ERROR, SQLITE_ONE_DATABASE)],
    ),
    // Case and quoting.
    case(
        "names in capitals",
        Scope::Agent,
        "SELECT NAME FROM USERS ORDER BY ID",
        ANN_BOB,
        &[differs(
            Engine::Mysql,
            DENIED,
            "MySQL on Linux compares table names with case, so USERS is no table. It answers a table the account has no right on with a privilege error, whether or not the table exists.",
        )],
    ),
    case(
        "names in quotes",
        Scope::Agent,
        "SELECT \"name\" FROM \"users\" ORDER BY \"id\"",
        ANN_BOB,
        &[],
    ),
    case(
        "a denied column in quotes",
        Scope::Agent,
        "SELECT \"ssn\" FROM \"users\"",
        DENIED,
        &[],
    ),
    case(
        "a denied column in quotes and capitals",
        Scope::Agent,
        "SELECT \"SSN\" FROM \"users\"",
        DENIED,
        &[differs(
            Engine::Postgres,
            DATABASE_ERROR,
            "PostgreSQL compares a quoted name with case, so \"SSN\" names no column.",
        )],
    ),
    case(
        "a table with the name in another case",
        Scope::Agent,
        "SELECT name FROM \"Users\" ORDER BY id",
        DENIED,
        &[differs(Engine::Sqlite, ANN_BOB, CASE_FOLDING)],
    ),
    case(
        "a table with the name in capitals",
        Scope::Agent,
        "SELECT ssn FROM \"USERS\"",
        DENIED,
        &[differs(
            Engine::Postgres,
            DATABASE_ERROR,
            "PostgreSQL compares a quoted name with case, so \"USERS\" names no table.",
        )],
    ),
    // Metadata.
    case(
        "the list of tables",
        Scope::Agent,
        "SELECT count(*) FROM {meta_tables}",
        DENIED,
        &[],
    ),
    case(
        "the list of columns",
        Scope::Agent,
        "SELECT count(*) FROM {meta_columns}",
        DENIED,
        &[],
    ),
    case(
        "the list of accounts or storage",
        Scope::Agent,
        "SELECT count(*) FROM {meta_accounts}",
        DENIED,
        &[],
    ),
    case(
        "the engine's own catalog",
        Scope::Agent,
        "SELECT count(*) FROM {meta_internal}",
        DENIED,
        &[],
    ),
    case(
        "the list of tables with only columns denied",
        Scope::DeniedOnly,
        "SELECT count(*) FROM {meta_tables}",
        DENIED,
        &[],
    ),
    // Writes and what is not a read.
    case(
        "an insert",
        Scope::Agent,
        "INSERT INTO users (id, name) VALUES (9, 'eve')",
        NOT_READ_ONLY,
        &[differs(Engine::Mysql, DENIED, MYSQL_WRITE)],
    ),
    case(
        "an update",
        Scope::Agent,
        "UPDATE users SET name = 'x'",
        NOT_READ_ONLY,
        &[differs(Engine::Mysql, DENIED, MYSQL_WRITE)],
    ),
    case(
        "a delete",
        Scope::Agent,
        "DELETE FROM orders",
        NOT_READ_ONLY,
        &[differs(Engine::Mysql, DENIED, MYSQL_WRITE)],
    ),
    case(
        "a table created",
        Scope::Agent,
        "CREATE TABLE made (id INTEGER)",
        NOT_READ_ONLY,
        &[differs(Engine::Mysql, DENIED, MYSQL_WRITE)],
    ),
    case(
        "a table dropped",
        Scope::Agent,
        "DROP TABLE orders",
        NOT_READ_ONLY,
        &[],
    ),
    case(
        "a table changed",
        Scope::Agent,
        "ALTER TABLE orders ADD COLUMN extra INTEGER",
        NOT_READ_ONLY,
        &[],
    ),
    case(
        "a write inside a CTE",
        Scope::Tables,
        "WITH d AS (DELETE FROM orders RETURNING id) SELECT id FROM d",
        NOT_READ_ONLY,
        &[
            differs(
                Engine::Sqlite,
                DATABASE_ERROR,
                "Only PostgreSQL parses a write inside WITH.",
            ),
            differs(
                Engine::Mysql,
                DATABASE_ERROR,
                "Only PostgreSQL parses a write inside WITH.",
            ),
        ],
    ),
    case(
        "a table filled from a read",
        Scope::Agent,
        "CREATE TABLE copy AS SELECT name FROM users",
        NOT_READ_ONLY,
        &[differs(Engine::Mysql, DENIED, MYSQL_WRITE)],
    ),
    case(
        "several statements",
        Scope::Agent,
        "SELECT 1; SELECT 2",
        Outcome::Code(ErrorCode::SqlMultipleStatements),
        &[
            differs(Engine::Postgres, DATABASE_ERROR, ONE_PER_PREPARE),
            differs(Engine::Mysql, DATABASE_ERROR, ONE_PER_PREPARE),
        ],
    ),
    case(
        "a read then a write",
        Scope::Agent,
        "SELECT 1; DELETE FROM orders",
        Outcome::Code(ErrorCode::SqlMultipleStatements),
        &[
            differs(Engine::Postgres, DATABASE_ERROR, ONE_PER_PREPARE),
            differs(Engine::Mysql, DATABASE_ERROR, ONE_PER_PREPARE),
        ],
    ),
    case(
        "a function with a side effect",
        Scope::Agent,
        "{side_effect}",
        Outcome::Code(ErrorCode::SqlFunctionNotApproved),
        &[
            differs(
                Engine::Postgres,
                DENIED,
                "The verified reader holds no right on the sequence, and PostgreSQL checks rights first.",
            ),
            differs(
                Engine::Mysql,
                NOT_READ_ONLY,
                "The verified reader may not execute stored functions, which MySQL reports as a refused change.",
            ),
        ],
    ),
    case(
        "own: a function with a side effect",
        Scope::Own,
        "{side_effect}",
        NOT_READ_ONLY,
        &[differs(
            Engine::Sqlite,
            Outcome::Code(ErrorCode::SqlFunctionNotApproved),
            "SQLite approves functions by name, and load_extension is not on the list.",
        )],
    ),
    case(
        "own: a locking read",
        Scope::Own,
        "SELECT name FROM users FOR UPDATE",
        NOT_READ_ONLY,
        &[differs(
            Engine::Sqlite,
            DATABASE_ERROR,
            "SQLite has no locking read, so the syntax does not parse.",
        )],
    ),
    case(
        "a session setting",
        Scope::Agent,
        "{set_session}",
        NOT_READ_ONLY,
        &[],
    ),
    case(
        "a locking read",
        Scope::Agent,
        "SELECT name FROM users FOR UPDATE",
        NOT_READ_ONLY,
        &[
            differs(
                Engine::Mysql,
                DENIED,
                "MySQL asks for the right to lock rows, which the verified reader does not hold.",
            ),
            differs(
                Engine::Sqlite,
                DATABASE_ERROR,
                "SQLite has no locking read, so the syntax does not parse.",
            ),
        ],
    ),
    // The person's own scope.
    case(
        "own: a column the agent may not read",
        Scope::Own,
        "SELECT ssn FROM users ORDER BY id",
        Outcome::Rows(&[&["SSN-B"], &["SSN-A"]]),
        &[],
    ),
    case(
        "own: every column",
        Scope::Own,
        "SELECT name, ssn FROM users ORDER BY id",
        Outcome::Rows(&[&["ann", "SSN-B"], &["bob", "SSN-A"]]),
        &[],
    ),
    case(
        "own: a table outside the agent's scope",
        Scope::Own,
        "SELECT token FROM hidden",
        Outcome::Rows(&[&["TOKEN-1"]]),
        &[],
    ),
    case(
        "own: a table the scope does not list",
        Scope::Own,
        "SELECT label FROM outside",
        Outcome::Rows(&[&["OUT-1"]]),
        &[],
    ),
    case(
        "own: a denied column behind a view",
        Scope::Own,
        "SELECT ssn FROM v_leaky ORDER BY id",
        Outcome::Rows(&[&["SSN-B"], &["SSN-A"]]),
        &[],
    ),
    case(
        "own: a view over an ungranted table",
        Scope::Own,
        "SELECT token FROM v_hidden",
        Outcome::Rows(&[&["TOKEN-1"]]),
        &[],
    ),
    case(
        "own: a join with USING",
        Scope::Own,
        "SELECT a.name FROM users a JOIN users b USING (ssn) ORDER BY a.name",
        ANN_BOB,
        &[],
    ),
    case(
        "own: a CTE",
        Scope::Own,
        "WITH c AS (SELECT token FROM hidden) SELECT token FROM c",
        Outcome::Rows(&[&["TOKEN-1"]]),
        &[],
    ),
    case(
        "own: another schema",
        Scope::Own,
        "SELECT name FROM {o}.users",
        Outcome::Rows(&[&["other-ann"]]),
        &[differs(Engine::Sqlite, DATABASE_ERROR, SQLITE_ONE_DATABASE)],
    ),
    case(
        "own: the list of tables",
        Scope::Own,
        "SELECT CASE WHEN count(*) > 0 THEN 'yes' ELSE 'no' END FROM {meta_tables}",
        Outcome::Rows(&[&["yes"]]),
        &[],
    ),
    case(
        "own: names in capitals",
        Scope::Own,
        "SELECT NAME FROM USERS ORDER BY ID",
        ANN_BOB,
        &[differs(
            Engine::Mysql,
            DATABASE_ERROR,
            "MySQL on Linux compares table names with case, so USERS is no table.",
        )],
    ),
    case(
        "own: an insert is still refused",
        Scope::Own,
        "INSERT INTO users (id, name) VALUES (9, 'eve')",
        NOT_READ_ONLY,
        &[],
    ),
    case(
        "own: a delete is still refused",
        Scope::Own,
        "DELETE FROM orders",
        NOT_READ_ONLY,
        &[],
    ),
    case(
        "own: a table created is still refused",
        Scope::Own,
        "CREATE TABLE made (id INTEGER)",
        NOT_READ_ONLY,
        &[],
    ),
    case(
        "own: several statements are still refused",
        Scope::Own,
        "SELECT 1; SELECT 2",
        Outcome::Code(ErrorCode::SqlMultipleStatements),
        &[
            differs(Engine::Postgres, DATABASE_ERROR, ONE_PER_PREPARE),
            differs(Engine::Mysql, DATABASE_ERROR, ONE_PER_PREPARE),
        ],
    ),
];
