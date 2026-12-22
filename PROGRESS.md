# Progress

Updated 2026-12-22.

| Milestone              | State       |
| ---------------------- | ----------- |
| M0 · Risk checks       | In progress |
| M1 · Vertical slice    | In progress |
| M2 · Database parity   | Not started |
| M3 · Live integrations | Not started |
| M4 · Recovery          | Not started |
| M5 · Release candidate | Not started |

## Known gaps

- PostgreSQL and MySQL stay unavailable until M2. Their sessions must pin `standard_conforming_strings = on` and a known `sql_mode`, and refuse a system schema as the default database, because the classifier assumes all three.
- The classifier refuses some harmless PostgreSQL queries: when a column shares its name with a table or alias in the same statement, it is treated as reading the whole row.
- SQLite identity checks do not notice an in-place overwrite that keeps the same file and header.
- Windows code paths have not been run on Windows.
- The native access dialog has not been seen on screen on any platform. Its text and consent rule are unit-tested. On Linux, Enter presses Allow because Allow has the default focus.
- An external client is not tied to a project yet. Without a grant it can list the names, environments and database types of every connection, and draft a proposal against any of them. It cannot read data. No external client can connect until pairing arrives in M3, and pairing must bind it to a project.
- SQLite's 512 MiB memory cap covers the whole process, including Mirno's own metadata file. One heavy query can take most of it, so other queries can fail while it runs. Audit records and result summaries wait for memory and try again; other metadata writes report the error. A cap per query needs a separate process.
- On PostgreSQL the SQL check refuses `lpad`, `rpad`, `format` and `printf`, because one call can build a gigabyte. M2 should allow them within a limit, since people use them in ordinary reports.
- A qualified PostgreSQL column that shares a function's name, such as `orders.date`, and a SQLite column called `rank` both count as reading the whole row. This refuses a query only when the grant denies a column.
