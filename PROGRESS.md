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

- Grants compare table names without regard to case. PostgreSQL can hold both `"Users"` and `users`, so M2 must resolve references against the catalog before authorizing. Until then PostgreSQL stays unavailable.
