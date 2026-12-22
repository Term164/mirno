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

- Policy, found in review on 2026-12-22 and being fixed before anything uses it: whole-row references and `TABLE t` were not reported as reading every column; an unqualified table name could match a grant in another schema; table names were compared without regard to case.
- Also from review, same fix: `TABLE t` inside set operations escaped the table scope; `t.*` as a function argument and `NATURAL JOIN` escaped the column check; PostgreSQL `U&"..."` names were not decoded; a MySQL CTE could hide a table that differs only in case.
