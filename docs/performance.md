# Performance

Measured with `pnpm measure` on a release build (`pnpm build:release`), on macOS only. The numbers belong to the computer named here and to the day they were taken. They are not a promise for another one.

**Reference computer:** MacBook Pro (Mac16,8), Apple M4 Pro, 24 GB of memory, macOS 27.3. Measured on 2026-12-24.

| What                                 | Goal          | Measured                                                                                                   |
| ------------------------------------ | ------------- | ---------------------------------------------------------------------------------------------------------- |
| Start to a filled window             | Under 2 s     | Not measured yet                                                                                           |
| Memory at rest, with the web engine  | Under 150 MiB | About 141 MiB in four processes, read once by hand                                                         |
| Scrolling one million rows           | 60 Hz         | Not measured yet                                                                                           |
| First page of a result               | None set      | Median 1.1 ms, slowest 3.5 ms of 10                                                                        |
| 50,000 rows, the most a run may keep | None set      | Median 86 ms, slowest 99 ms of 10                                                                          |
| Stopping a running query             | None set      | Median 0.4 ms, slowest 0.4 ms of 10                                                                        |
| Peak memory of the service           | Bounded       | 178 MiB after 10 results of 50,000 rows, and 179 MiB after 40, so it does not grow with the number of runs |
| Size of the app                      | None set      | 50 MiB, not packed                                                                                         |

## What the numbers leave out

- First page, reading and stopping are measured in the service on a SQLite file, without the window. A PostgreSQL or MySQL server adds its own time and the network. That has not been measured.
- "Memory" is what macOS counts against the processes of Mirno. Pages shared with other programs are left out. An agent that runs beside Mirno is not part of it.
- Scrolling is measured with the shared table in a small window on the web engine of macOS, not inside the app itself.
- Nothing has been measured on Windows or Linux.
