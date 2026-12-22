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
- No encryption is allowed only when the server is on a loopback address.
- An SSH tunnel pins the host key. A different key ends the connection. The database's TLS name stays the configured host, not the local end of the tunnel.
- Identity is the server's own identifier plus the database, never the address: `system_identifier`, database OID and replica state on PostgreSQL, `server_uuid` and database on MySQL. It is compared before each execution.

## Known limits

- On PostgreSQL a function that reads a table and then undoes its own step leaves no lock. `SECURITY DEFINER` functions are therefore refused outright. An ordinary function of this kind can still only read what the account can read; the SQL check refuses every function it does not know.
- MySQL does not show triggers to an account that cannot create them, so the catalog leaves them out.
- MariaDB is not MySQL here. It is refused with a reason.
