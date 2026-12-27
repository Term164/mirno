# Changing data

How a proposed change becomes a change in a database, and how it is undone. This is the recovery contract of the [brief](spec/implementation-brief.md) as it is built. It works on SQLite, PostgreSQL and MySQL.

## What can be changed

One `UPDATE` of ordinary columns in one table that has a primary key, on at most 100 rows. On a connection marked Local also one `INSERT` of rows or one `DELETE`, within the same limits, see [adding and deleting rows](#adding-and-deleting-rows). Everything else can be proposed and copied, but not applied, and the review says why:

- the table has no primary key, or a key that is missing in a row
- the key itself, a binary value, or a value too long to be shown in full would change
- the table has a trigger or a generated column, or another table refers to a changed column
- the statement uses a restricted column, a parameter, `RETURNING`, `FROM`, `LIMIT` or more than one table
- the table is a view or a virtual table

PostgreSQL rules out more, because a server can do more on its own:

- a table with row security or a rule, a partitioned, inherited, foreign or unlogged table
- a table whose rules or indexes call a function written for this database
- a column of a type that Mirno cannot show in full, such as an array, or a key of a type whose text does not name one row for certain
- a condition or a new value that calls a function outside the list of approved ones

MySQL rules out these as well:

- a table that InnoDB does not keep, because a change there cannot be undone
- a column of a type that Mirno cannot show in full, such as a `SET` or a binary one, or a key of a type whose text does not name one row for certain
- a value or a condition that the server would have to convert by a guess, such as a text used as a number. The server only warns about it when it reads, so any warning refuses the change
- a table with a restricted column, or one that either account may not read as a whole, see [triggers](#triggers-on-mysql)
- a value that uses a column which the same change sets before it. MySQL would take the new value there

MySQL can set a column such as `updated_at` on its own whenever a row changes. The review shows such a column with the others, and it gets the time of the preview.

## From draft to receipt

1. **Draft.** An agent, a paired program or a person writes a statement, or a person [edits cells](#editing-cells-in-a-result) in a result, fills in a new row or selects rows to delete. It is kept as text and nothing runs.
2. **Preview.** The review starts at once for a change that the person just asked for: edited cells, a new row, rows to delete, a statement of their own, a test or a revert. For a draft of an agent or a program the person starts it with **Review change**. How it goes on depends on the [environment](#where-a-change-is-reviewed). The SQL check takes the statement apart. Its conditions and new values are read on a read-only session, as a `SELECT`. What comes back is a change set: the exact key, old values and new values of every row, and a digest of each whole row. The proposed SQL is not used again.
3. **Approve once.** For production the review window shows the target, the rows, the old and new values, the recovery and the time left, and its button asks for a system dialog. Elsewhere the dialog comes at once. Only the dialog approves. It cannot be left out, because a window that shows text from a database or an agent must not be able to approve by itself. An answer that comes after the time is up does nothing, and Mirno says so. The service holds the change set in memory under the id of the preview. An approval takes it out, so it works once. After five minutes, or when the connection, its settings or its rules changed, it no longer works.
4. **Write.** A second connection is opened that can write. It exists for this one change. It locks the file or the rows, checks the identity of the database and the shape of the table again, compares every row with its digest, updates each row by its key, and reads each row back. Any difference undoes all of it.
5. **Record, then commit.** The way back and a pending receipt are written to Mirno's own encrypted file and forced to disk before the commit. If that fails, the change is rolled back.
6. **Receipt.** The commit is confirmed, was refused, or its outcome is unknown. The receipt is in the tab of the change. The review window closes by itself after a change was saved, and stays open for a test and for everything that went wrong.

## Where a change is reviewed

| Environment                              | Review window | System dialog |
| ---------------------------------------- | ------------- | ------------- |
| Production, and a connection without one | Yes           | Yes           |
| Local, Sandbox and a production dump     | No            | Yes           |

Without the window, **Review change** reads the rows and the system dialog asks right away, over the main window. A test on a dump that was started in the review window stays in that window. The dialog names the target, the first six rows with their old and new values, and any warning. The tab of the change lists every row. After a no, the tab keeps the rows and the button. If the change cannot be made, the tab says why and no dialog opens.

Mirno's service decides which way it is from the environment of the connection. The main window only asks for a review and cannot choose. In a browser during development there is no system dialog, so there every review has its page.

## Testing on a dump first

A change for production can be tried on a production dump: another connection of the project that is marked as one and holds the same kind of database. **Test on** and the name of the dump is in the review window, between Cancel and the approval, and in the main window with the change. It is not there when the project has no such dump.

A test is a proposal of its own with the same SQL. It looks up the rows of the dump, and it is reviewed, approved in the system dialog, written and reverted there like any other change. Then the person goes back to the change:

- Starting a test ends the preview of the change, also one that is still being looked up. So production is always looked at again before it can be approved.
- The review shows what came of the test, with the day of the dump. While a preview is shown, it also counts how many rows were the same with the same old values, had other old values, or are only on one side. The new values are not compared, because they follow from the old ones and a time stamp would always differ.
- None of this approves anything. A change can be approved without a test, and a test that went well still needs the review and the system dialog for production.

Before a test looks up its rows, Mirno asks both databases who they are. If the dump leads to the database that the change is meant for, also under another name or over a PostgreSQL server that follows it, the test is refused. If production cannot be asked, for example because it is disconnected, or was set up differently since the change was written, there is no test. An exact copy of a whole server can call itself the same as the original. Then Mirno cannot tell the two apart and refuses the test as well.

Mirno does not make a dump or bring it up to date. A tested dump keeps the change until it is reverted or restored.

## Editing cells in a result

A person can edit cells of a result with F2 or a double click. The edits stay in the window and are marked there. **Discard edits** drops them, and the database never hears of them. **Review change** makes one draft of all of them and opens its review. It goes through the same preview, approval and receipt as any other. Closing the tab or the window with edits is refused once. Running the query again shows new rows, and a line above them leads back to the version with the edits.

The window only says which cell of which result gets which text. The service does the rest:

- It takes the statement that gave the rows apart. The rows must come from one ordinary table, one row of the result for each row of the table. A join, a grouped or combined result and a value that the query works out cannot be edited, and Mirno says so.
- The result must show the whole primary key. The key says which row is meant, so it cannot be edited itself.
- It takes the key from the rows it kept, not from the window, and reads the definition of the table again before it writes the draft. When the result is no longer kept, the query has to run again. The edits stay in the window until then.
- It says which values a column takes, when the definition of the table lists them. The cell then opens a list instead of a field. See below.
- It writes one `UPDATE` with the new values as quoted text. NULL and an empty text are two different edits, each with a button of its own.

A cell opens a list when its column has fixed values:

| Column                               | Engines              | The list                                    |
| ------------------------------------ | -------------------- | ------------------------------------------- |
| Boolean                              | All                  | `true` and `false`                          |
| Enum                                 | PostgreSQL and MySQL | The members, in the order of the definition |
| With a check such as `status IN (…)` | All                  | The values of the check                     |

NULL is last in the list when the column can be NULL. Typing finds a value, and only a value of the list can be kept. A check that says anything more than a plain list gives no list, and the cell opens as an ordinary field. So does a check in MySQL with a quote or a backslash in one of its values, because MySQL gives it back in a form that can be read in two ways. The list helps with typing and is no rule of its own: the database still checks what is written. MySQL keeps a boolean as a `TINYINT(1)`, which also takes other numbers. Those need an `UPDATE` in a tab.

A result says at once when its table could not be changed anyway, for example because of a generated column. The rest is found in the review.

## Adding and deleting rows

Only on a connection marked Local. Everywhere else such a change is a proposal that can be copied, and the review says so. The brief keeps them away from production until they have safety tests of their own.

**Add row** above a result opens a form with a field for each column of the table. A column that is left empty is not in the statement, so the database fills it in, or it is NULL. An empty text is a value of its own, with a button. The form names the columns that need a value, and it stays open with what was typed until the row can be proposed.

**Delete row** is in the menu of a cell, for one row or all selected ones. Edited cells have to be reviewed or discarded first. Both are written as one statement, which a person can also write in a tab, and both go through the same preview, dialog and receipt as an update. In detail:

- The preview of a new row shows its values and names the columns that the database fills in, such as the next number of a key or the time of day. What they became is read back before the commit and kept for the way back.
- An `INSERT` names its columns and gives them with `VALUES`. One that takes its rows from a query is not offered.
- The preview of a deletion reads every column of the rows, also those the result did not show. A row with a binary value or one that is too long could not be put back exactly, so it is not deleted.
- A row that another row refers to is not deleted, whatever the table would do then. Rows that a cascade takes along would be in no review. For a row of the same table this shows only when the change is made, because both can be deleted together. Then nothing is written.
- A table with a restricted column keeps its rows. The way back would have to hold the value that nobody may see.
- A table with a trigger or a generated column is refused, as it is for an update.

**Revert** deletes the rows that were added, if they are still as they were made, or puts the deleted ones back with their old keys, if nobody used those since.

## Undoing

A receipt keeps the way back for seven days: a change set in the other direction. **Revert** makes a new proposal from it and opens its review. If a row is no longer as the change left it, nothing is written, and the conflict shows the row with the names of the columns that changed. For a change made before Mirno kept a mark for each column, it says only that another column changed. A person can delete the way back at any time. The receipt stays.

What is stored has a format number. A change from a version of Mirno that this one cannot read is left out of the list and kept in the file. It cannot be reverted until a version that knows its format is used.

A change of a column that was restricted since cannot be reverted, because the review would show its values. The rows that a conflict showed are deleted after the same seven days.

## When the outcome is unknown

If Mirno stops, or the database does not answer, between the record and the answer to the commit, the receipt says that the outcome is unknown. Mirno never tries again and never decides by itself. If the database is only slow, its late answer settles the receipt, and until then nobody can. **Check outcome** reads the rows and counts how many hold the new values and how many the old, or how many are there and how many are not. That is evidence, not proof, because someone else could have written the same values. A person decides, in a system dialog.

At the next start, a receipt that is still pending becomes unknown. A change that was being applied and has no receipt did not reach its commit, so it is reported as not made.

## Who can do what

| Surface             | Can                                                                                                                               | Cannot                                 |
| ------------------- | --------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------- |
| Agents and programs | Draft                                                                                                                             | Preview, approve, see receipts         |
| Main window         | Draft, edit cells, add and delete rows, start a test, discard, ask for a review, ask for a revert, an outcome check or a deletion | Approve                                |
| Review window       | Preview, start a test, ask for the system dialog                                                                                  | Approve, reach any other part of Mirno |
| System dialog       | Approve once, settle an unknown outcome, delete a way back                                                                        |                                        |

Changes are off when Mirno cannot keep its own file encrypted, because the way back could not be kept either.

## What the write connection may do

On SQLite an authorizer allows it to read, to begin and end a transaction, and to do the one thing of the change in its one table: update its columns, add rows or delete them. It refuses every other statement. Triggers and cascades are switched off in the engine as well, although such tables are refused before. Foreign keys are checked.

On PostgreSQL and MySQL the connection signs in with **another account** than the one that reads. The person adds it to the connection as the account for changes, and without it the connection only reads. Mirno signs in with it only to check the account and to make an approved change. No query of a person or an agent runs with it, and the reading account never writes.

- Its password is a secret of its own in the credential store. It belongs to that user on that server, so it has to be entered again when either changes.
- Each time it signs in, the server is asked what the account can do. It may read and update rows, and on a Local connection also add and delete them. It is refused when it can do more with rows than that, owns something, can create something, or has an administrative right. The setup window offers a script that makes an account with these rights, and no more. An account that can only update still works on Local, and a new row or a deletion then says which right is missing.
- Its one transaction locks the table against alterations and the rows against other writers. It sets the reviewed values by key, with one prepared statement. On PostgreSQL it checks rules that the table checks late before the commit.

It needs the main server. A copy that follows another server cannot be changed.

A reported commit is on the disk of the server. On PostgreSQL the connection asks for that itself. On MySQL only an administrator can set it, so Mirno reads the settings and offers no changes unless `innodb_flush_log_at_trx_commit` is 1 and, with a binary log, `sync_binlog` is 1.

Changes work only on the versions they were tested on, PostgreSQL 18 and MySQL 8.4. On another version the connection only reads and says so. See [what works](capabilities.md#versions).

### Triggers on MySQL

MySQL shows a trigger only to an account that could also create one, and such an account may do too much. The preview can therefore not see triggers. They are found when the change is written, and then all of it is undone:

1. Before anything is written, the server plans the update and takes its locks. They name every table that a trigger could write to. A table that the review did not mention, and that no visible foreign key leads to, stops the change.
2. The server counts the rows it writes for the connection. The count must be the number of reviewed rows.
3. Each row is read back and must be as reviewed. This finds a trigger that changes the row in another way.

The third check only works for columns that can be read, and the first two do not notice a trigger that sets a column of its own row. So both accounts must have the right to read the table as a whole. A right on single columns is not enough, even when it names all of them. This is why a table with a restricted column can be read on MySQL but not changed.

A trigger that leaves the reviewed values as they are does not stop the change.

## Limits

- Another program can change the rows between the preview and the approval. That is found and reported as a conflict, never overwritten.
- The system dialog names the target and the number of rows, and shows the first six rows. For more rows the review window, or the tab of the change, lists all of them.
- A value is shown as it is. Characters that cannot be seen are written as escapes, and long values are shown from where they differ.
- After a change, any alteration of the table, also a new column, ends its revert and the outcome check. The old values are then no longer comparable with whole rows.
- An edit that was made and taken back in between is not noticed. The rows are then as they were reviewed.
- On PostgreSQL, columns that the reading account may not read are not compared. An edit of such a column in between is not noticed. The change does not touch it.
- A test shows what happened on the dump. Production can have other rows, triggers, rights and load, and it goes on changing.
- A MySQL server that follows another one has an identity of its own. If production is set up with the follower and the dump by mistake with the main server, Mirno does not notice that both have the same data. The review names the server and the database.
- A receipt proves what Mirno saw. It is not a backup. To go further back, restore one.
