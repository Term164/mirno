import type { ArtifactId, ArtifactVersion } from "@mirno/contracts";
import type { AppState } from "./state/app.svelte";
import type { QueryTab } from "./state/tabs.svelte";

/**
 * Takes a statement of the agent into the editor of a tab and runs it there. The tab that the
 * agent made for it goes away, unless it was looked at. It can be opened again from its thread.
 */
export async function useQueryHere(
  app: AppState,
  tab: QueryTab,
  { sql, params }: Pick<ArtifactVersion, "sql" | "params">,
  from: ArtifactId,
): Promise<void> {
  if (tab.busy) return;
  tab.replaceStatement(tab.askedSql, sql, params);
  const made = app.tabs.queryTabs().find((t) => t.artifactId === from && t.unseen);
  if (made) void app.queries.closeTab(made.id, "app");
  await app.runner.run(tab, { sql, params });
}
