# What works, and what does not

What Mirno can do on each database, which versions were tested, and the limits that are known. When something is off for one connection, Mirno gives the reason: the connection window after a check, the review for a change.

## On each database

| Capability                                       | SQLite                            | PostgreSQL                                       | MySQL                                             |
| ------------------------------------------------ | --------------------------------- | ------------------------------------------------ | ------------------------------------------------- |
| Browse tables, views, keys, indexes, check rules | Yes                               | Yes                                              | Yes                                               |
| Browse triggers                                  | Yes                               | Yes                                              | With an account that has rights on them           |
| Browse functions and procedures                  | SQLite keeps none                 | Yes                                              | With an account that has rights on them           |
| Browse types and sequences                       | SQLite has none                   | Enum types, domains and sequences                | Enum columns are shown at the column              |
| Read the code of a view                          | Yes                               | Yes                                              | With the right `SHOW VIEW`                        |
| Map of the foreign keys                          | Yes                               | Yes                                              | Yes                                               |
| Follow a row to the rows it is connected to      | Yes                               | Yes                                              | Yes                                               |
| Run a read, and stop it                          | Yes                               | Yes                                              | Yes                                               |
| Plan of a statement, without running it          | `EXPLAIN QUERY PLAN`              | `EXPLAIN`, never `ANALYZE`                       | `EXPLAIN`, never `ANALYZE`                        |
| Reads by agents and programs                     | Yes, held by the engine itself    | With an account that can only read               | With an account that can only read                |
| Restricted columns                               | Yes, also behind a view           | When the account cannot read them                | When the account cannot read them                 |
| Change rows after a review                       | Yes, when the file can be written | With a second account, on the main server, on 18 | With a second account, on the main server, on 8.4 |
| Undo a change for seven days                     | Wherever a change is possible     | Wherever a change is possible                    | Wherever a change is possible                     |
| Test a change on a dump first                    | Yes                               | Yes                                              | Yes                                               |
| Encrypted connection                             | A file, so there is none          | Checked TLS, SSH, or none when a person chooses  | Checked TLS, SSH, or none when a person chooses   |

- **Reading** always means one statement that cannot change anything. A person's own query is held to that as well. A tab can hold several statements, and **Run** takes the one under the cursor or the selection.
- **A MySQL account that can only read** usually has no rights on functions and triggers. MySQL then hides them, and the Explorer says that some may be missing.
- **The code** of a view, a function or a trigger can be read and copied. Mirno does not run a function from the Explorer. An agent sees the names of functions, not their code.
- **The map** shows foreign keys, and nothing where a database has none. It holds at most 60 tables. A click on one keeps it and the tables next to it. A database with 31 tables or more starts as up to 16 areas of related tables. You can name them, and an agent can suggest names from the names of the tables. The Explorer lists the tables by the same areas.
- **A table from the Explorer** is such a read: all columns, 500 rows at a time, in the order of its key. When the table has more, **Next** and **Previous** go through it, and sorting and filtering ask the database for other rows. Without a key the order is not fixed, so pages can share rows or miss some. **Export** saves the rows that are shown.
- **Following a row** uses the foreign keys, so a table without one shows only the row itself. Mirno reads the first 5 connected rows of each table, and **Open all as a table** shows the rest. Where no index helps, it reads only when you choose **Look**, and says why. It does not follow a restricted column.
- **Several databases of one PostgreSQL server** can be added at once from a list. Each becomes a connection of its own. Mirno reads the list again when it reads the table definitions of one of them. The menu of connections then says how many databases are new, and which one is not on the server any more. It adds and removes none by itself.
- **A PostgreSQL database that is dropped and created again**, such as a daily dump, counts as another one, and Mirno stops until you accept it. Tick **New copies replace this database** and Mirno goes on with the new copy when the server and the name are the same. It then keeps no session open between queries, so it does not stand in the way of a `DROP DATABASE`. Access you gave when an agent asked ends with each copy, while agents that may read a Local database without asking go on. A change made on an older copy cannot be undone on the new one. This is not offered on Production, and a server that was itself set up again still needs your yes. On MySQL a database is known by its name, so a new copy there is the same one.
- **The schema of a PostgreSQL connection** is where names without a schema are looked up. The Explorer lists every schema the account can see.
- **Changing** means one `UPDATE` of at most 100 rows in one table with a primary key. [Changing data](changes.md#what-can-be-changed) lists what is refused. On a Local connection it can also mean one `INSERT` or one `DELETE` of at most 100 rows, on every engine. Elsewhere those, and changes of definitions everywhere, can be drafted and copied.
- **Reader accounts** and the account for changes are explained in [accounts for Mirno](accounts.md).
- Mirno changes data only on the server versions it was tested on. On any other version it reads, and the connection says why it does not change anything. A way back that was made before an upgrade of the server cannot be used after it, until the new version is tested too.
- Changes are off everywhere when Mirno cannot keep its own file encrypted, because the way back could not be kept either.

## What the environment changes

A person sets the environment of a connection. A new one is Unknown until then.

| Environment     | An agent that stays on this computer | An agent with a remote model, or a paired program                                                   | Values in saved queries |
| --------------- | ------------------------------------ | --------------------------------------------------------------------------------------------------- | ----------------------- |
| Local           | Reads without asking                 | An agent asks once in a conversation or never, as the person decided. A program asks for each table | Kept, encrypted         |
| Sandbox         | Asks                                 | Asks                                                                                                | Kept, encrypted         |
| Production dump | Asks                                 | Asks                                                                                                | Not kept                |
| Production      | Asks                                 | Asks                                                                                                | Not kept                |
| Unknown         | Asks, like production                | Asks, like production                                                                               | Not kept                |

On a Local connection an agent with a remote model asks once in a conversation, for every table. Its access ends after an hour. The person can let agents read without asking there, which a system dialog confirms once when the database is not on this computer. In every other environment, and for a paired program, the question names the tables.

Any connection can be closed to agents and programs. They then do not see it.

Claude Code and Codex use a remote model. The only agent that stays on this computer is the simulated one in the sample data. Moving a connection from Production or Unknown to another environment needs a system dialog. Every change needs a review and a system dialog, in every environment.

## Versions

| Part        | Accepted             | Tested                                                         | Not tested                                                   |
| ----------- | -------------------- | -------------------------------------------------------------- | ------------------------------------------------------------ |
| SQLite      | The one inside Mirno | 3.55.0                                                         |                                                              |
| PostgreSQL  | 14 or later          | 18                                                             | 14 to 17, and hosted services                                |
| MySQL       | 8.0.16 or later      | 8.4                                                            | 8.0.16 to 8.3, 9, and hosted services. MariaDB is refused    |
| macOS       |                      | 27.3 on Apple silicon                                          | Older versions, and Intel                                    |
| Windows     |                      | Server 2025 on GitHub, by tests. One Windows computer, by hand | Everything else. What was tried by hand was not written down |
| Linux       |                      | Rust tests only, some time ago                                 | The app has not been started there                           |
| Claude Code | 2.1.248 or later     | 2.1.356                                                        | Everything else                                              |
| Codex       | 0.180.0 or later     | 0.180.0, without a real answer                                 | A real answer. It needs an account with usage left           |

On Windows, only the ssh-agent of OpenSSH is used, not Pageant.

## Known limits

### Reading

- A query can call only the built-in functions that Mirno knows to read and do nothing else. Functions you wrote, functions of an extension and the rest are refused by name. The lists are in `crates/policy/src/functions.rs`.
- The SQL check refuses some harmless PostgreSQL queries: when a column shares its name with a table or alias in the same statement, it is treated as reading the whole row.
- A qualified PostgreSQL column that shares a function's name, such as `orders.date`, and a SQLite column called `rank` both count as reading the whole row. This refuses a query only when the grant denies a column.
- SQLite's 512 MiB memory cap covers the whole process, including Mirno's own metadata file. One heavy query can take most of it, so other queries can fail while it runs. Audit records and result summaries wait for memory and try again; other metadata writes report the error. A cap per query needs a separate process.
- SQLite identity checks do not notice an in-place overwrite that keeps the same file and header. Between two connections they do not notice an exact copy of the whole disk in the place of the first one either.
- A value longer than 4 KiB is shown up to there and can be loaded in full up to 1 MiB, while its result is kept and as long as the long values of the result stay below 16 MiB together.
- **Copy table** copies all rows as they are shown, for a spreadsheet. **Export** saves every row of a finished result as CSV, as CSV for spreadsheets or as JSON. That is at most the rows Mirno read, see the limits of a query. Very long text can be cut and binary values are only described, and Mirno says how many. The file holds every column of the result, also restricted ones, and Mirno does not encrypt it. There is no Excel file.
- A chart shows a limited number of things: 30 categories, 3 series of bars, 4 parts of a whole, 6 lines, 2,000 points, or 31 by 30 fields of a heatmap. Beyond that Mirno says what to change in the query. A histogram is made from the rows that were read, not from the whole table.
- The buttons of the **Chart** tab come from the names and types of the columns and the rows that are loaded. Whether a chart answers the question is up to the agent, so look at its SQL, which is one click away.
- More about servers is in [PostgreSQL and MySQL](server-engines.md#known-limits).

- **Fix it for me** is offered when other SQL could solve the problem, not when a connection is lost or a value is missing. Whether the correction means what you meant is up to you, so its SQL stands above its rows.
- A question about SQL is refused when the SQL and its parameters are longer than 8,000 characters, or have the name of a restricted column anywhere in them.

### Changing

- See [the limits of changes](changes.md#limits). A receipt is not a backup, see [backup and recovery](backup.md).

### Agents and programs

- See the limits of [agents](agents.md#limits) and of [paired programs](programs.md#limits).
- A view has not been looked at in T3 Code itself, and the window coming forward for a program has not been seen in the native app.
- Provider terms have not been reviewed: Anthropic's for running Claude Code in a product and OpenAI's for Codex.

### The app

- There are downloads for Macs with Apple silicon and for 64-bit Windows on Intel and AMD processors. The one for Macs opens on macOS 14 or later and has been tried on 27.3. There is none for Linux, Macs with an Intel processor or Windows on Arm.
- The setup program for Windows is not signed. Windows warns about it, and can refuse it where an administrator says so.
- Mirno does not update itself. It looks for a newer version when you ask, and leads to its page.
- Quit from the Dock and logging out end the app without asking about unsaved input.
- The menu bar with its Help menu is there on macOS only. Elsewhere the same is in **Settings → Help**.
- The update check uses no proxy.
- The dialogs and the second windows were only seen on macOS. On Windows the app was tried once, and there is no record that the dialogs that approve something were seen. On Linux, Enter presses Allow because Allow has the default focus.
- It was not tried with a screen reader. See [accessibility](accessibility.md).

### The tests

- The checks run on one Mac. The Rust tests passed on Linux before pairing was added, and not since. On Windows they run on a machine of GitHub, started by hand, with the tests of agents and of paired programs. The same run installs Mirno, opens it and removes it.
- The browser tests run in Chromium. The macOS app draws with WebKit, where layout can differ, and that is only looked at by hand.
- The tests use a stand-in for the credential store. The macOS Keychain was only used by hand, and there is no record that the Credential Manager of Windows was.
