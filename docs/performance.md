# Performance

Measured with `pnpm measure` on a release build (`pnpm build:release`), on macOS only. The numbers belong to the computer named here and to the day they were taken. They are not a promise for another one.

**Reference computer:** MacBook Pro (Mac16,8), Apple M4 Pro, 24 GB of memory, macOS 27.3. Measured on 2026-12-24.

| What                                 | Goal          | Measured                                                                                                   |
| ------------------------------------ | ------------- | ---------------------------------------------------------------------------------------------------------- |
| Start to a filled window             | Under 2 s     | Median 0.49 s, slowest 0.68 s of 5                                                                         |
| Memory at rest, with the web engine  | Under 150 MiB | 125 MiB in four processes. During the start the peaks of the four add up to 281 MiB                        |
| Scrolling one million rows           | 60 Hz         | 60 Hz. None of 481 frames was late, and 26 rows were in the page                                           |
| First page of a result               | None set      | Median 1.1 ms, slowest 3.5 ms of 10                                                                        |
| 50,000 rows, the most a run may keep | None set      | Median 86 ms, slowest 99 ms of 10                                                                          |
| Stopping a running query             | None set      | Median 0.4 ms, slowest 0.4 ms of 10                                                                        |
| Peak memory of the service           | Bounded       | 178 MiB after 10 results of 50,000 rows, and 179 MiB after 40, so it does not grow with the number of runs |
| Size of the app                      | None set      | 49 MiB, or 18 MiB as a zip archive. As a disk image it was 18 MiB on 2026-12-27                            |

## Where the memory goes

An empty page of the same size in the web engine of macOS takes 71 MiB, with the program around it. 19 MiB of that is the picture of the window. The rest is Mirno.

- The chart library is loaded with the first chart, not with the window. Before that change the app took 134 MiB. A build stops when something loads it earlier.
- The windows for connections and for the review load only their own code.
- Only the tab that is open is kept in the page.

## What the numbers leave out

- The app had been started before on the same day, so macOS had its files in memory already. The first start after the computer was switched on has not been measured, and the goal is about that one.
- The first start of a new build that is not signed waits for a person: macOS asks whether it may use the Keychain. That time is not in the table.
- Memory is read 25 seconds after the window is filled. The web engine gives back about 15 MiB in the first 20 seconds.
- First page, reading and stopping are measured in the service on a SQLite file, without the window. A PostgreSQL or MySQL server adds its own time and the network. That has not been measured.
- "Memory" is what macOS counts against the processes of Mirno. Pages shared with other programs are left out. An agent that runs beside Mirno is not part of it.
- Scrolling is measured with the shared table in a small window on the web engine of macOS, not inside the app itself.
- Nothing has been measured on Windows or Linux.
