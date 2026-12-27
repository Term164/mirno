# Backup and recovery

What Mirno keeps on the computer, how to back it up and put it back, and what to do when something is lost.

**Mirno does not back up your databases.** A receipt with **Revert** can undo one reviewed change for a limited time, when nobody has touched the rows since. For everything else you need the backups of the database itself. Make one before a change you could not repair by hand.

## What is where

| What                                                                         | Where                                                      | Readable by others                              |
| ---------------------------------------------------------------------------- | ---------------------------------------------------------- | ----------------------------------------------- |
| Conversations, SQL, saved queries, change proposals, receipts and ways back  | `mirno.sqlite3` in Mirno's folder                          | No, encrypted                                   |
| Names of projects, connections, databases, tables and columns, times, access | `mirno.sqlite3` in Mirno's folder                          | Yes, by whoever can read the file               |
| Passwords of databases, passphrases of SSH keys                              | Credential store of the system, entry `dev.mirno.desktop`  | No                                              |
| The key that opens the encrypted part                                        | Credential store, entry `dev.mirno.desktop`, `content-key` | No                                              |
| Pairings of programs                                                         | `link` in Mirno's folder                                   | Only by the same user. Treat it like a password |
| Place and size of the main window                                            | `window.json` in Mirno's folder                            | Yes, it holds only numbers                      |
| Rows of a result                                                             | Memory only                                                | Gone when Mirno closes                          |

On macOS the folder of an installed Mirno is `~/Library/Application Support/dev.mirno.desktop`, and the credential store is the Keychain. A Mirno that runs from its source with `pnpm dev:desktop` keeps its data apart: its folder ends in `local.mirno.desktop`, and its entries in the credential store are called `mirno`. On Windows the folder is `%APPDATA%\dev.mirno.desktop`, and the credential store is the Credential Manager. Linux uses the usual folder for app data, which has not been tried.

SQLite databases that you opened stay where they are. They are not in Mirno's folder.

The sample shop is the exception. Its file `sample-shop.sqlite` is in Mirno's folder while you have that connection. It holds made-up data only, and removing the connection deletes it.

## Make a backup

1. Quit Mirno. While it runs, the newest entries are in a second file, and a copy of the first one alone can miss them.
2. Copy the whole folder:

   ```sh
   cp -Rp ~/Library/Application\ Support/dev.mirno.desktop ~/mirno-backup
   ```

3. Keep the credential store as well, for example with a backup of the whole computer that includes the Keychain. Without the key, the encrypted part of the copy cannot be read by anyone, you included.

Keep the copy as carefully as the original. Whoever has the copy and the key can read all of it, ways back with old values included.

## Put it back

1. Quit Mirno.
2. Rename the present folder instead of deleting it.
3. Copy the backup to its place, under the original name.
4. Start Mirno.

What to expect:

- What was done after the backup is not there. A change that was made after it is still in the database, but its receipt and its way back are not in Mirno.
- Access that was granted to agents and programs has ended, as at every start.
- A password that was removed from the credential store since then has to be entered again.
- A way back that is older than its time is gone.

## When something is lost

### The key

If the key is gone or is another one, Mirno says **Earlier conversations cannot be read**. It has not deleted them. It put a copy of the file next to the new one, called `mirno-unreadable-` and the time, and started again with a new key. Projects and connections are still there.

If you can get the old key back, for example from a backup of the Keychain:

1. Quit Mirno and put the old `content-key` entry back.
2. Rename `mirno.sqlite3`, and `mirno.sqlite3-wal` and `mirno.sqlite3-shm` if they exist.
3. Rename the copy to `mirno.sqlite3` and start Mirno.

Without the old key there is no way to read the copy. Nobody else holds the key.

### The credential store cannot be used

Mirno says **Kept until you close Mirno**. New conversations stay in memory, what is in the file is left alone, and changes are off because their way back could not be kept. Unlock the credential store and start Mirno again.

### Another computer

Projects and connections come along with the folder. The encrypted part only opens when the credential store came along too. Otherwise Mirno does what it does for a lost key, and you enter the passwords again. Moving to another computer has not been tested.

### An older Mirno

A newer version can change the form of the file. An older one then refuses to open it and changes nothing. Install the newer version again, or put a backup from before the update back.

### Mirno stopped during a change

The next start shows the receipt as unknown, or reports that the change was not made. [What to do then](changes.md#when-the-outcome-is-unknown).

## Remove everything

Quit Mirno, delete its folder and the entries called `mirno` in the credential store. Afterwards drop the [accounts](accounts.md) on the servers. Copies in backups of the computer stay until those are deleted.
