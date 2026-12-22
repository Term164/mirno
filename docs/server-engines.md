# PostgreSQL and MySQL

How Mirno keeps reads inside their limits on a server. SQLite has its own hook for this and is described in `crates/drivers/src/sqlite`.

The SQL check in `crates/policy` runs first on every engine, but nothing below relies on it. The tests replay hostile statements with that check switched off.

## Who may connect

Each connection uses one database account. People may use any account: every statement still runs in a read-only transaction.

An agent session opens only when the account is a **verified reader**. The driver asks the server what the account can do and refuses anything it does not recognise. The capability `safeReads` is then disabled with the reason, such as "This account can change data".

| Rule                                | PostgreSQL                                                                                                 | MySQL                                                             |
| ----------------------------------- | ---------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------- |
| No administrative rights            | Not a superuser; no `CREATEROLE`, `CREATEDB`, `REPLICATION` or `BYPASSRLS`                                 | Only `USAGE` on `*.*`; no dynamic privileges                      |
| No writes                           | No write privilege on any table, column or sequence; no `CREATE` on the database or a schema; owns nothing | Only `SELECT` and `SHOW VIEW` in any grant                        |
| No borrowed rights                  | The same holds for every role it is a member of; no server-file, program or write-all roles                | Active roles are included; `GRANT OPTION` and `PROXY` are refused |
| No code that runs with other rights | Cannot execute a `SECURITY DEFINER` function outside the system schemas                                    | No `EXECUTE`                                                      |
| The lock list is readable           | Always                                                                                                     | Needs `SELECT` on `performance_schema.metadata_locks`             |

## What a statement touched

A grant names tables, and an account can usually read more than one grant allows. The server knows which tables a statement uses, because it holds a lock on each one until the transaction ends. That includes tables behind a view, in a branch that never runs, and inside a function such as `query_to_xml`.

For an agent the driver:

1. opens a read-only transaction,
2. prepares the statement (PostgreSQL) or explains it with `EXPLAIN FORMAT=JSON` and then runs it (MySQL),
3. reads its own locks and compares them with the scope,
4. hands over rows only after the comparison, and compares again before each later batch,
5. rolls back, whatever happened.

A locked relation is allowed when one of these holds:

- it is in the granted list, or the grant covers all tables;
- it is a partition of an allowed table, or an index or TOAST table of one (PostgreSQL);
- the account cannot read it directly **and** a granted view is among the locked relations. It can then only have been reached through that view, with the view owner's rights.

System catalogs are refused, except the lock list itself.

## Restricted columns

The server enforces columns through privileges. When a statement touches a table with a denied column, the driver requires that:

- the account has no right to read that column, nor any generated column of the same table that may be computed from it;
- no view is among the locked relations, because a view can expose the column with its owner's rights.

Otherwise the statement is refused, and the message names the right to remove. Statements that do not touch that table are unaffected.

## Session settings

Set inside each transaction, so a pooler in between cannot leak them:

- PostgreSQL: `search_path = pg_catalog, <schema>, pg_temp`, `standard_conforming_strings = on`, `statement_timeout`, `lock_timeout`, `idle_in_transaction_session_timeout`, `TimeZone = UTC`, `row_security = on`.
- MySQL: a fixed `sql_mode` without `ANSI_QUOTES`, `PIPES_AS_CONCAT` or `NO_BACKSLASH_ESCAPES`; `max_execution_time`, `lock_wait_timeout`, `time_zone = '+00:00'`, `utf8mb4`, and `sql_select_limit` and `group_concat_max_len` with explicit values. The same fixed values are set on both connections of a session when they open, and again before every job, so no default of the server (a low `sql_select_limit`, for one) can cut a list the driver relies on.

A system database or schema (`mysql`, `information_schema`, `performance_schema`, `sys`, `pg_catalog`, `pg_toast`) is refused as the connection's default.

## Transport

- TLS always verifies the certificate and the host name. There is no "encrypt without checking" option.
- No encryption is allowed only when the server is on a loopback address.
- An SSH tunnel pins the host key. A different key ends the connection. The database's TLS name stays the configured host, not the local end of the tunnel.
- Identity is the server's own identifier plus the database, never the address: `system_identifier`, database OID and replica state on PostgreSQL, `server_uuid` and database on MySQL. It is compared before each execution. On MySQL the server is compared on every connection the driver opens, see below.

## MySQL in detail

What the driver does for a checked statement (an agent session, or a person's session with a restricted scope). Every line below is enforced in `crates/drivers/src/mysql`, and the tests in `crates/drivers/tests/mysql_*.rs` and `crates/drivers/src/mysql/live_tests.rs` run it against a real server.

**Order of work.** The driver sets its fixed session settings, reads `@@server_uuid`, the database and `CURRENT_ROLE()` of the statement's own connection, takes a probe lock, reads the statement counters and the number of metadata locks the server has lost, and starts a read-only transaction. It then prepares the statement, runs `EXPLAIN FORMAT=JSON` on it, judges the locks, runs the statement, and judges the locks and counters again before any row is handed over.

**What `EXPLAIN` tells and does not tell.** `EXPLAIN` opens every table the statement names, in branches that never run, behind views and inside functions, and the locks stay until the transaction ends. A view over tables the account cannot read cannot be explained, and is refused. The plan is also the second witness for tables that take no lock. Some tables of `information_schema` are filled by the server itself (`PROCESSLIST`, `USER_PRIVILEGES`, `SCHEMA_PRIVILEGES`, `TABLE_PRIVILEGES`, `COLUMN_PRIVILEGES`, `ENGINES`, `PLUGINS`, `PROFILING`, `OPTIMIZER_TRACE` and most `INNODB_*` tables). They leave nothing in the lock list. In the JSON plan every table of an engine carries `rows_examined_per_scan` and `cost_info`, and none of those tables does. A table node without them refuses the statement, wherever it sits: in the output, a scalar subquery, a derived table, `EXISTS`, `IN`, a CTE, a union or a view over one. The plan is read for that shape and not for names, because plans show the alias and not the table. A plan that does not parse as JSON, or has no query block, refuses too. This was checked on MySQL 8.4 only. A server that prints another shape refuses the statement and does not pass it.

**What a refused statement still shows.** The server reads constant tables and evaluates constant subqueries while it plans. A statement that is refused afterwards has therefore kept the server busy, and the time and load of a refusal can show something about the data. A plan that fails on a value and a plan that is refused get the same answer, so the text does not depend on the data. The tables that take no lock stay reachable only through the person's own console. For an agent the account has no global privilege, so these tables show what that account may see: its own sessions, its own grants (table names beyond the scope included), the list of engines and plugins. Where the account could read more (`PROCESS` shows the `INNODB_*` tables), the plan rule refuses them as well.

**Errors before the tables are judged.** Preparing a statement that fails leaves no lock, so nothing says which tables it names. A checked statement gets one fixed answer ("The statement could not be completed.") for such a failure, except errors that depend on the text alone, such as a syntax error. A guess at a column of a table inside the scope, outside it, or a table that does not exist all get the same answer. A person's own console keeps the server's message. A statement that prepares is judged, and a table outside the scope is refused with the table's name, as before; so that refusal still shows that a column of a table outside the scope exists, when the SQL check in front did not already refuse the table.

**Lists a decision relies on.** The views, generated columns, columns, rights and the lock list are read on the control connection, which takes the roles the statement's connection had (`SET ROLE`, then compared with `CURRENT_ROLE()`; a mismatch means the statement is not judged). Every list has an explicit `LIMIT` of one more than the limit in `engine::MAX_CATALOG_ROWS` or `MAX_LOCK_ROWS`, which wins over `sql_select_limit`. A list that fills the extra row refuses the statement ("more tables and columns than can be checked"). The statement counters are read under an explicit `NO_SELECT_LIMIT` and must have the same names before and after.

**Identity.** The identity Mirno remembers is `@@server_uuid` and the database name. `@@server_uuid` is compared when a session opens (both connections), at the start of each job on the statement connection, and on every control connection that is opened later. A control connection that reaches another server is closed and nothing is judged.

**Lost locks.** If `Performance_schema_metadata_lock_lost` moved between the start of the job and a judgement, the statement is refused. An ordinary reader can read this counter. It is a counter of the whole server, so a loss caused by another session refuses the statement too. This cannot be provoked on the test server, so the comparison is covered by a unit test only.

**Stopping and limits.** When a result reaches its row or byte limit, the statement is killed and the rest of the stream is read and dropped. That uses its own two-second wait. The wait that applies to a stop (cancel, timeout) starts only on a stop, so a cut result is not refused because the server was slow to stop.

**Generated columns.** `information_schema.COLUMNS.GENERATION_EXPRESSION` prints the expression as an escaped string: a literal's quotes appear as `\'`, a backslash is doubled, a literal carries a character set introducer such as `_latin1`, and names are in backticks. The scanner reads no quotes at all. Every run of letters, digits, `_`, `$` and non-ASCII characters in the text counts as a word, whether it is inside a literal or not. A name that needs quoting is found by its text, and everything between backticks must be a column the account sees, because the words of a hidden name such as `a b` can each be a visible column. A word that is not a visible column, such as a function name or a number, makes the generated column count as possibly computed from a hidden column, so such a column is refused when it is readable. That is stricter than needed and cannot be wrong the other way.

**Timestamps with a zone.** A value with an offset is parsed and sent as the same instant in UTC (`YYYY-MM-DD HH:MM:SS.ffffff`), which is the session's zone. MySQL accepts an offset in a literal only from 8.0.19, and the driver supports 8.0.16, so the offset is never sent. The 8.0.16 server was not available to test.

## Known limits

- On PostgreSQL a function that reads a table and then undoes its own step leaves no lock. `SECURITY DEFINER` functions are therefore refused outright. An ordinary function of this kind can still only read what the account can read; the SQL check refuses every function it does not know.
- MySQL does not show triggers to an account that cannot create them, so the catalog leaves them out.
- The rule for tables that take no lock on MySQL reads the shape of `EXPLAIN FORMAT=JSON` and was checked on 8.4. A server that prints another shape makes the statement refuse, never pass.
- Tests run on PostgreSQL 18 and MySQL 8.4. The oldest versions Mirno accepts, PostgreSQL 14 and MySQL 8.0.16, have not been tested.
- On MySQL a `PROXY` grant and `partial_revokes` are covered by unit tests only.
- `FOR SHARE` takes locks on a server but is not a write. The SQL check refuses it; the MySQL driver alone would not.
- MariaDB is not MySQL here. It is refused with a reason.
