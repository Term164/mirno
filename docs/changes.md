# Changing data

How a proposed change becomes a change in a database, and how it is undone. This is the recovery contract of the [brief](spec/implementation-brief.md) as it is built. It works on SQLite and PostgreSQL. MySQL says why it cannot do it yet.

## What can be changed

One `UPDATE` of ordinary columns in one table that has a primary key, on at most 100 rows. Everything else can be proposed and copied, but not applied, and the review says why:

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

## From draft to receipt

1. **Draft.** An agent, a paired program or a person writes an `UPDATE`. It is kept as text and nothing runs.
2. **Preview.** The person opens the review window. The SQL check takes the statement apart. Its conditions and new values are read on a read-only session, as a `SELECT`. What comes back is a change set: the exact key, old values and new values of every row, and a digest of each whole row. The proposed SQL is not used again.
3. **Approve once.** The review window shows the target, the rows, the old and new values, the recovery and the time left. Its button asks for a system dialog, and only that dialog approves. The service holds the change set in memory under the id of the preview. An approval takes it out, so it works once. After five minutes, or when the connection, its settings or its rules changed, it no longer works.
4. **Write.** A second connection is opened that can write. It exists for this one change. It locks the file or the rows, checks the identity of the database and the shape of the table again, compares every row with its digest, updates each row by its key, and reads each row back. Any difference undoes all of it.
5. **Record, then commit.** The way back and a pending receipt are written to Mirno's own encrypted file and forced to disk before the commit. If that fails, the change is rolled back.
6. **Receipt.** The commit is confirmed, was refused, or its outcome is unknown.

## Undoing

A receipt keeps the way back for seven days: the same kind of change set, in the other direction. **Revert** makes a new proposal from it, which needs its own review. If a row is no longer as the change left it, nothing is written and the conflict is shown. A person can delete the way back at any time. The receipt stays.

## When the outcome is unknown

If Mirno stops, or the database does not answer, between the record and the answer to the commit, the receipt says that the outcome is unknown. Mirno never tries again and never decides by itself. If the database is only slow, its late answer settles the receipt, and until then nobody can. **Check outcome** reads the rows and counts how many hold the new values and how many the old. That is evidence, not proof, because someone else could have written the same values. A person decides, in a system dialog.

At the next start, a receipt that is still pending becomes unknown. A change that was being applied and has no receipt did not reach its commit, so it is reported as not made.

## Who can do what

| Surface             | Can                                                                               | Cannot                                 |
| ------------------- | --------------------------------------------------------------------------------- | -------------------------------------- |
| Agents and programs | Draft                                                                             | Preview, approve, see receipts         |
| Main window         | Draft, discard, open the review, ask for a revert, an outcome check or a deletion | Approve                                |
| Review window       | Preview, ask for the system dialog                                                | Approve, reach any other part of Mirno |
| System dialog       | Approve once, settle an unknown outcome, delete a way back                        |                                        |

Changes are off when Mirno cannot keep its own file encrypted, because the way back could not be kept either.

## What the write connection may do

On SQLite an authorizer allows it to read, to begin and end a transaction, and to update the columns of the change in its one table. It refuses every other statement. Triggers and cascades are switched off in the engine as well, although such tables are refused before. Foreign keys are checked.

On PostgreSQL the connection signs in with **another account** than the one that reads. The person adds it to the connection as the account for changes, and without it the connection only reads. Mirno signs in with it only to check the account and to make an approved change. No query of a person or an agent runs with it, and the reading account never writes.

- Its password is a secret of its own in the credential store. It belongs to that user on that server, so it has to be entered again when either changes.
- Each time it signs in, the server is asked what the account can do. It may read and update rows. It is refused when it can insert or delete rows, owns something, can create something, or has an administrative right. The setup window offers a script that makes an account with the right to read and update, and no more.
- Its one transaction locks the table against alterations and the rows against other writers. It sets the reviewed values by key, with one prepared statement, and checks rules that the table checks late before the commit.
- The server reports the commit only once it is on its disk, also when the account is set up otherwise.

It needs the main server. A copy that follows another server cannot be changed.

## Limits

- Another program can change the rows between the preview and the approval. That is found and reported as a conflict, never overwritten.
- The system dialog names the target and the number of rows, and shows the first six rows. For more rows the review window is the only place that lists all of them.
- A value is shown as it is. Characters that cannot be seen are written as escapes, and long values are shown from where they differ.
- After a change, any alteration of the table, also a new column, ends its revert and the outcome check. The old values are then no longer comparable with whole rows.
- An edit that was made and taken back in between is not noticed. The rows are then as they were reviewed.
- On PostgreSQL, columns that the reading account may not read are not compared. An edit of such a column in between is not noticed. The change does not touch it.
- A receipt proves what Mirno saw. It is not a backup. To go further back, restore one.
