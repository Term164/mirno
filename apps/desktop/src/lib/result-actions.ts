import { unknownKind, type Connection, type NextAction } from "@mirno/contracts";
import type { NoticeAction } from "@mirno/views/plain";
import type { NoticeEffect, NoticeSpec } from "./rules/result-state";
import type { AppState } from "./state/app.svelte";
import type { QueryTab } from "./state/tabs.svelte";
import type { UiState } from "./state/ui.svelte";
import { NEXT_ACTION_LABELS } from "./next-actions";

export interface ResultActionContext {
  app: Pick<AppState, "connections" | "runner" | "queries" | "proposals">;
  ui: Pick<UiState, "openSettings">;
  tab: QueryTab;
  connection: Connection | null;
}

/** What the window does for each effect. A new effect does not compile until it is done here. */
function perform(
  { app, ui, tab, connection }: ResultActionContext,
  effect: NoticeEffect,
): () => void {
  switch (effect.kind) {
    case "reconnect":
      return () => {
        if (connection) void app.connections.connect(connection.id);
      };
    case "run":
      return () => void app.runner.run(tab);
    case "runVersion":
      return () => void app.runner.runVersionAgain(tab, effect.version);
    case "runAgain":
      return () =>
        tab.activeVersion
          ? void app.runner.runVersionAgain(tab, tab.activeVersion)
          : void app.runner.run(tab);
    case "editSql":
      return () => tab.sqlView.open();
    case "proposeChange":
      return () => void app.proposals.propose(tab);
    case "fillBindings":
      return () => (tab.missingBindings = true);
    case "copyToCurrentRevision":
      return () => void app.queries.copyTabTo(tab, tab.connectionId);
    case "openProviderSetup":
      return () => ui.openSettings("providers");
    default:
      return unknownKind(effect, () => undefined, "notice effect");
  }
}

/** The follow-ups the window can do. The label of each is in `NEXT_ACTION_LABELS`. */
const FOLLOW_UPS: Partial<Record<NextAction, NoticeEffect>> = {
  retry: { kind: "runAgain" },
  runAgain: { kind: "runAgain" },
  reconnect: { kind: "reconnect" },
  editSql: { kind: "editSql" },
  fillBindings: { kind: "fillBindings" },
  copyToCurrentRevision: { kind: "copyToCurrentRevision" },
  openProviderSetup: { kind: "openProviderSetup" },
};

/** The buttons a failed run offers. Only the follow-ups the window can really do are listed. */
export function noticeActionsFor(
  context: ResultActionContext,
  action: NextAction | undefined,
): NoticeAction[] {
  const effect = action && FOLLOW_UPS[action];
  const label = action && NEXT_ACTION_LABELS[action];
  if (!effect || !label) return [];
  if (effect.kind === "reconnect" && !context.connection) return [];
  return [{ label, onclick: perform(context, effect) }];
}

/** The buttons of a notice: its own, then the follow-up the service suggested. */
export function noticeButtonsFor(context: ResultActionContext, spec: NoticeSpec): NoticeAction[] {
  const own = spec.buttons.map(({ label, effect, disabled }): NoticeAction => {
    if (disabled === null) return { label, onclick: perform(context, effect) };
    return { label, onclick: () => undefined, disabled: true, reason: disabled };
  });
  return [...own, ...noticeActionsFor(context, spec.followUp)];
}
