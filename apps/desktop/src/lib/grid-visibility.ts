/**
 * The grid describes a result, so it appears only once there is something to describe: loaded
 * rows. A query that is still running, or was cancelled before any row arrived, shows its notice
 * alone.
 */
export function showsGrid(result: { status: string; rows: { loadedCount: number } }): boolean {
  if (result.rows.loadedCount > 0) return true;
  return result.status === "ready" || result.status === "loading";
}
