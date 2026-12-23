import type { Connection, NextAction } from "@mirno/contracts";
import type { NoticeAction } from "@mirno/views/plain";
import type { AppState } from "./state/app.svelte";
import type { QueryTab } from "./state/tabs.svelte";
import type { UiState } from "./state/ui.svelte";
import { NEXT_ACTION_LABELS } from "./next-actions";

export interface ResultActionContext {
  app: AppState;
  ui: UiState;
  tab: QueryTab;
  connection: Connection | null;
}

/** The buttons a failed run offers. Only the follow-ups the window can really do are listed. */
export function noticeActionsFor(
  { app, ui, tab, connection }: ResultActionContext,
  action: NextAction | undefined,
): NoticeAction[] {
  if (!action) return [];
  const label = NEXT_ACTION_LABELS[action];
  if (!label) return [];
  const make = (onclick: () => void): NoticeAction[] => [{ label, onclick }];
  switch (action) {
    case "retry":
    case "runAgain":
      return make(() =>
        tab.activeVersion
          ? void app.runner.runVersionAgain(tab, tab.activeVersion)
          : void app.runner.run(tab),
      );
    case "reconnect":
      return connection ? make(() => void app.connections.connect(connection.id)) : [];
    case "editSql":
      return make(() => tab.focus.request());
    case "fillBindings":
      return make(() => (tab.missingBindings = true));
    case "copyToCurrentRevision":
      return make(() => void app.queries.copyTabTo(tab, tab.connectionId));
    case "openProviderSetup":
      return make(() => ui.openSettings("providers"));
    default:
      return [];
  }
}
