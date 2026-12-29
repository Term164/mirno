# Accounts for Mirno

Which database accounts to give Mirno, and how to make them. SQLite has no accounts, so there is nothing to set up for it.

## Which ones

| Account     | Used for                                           | Needed                                                        |
| ----------- | -------------------------------------------------- | ------------------------------------------------------------- |
| Reader      | Every query of people, agents and programs         | Always. Agents and programs only get in when it can only read |
| For changes | One approved change at a time, and to check itself | Only when Mirno should change data on this connection         |

A person can connect with any account. Mirno still runs each query in a transaction that cannot write. But an agent is refused when the account could do more than read, so the safe start is a reader made for Mirno.

Why the account matters: Mirno checks SQL before it runs, but a check of text can miss something. An account that may not write cannot write, whatever the text says. The rules are in [PostgreSQL and MySQL](server-engines.md#who-may-connect).

## Let Mirno create them

On a connection marked Local, Test copy or Production dump, Mirno creates both accounts when you add it.

1. Sign in with a login that may create accounts, such as `postgres` or `root`. A database on your own computer usually comes with one.
2. Choose what agents may do, and which columns they never see.
3. Leave **Create them when I add this connection** ticked and choose **Add connection**.

Mirno signs in once with your login, creates the accounts, and keeps only their names and passwords. Your login is not stored. The names are `mirno_reader_…` and `mirno_writer_…`, each with an ending of its own, and the passwords are random. Nothing is saved when an account cannot be created, and an account that was already made is removed again.

- When the server is on another computer or behind an SSH tunnel, your system asks you to confirm before Mirno creates anything.
- Mirno stores the passwords in your system's credential store. Without it, or with **Keep for this session only**, it creates no accounts.
- An existing connection gets its accounts the same way: open **Edit connection**, enter that login, choose **Test connection** and save. The accounts Mirno made before are replaced.
- On MySQL, Mirno creates no accounts over a connection that you chose to leave unencrypted, because their passwords would cross the network readable. Run the script over a protected connection, for example on the server itself.
- A PostgreSQL database that is dropped and created again loses the rights that were given inside it. The accounts stay on the server but see no tables, so agents cannot read until the job that makes the copy gives the rights again, or you let Mirno create new accounts.
- When you add several databases of a PostgreSQL server at once, Mirno creates no accounts. Create them for each database afterwards, under **Edit connection**.
- Removing a connection leaves its accounts on the server. Drop them there when nobody uses them.
- PostgreSQL: tables that the same login creates later are included. MySQL: later tables are included as long as no column is hidden. With hidden columns the rights are given column by column, so create the accounts again after adding tables.

On Production and on a connection that is not classified, Mirno creates no accounts. A database administrator runs the script.

## Let Mirno write the script

1. Add the connection with any account that sees the tables, for example your own. Then open **Edit connection**.
2. Under **Hide these columns from agents**, tick the columns that agents may never see.
3. Choose **Test connection**. Below the result is a script for a read-only account, and one for an account for changes.
4. Replace the placeholders and run the script as an administrator. Mirno never runs it.
5. Enter the new accounts, check again and save. The check says **Agents can use this account** or gives the reason.

The scripts below are what Mirno writes for a database `shop` with the tables `customers` and `orders`. Use your own names, or better, let Mirno write yours.

## PostgreSQL

### A reader

<!-- script: postgres reader -->

```sql
CREATE ROLE "mirno_reader" LOGIN PASSWORD <REPLACE_WITH_A_STRONG_PASSWORD> NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS;
GRANT CONNECT ON DATABASE "shop" TO "mirno_reader";
GRANT USAGE ON SCHEMA "public" TO "mirno_reader";
GRANT SELECT ON ALL TABLES IN SCHEMA "public" TO "mirno_reader";
```

The grant covers the tables of today. For later ones, run it again, or let the role that creates tables pass the right on:

```sql
ALTER DEFAULT PRIVILEGES FOR ROLE <TABLE_OWNER> IN SCHEMA "public" GRANT SELECT ON TABLES TO "mirno_reader";
```

### A reader that cannot see `customers.recovery_code`

<!-- script: postgres reader restricted -->

```sql
CREATE ROLE "mirno_reader" LOGIN PASSWORD <REPLACE_WITH_A_STRONG_PASSWORD> NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS;
GRANT CONNECT ON DATABASE "shop" TO "mirno_reader";
GRANT USAGE ON SCHEMA "public" TO "mirno_reader";
GRANT SELECT ("id", "email") ON TABLE "public"."customers" TO "mirno_reader";
GRANT SELECT ON TABLE "public"."orders" TO "mirno_reader";
```

Take no shortcut here. A right on the whole table wins over a list of columns, so do not grant both.

### An account for changes

<!-- script: postgres changes -->

```sql
CREATE ROLE "mirno_writer" LOGIN PASSWORD <REPLACE_WITH_A_STRONG_PASSWORD> NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS;
GRANT CONNECT ON DATABASE "shop" TO "mirno_writer";
GRANT USAGE ON SCHEMA "public" TO "mirno_writer";
GRANT SELECT, UPDATE ON ALL TABLES IN SCHEMA "public" TO "mirno_writer";
```

## MySQL

The host is the one Mirno connects from, as the server sees it. With an SSH tunnel that is the SSH host.

### A reader

<!-- script: mysql reader -->

```sql
CREATE USER 'mirno_reader'@<CLIENT_HOST> IDENTIFIED BY <REPLACE_WITH_A_STRONG_PASSWORD>;
GRANT SELECT ON `shop`.* TO 'mirno_reader'@<CLIENT_HOST>;
GRANT SELECT ON performance_schema.metadata_locks TO 'mirno_reader'@<CLIENT_HOST>;
```

The last line is needed. Mirno reads there which tables a statement has touched.

### A reader that cannot see `customers.recovery_code`

<!-- script: mysql reader restricted -->

```sql
CREATE USER 'mirno_reader'@<CLIENT_HOST> IDENTIFIED BY <REPLACE_WITH_A_STRONG_PASSWORD>;
GRANT SELECT (`id`, `email`) ON `shop`.`customers` TO 'mirno_reader'@<CLIENT_HOST>;
GRANT SELECT ON `shop`.`orders` TO 'mirno_reader'@<CLIENT_HOST>;
GRANT SELECT ON performance_schema.metadata_locks TO 'mirno_reader'@<CLIENT_HOST>;
```

### An account for changes

<!-- script: mysql changes -->

```sql
CREATE USER 'mirno_writer'@<CLIENT_HOST> IDENTIFIED BY <REPLACE_WITH_A_STRONG_PASSWORD>;
GRANT SELECT, UPDATE ON `shop`.* TO 'mirno_writer'@<CLIENT_HOST>;
GRANT SELECT ON performance_schema.metadata_locks TO 'mirno_writer'@<CLIENT_HOST>;
```

On MySQL a table with a restricted column can be read but not changed. [Why](changes.md#triggers-on-mysql).

## Accounts for a Local connection

On a Local connection Mirno also [adds and deletes rows](changes.md#adding-and-deleting-rows), so its script for changes gives `SELECT, INSERT, UPDATE, DELETE` in place of `SELECT, UPDATE`. On PostgreSQL it adds `GRANT USAGE ON ALL SEQUENCES`, which a numbered key needs for its next number. On any other connection an account with these rights is refused.

## When the check refuses the account

| Mirno says                                                                     | What helps                                                                                                                                                                         |
| ------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| This account can change data.                                                  | It has a write right of its own. Make a new account instead of taking rights from one that is in use.                                                                              |
| Everybody can change data in this database. (PostgreSQL)                       | `PUBLIC` has a write right, so every account has it and a new one does not help. [Take it away from `PUBLIC`](#when-everybody-can-change-data).                                    |
| A role this account belongs to can …                                           | The right comes through a role. Use an account without that role.                                                                                                                  |
| This account can run functions that use another account's rights. (PostgreSQL) | A `SECURITY DEFINER` function is open to everybody. Revoke `EXECUTE` on it from `PUBLIC` and grant it to those who need it.                                                        |
| This account can read the restricted column … (when a query runs)              | Take the right on the whole table away and grant the other columns, as in the scripts above.                                                                                       |
| This account cannot read the lock list. (MySQL)                                | Run the grant on `performance_schema.metadata_locks`.                                                                                                                              |
| Agents cannot use this database. (PostgreSQL)                                  | The sentence before it names the reason, such as code of the database that runs on a plain read. People can still use the connection. [More](server-engines.md#functions-by-name). |

### When everybody can change data

On PostgreSQL a right of `PUBLIC` belongs to every account. Mirno names up to three of the objects and counts the rest. An agent is told the reason without the names.

An administrator can take the rights away, after a look at who relies on them. A program that signs in with an account that does not own the table needs a grant of its own first.

```sql
REVOKE INSERT, UPDATE, DELETE, TRUNCATE, REFERENCES, TRIGGER ON "shop"."orders" FROM PUBLIC;
```

Before PostgreSQL 15 everybody may create objects in the schema `public`, and a database that was upgraded can keep that:

```sql
REVOKE CREATE ON SCHEMA public FROM PUBLIC;
```

If a migration gave the rights, change it there too. Otherwise they come back with the next copy of the database. Until then you can add the connection without new accounts and run your own queries.

## Keeping the passwords

Mirno puts them in the credential store of the system: the Keychain on macOS, the Credential Manager on Windows, the Secret Service on Linux. With **Keep for this session only** they are forgotten when Mirno closes. They are never in Mirno's own file, in a log or in what an agent gets.

To change a password, change it on the server, then edit the connection and enter the new one. To take Mirno's access away, drop the account on the server. That works whatever is on any computer.
