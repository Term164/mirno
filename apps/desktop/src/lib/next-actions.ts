import type { NextAction } from "@mirno/contracts";

/** Plain label for a safe follow-up. Only actions the window can really perform are offered. */
export const NEXT_ACTION_LABELS: Partial<Record<NextAction, string>> = {
  retry: "Try again",
  reconnect: "Reconnect",
  runAgain: "Run again",
  editSql: "Edit SQL",
  fillBindings: "Fill parameters",
  copyToCurrentRevision: "Copy to current revision",
  openProviderSetup: "Open provider setup",
  refreshPreview: "Refresh preview",
};
