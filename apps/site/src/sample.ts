/**
 * The question of the sample project and its answer, as the app gives them. The numbers are in
 * docs/fixtures.md, the words in crates/agents/src/simulator and the statement in its sql.rs.
 */

export const question = "Which country gained the most signups last week?";

export const weeks = { before: "7–13 Dec", after: "14–20 Dec" };

export const countries = [
  { name: "Slovenia", before: 48, after: 67 },
  { name: "Italy", before: 36, after: 41 },
  { name: "Austria", before: 24, after: 21 },
] as const;

export const sql = `WITH bounds(previous_start, last_start, last_end) AS (
  SELECT datetime(?), datetime(?), datetime(?)
)
SELECT COALESCE(a.country, 'Unknown') AS country,
       COUNT(CASE WHEN datetime(a.created_at) < b.last_start THEN 1 END) AS previous_week,
       COUNT(CASE WHEN datetime(a.created_at) >= b.last_start THEN 1 END) AS last_week,
       COUNT(CASE WHEN datetime(a.created_at) >= b.last_start THEN 1 END)
         - COUNT(CASE WHEN datetime(a.created_at) < b.last_start THEN 1 END) AS absolute_change
FROM accounts AS a
CROSS JOIN bounds AS b
WHERE a.deleted_at IS NULL
  AND a.is_test = 0
  AND datetime(a.created_at) >= b.previous_start
  AND datetime(a.created_at) < b.last_end
GROUP BY COALESCE(a.country, 'Unknown')
ORDER BY absolute_change DESC, country`;
