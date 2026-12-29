# PostgreSQL and MySQL

How Mirno keeps reads inside their limits on a server. SQLite has its own hook for this and is described in `crates/drivers/src/sqlite`.

The SQL check in `crates/policy` runs first on every engine, but nothing below relies on it. The tests replay hostile statements with that check switched off.

## Who may connect

Each connection reads with one database account. It can have a second one that is used only to make an approved change, see [changing data](changes.md). People may read with any account: every statement still runs in a read-only transaction.

An agent session opens only when the account is a **verified reader**. The driver asks the server what the account can do and refuses anything it does not recognise. The capability `safeReads` is then disabled with the reason, such as "This account can change data". On PostgreSQL a write right of `PUBLIC` has a reason of its own, because every account has it. People also read which objects it is on.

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

- TLS always verifies the certificate and the host name, and it is the default. There is no "encrypt without checking" option.
- A person can choose to connect unencrypted to a server elsewhere. It is never the default, a test of the connection warns about it, and a stored password has to be typed again for it. The choice counts for one server and one way to it, so the form takes it back when either changes. When a server says that it has no TLS, the connection ends with that reason. Mirno never goes on without encryption by itself.
- Without encryption over a network, the password itself is never sent. On PostgreSQL a request for it as plain text ends the connection. On MySQL a server can ask for it with `caching_sha2_password`, encrypted for a key that nobody can check, so Mirno ends that connection too. Such an account can sign in only while the server remembers an earlier login of it. The connection runs through a local route like that of an SSH tunnel, because the client library has no setting for this.
- Everything else can be read and changed on the way: statements, rows and the key that cancels a query. What a login sends can be used to guess a weak password. The identity of the server comes over the same way, so it proves nothing against someone who answers in its place.
- Mirno creates no accounts on MySQL over such a connection, because MySQL takes the new passwords as they are. PostgreSQL gets a verifier. Someone who reads that along and watches a later login can sign in as that account.
- The choice of no encryption for this computer is only for a loopback address. A name such as `localhost` is resolved first and only its loopback addresses are used, whatever the encryption; if it has none the connection is refused. Behind an SSH tunnel Mirno asks the SSH host for `127.0.0.1` and then `::1`, never for the name, because the SSH host could take it for another machine.
- An SSH tunnel pins the host key. A different key ends the connection. The database's TLS name stays the configured host, not the local end of the tunnel.
- Identity is the server's own identifier plus the database, never the address: `system_identifier`, database OID and replica state on PostgreSQL, `server_uuid` and database on MySQL. It is compared before each execution. On MySQL the server is compared on every connection the driver opens, see below. On PostgreSQL a person can choose that a database with another OID is used when the server, its role and the name are the same, because that is what a dump looks like after it was made again. See `crates/core/src/runtime/replaced.rs`.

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

## Functions by name

The SQL check approves a function by its name, and each engine's list holds only names that engine has built in. Tests compare the PostgreSQL list with `pg_catalog.pg_proc` on a server and the SQLite list with the engine's own function list. MySQL's list is kept by hand. Names that are grammar rather than functions (`coalesce`, `greatest`, `least`, `nullif`, `trim` and the clock keywords) are listed apart.

On PostgreSQL a name is not enough. The server picks a function by the argument types and the search path, `pg_catalog` then the connection's schema, so a function in that schema is called whenever no built-in takes the arguments. Looking for calls in the parsed statement misses every form the parser has a node of its own for (`ceil(x)`, `SUBSTRING(x FROM 1)`) and `t.f`, which PostgreSQL reads as `f(t)`. So the check goes the other way round.

For an agent, the SQL check hands over every word the statement spells, keywords included, in any position: unquoted words folded to lower case as PostgreSQL folds them, quoted words as written, both cut to 63 bytes. A name written as `U&"..."` is refused. Before the statement runs, and before an explain, the driver asks the server on its second connection whether any of those words is a function (of any kind) in the connection's schema that is not part of an extension. If so the statement is refused; there is no narrower rule, so a column that shares a name with such a function is refused too. A statement whose names are not known is refused. A person's console is not held to this. Special syntax that spells no function (`AT TIME ZONE`, `TRIM`) is read by PostgreSQL's grammar as the function in `pg_catalog`; a server test shows it.

Names after a dot are a second case. `x.f` is a column of `x`, and when `x` has no such column PostgreSQL reads it as the call `f(x)`: for a table's row, for a value (`(1).pg_sleep`), and for what a function in `FROM` returns (`SELECT x.pg_sleep FROM generate_series(1,1) x`). That reaches built-in functions too, and `t.row_to_json` returns the whole row, whatever the grants say about its columns. The SQL check reports every name that directly follows a dot and is not followed by `(`, except approved functions that cannot show more than the one value they get (`s.count`, `s.upper`). The server is asked whether pg_catalog or the connection's schema has a function of that name that can be called with one argument (defaults and `VARIADIC` counted). If it has, the name is allowed only when a table named in the statement has a column of that name, so `u.name`, `o.date` and `u.age` keep working. Otherwise the statement is refused. Columns of a subquery or CTE do not count as a table of the statement, so `s.name` over a subquery is refused, and so is a field of a composite value whose name is also a function (`(addr).name`). A test against the server lists every approved function that accepts a row, and each is either refused after a dot or reviewed to return nothing of the row.

The questions Mirno asks the server run on connections whose search path is `pg_catalog, pg_temp` from the start, which `RESET ALL` returns to, and the identity query that runs in each statement's transaction writes its operators as `OPERATOR(pg_catalog.||)`. An operator or function in a user's schema with the types of one of those comparisons would otherwise be chosen over the system's and could blind the questions.

Agents are only given databases whose `server_encoding` is `UTF8`. The check cuts names at 63 bytes back to a character boundary and folds only the letters A to Z, as a UTF-8 server does; other encodings fold and cut differently. A person's statements do not depend on it.

In the same question the server says whether the database has code that runs on a plain read without a name in the statement. Which statement uses it depends on types and tables, so the whole database is judged, and the answer is asked again for every statement, so something created later is seen. The database is not for agents when it has any of these reaching a function that is not built in and not part of an extension (people can still use the connection, and the capability says why):

- an operator in the connection's schema, the only schema besides `pg_catalog` on the search path;
- a cast;
- a domain constraint;
- a row-level security policy;
- the canonical or difference function of a range type.

Not covered, and why:

- View bodies are their author's code. A view can call any function its author put in it, and the lock list does not show a read that the function undoes.
- Input, output and comparison functions of base types are compiled code that only a superuser can create.
- Virtual generated columns (PostgreSQL 18): the server refuses user-defined functions in them.
- Column defaults and triggers do not run on a read. Collations choose a library, not user code.

## Known limits

- On PostgreSQL a function that reads a table and then undoes its own step leaves no lock. `SECURITY DEFINER` functions are therefore refused outright, and a statement that names a function that exists in the connection's schema is refused for an agent. The check runs just before the statement, not inside its transaction, so a function created by another account in between is not seen.
- Views can call any function their author put in them, and so can index expressions and operator-class functions. They are trusted as much as the account that owns them, so a view's author should be someone who may read what the view reads.
- MySQL does not show triggers to an account that cannot create them, so the catalog leaves them out. A change finds them by what they do, and is refused on a table that cannot be read as a whole, see [changing data](changes.md#triggers-on-mysql).
- The rule for tables that take no lock on MySQL reads the shape of `EXPLAIN FORMAT=JSON` and was checked on 8.4. A server that prints another shape makes the statement refuse, never pass.
- Tests run on PostgreSQL 18 and MySQL 8.4. Reading is offered from PostgreSQL 14 and MySQL 8.0.16, which have not been tested. [Changes](changes.md) are only offered on the tested versions.
- On MySQL a `PROXY` grant and `partial_revokes` are covered by unit tests only.
- `FOR SHARE` takes locks on a server but is not a write. The SQL check refuses it; the MySQL driver alone would not.
- MariaDB is not MySQL here. It is refused with a reason.
