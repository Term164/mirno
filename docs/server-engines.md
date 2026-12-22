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
2. prepares the statement (PostgreSQL) or runs it (MySQL),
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
- MySQL: a fixed `sql_mode` without `ANSI_QUOTES`, `PIPES_AS_CONCAT` or `NO_BACKSLASH_ESCAPES`; `max_execution_time`, `lock_wait_timeout`, `time_zone = '+00:00'`, `utf8mb4`.

A system database or schema (`mysql`, `information_schema`, `performance_schema`, `sys`, `pg_catalog`, `pg_toast`) is refused as the connection's default.

## Transport

- TLS always verifies the certificate and the host name. There is no "encrypt without checking" option.
- No encryption is allowed only when the server is on a loopback address. A name such as `localhost` is resolved first and only its loopback addresses are used; if it has none the connection is refused.
- An SSH tunnel pins the host key. A different key ends the connection. The database's TLS name stays the configured host, not the local end of the tunnel.
- Identity is the server's own identifier plus the database, never the address: `system_identifier`, database OID and replica state on PostgreSQL, `server_uuid` and database on MySQL. It is compared before each execution.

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
- MySQL does not show triggers to an account that cannot create them, so the catalog leaves them out.
- MariaDB is not MySQL here. It is refused with a reason.
