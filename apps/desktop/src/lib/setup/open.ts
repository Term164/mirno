import type { ConnectionId, ProjectId } from "@mirno/contracts";
import { insideTauri } from "../transport/shared";

export interface SetupAddressTarget {
  projectId: ProjectId | null;
  connectionId: ConnectionId | null;
}

/** The page address of the setup window: the app's own page plus its surface and target. */
export function setupAddress(target: SetupAddressTarget, base: string): string {
  const url = new URL(base);
  url.search = "";
  url.hash = "";
  url.searchParams.set("surface", "setup");
  if (target.projectId) url.searchParams.set("projectId", target.projectId);
  if (target.connectionId) url.searchParams.set("connectionId", target.connectionId);
  return url.toString();
}

/**
 * Shows the setup window after the service said yes to `openSetup`. On the desktop the host has
 * already opened it. In the browser the page opens the address itself, in one named tab that is
 * reused. Returns false when the browser blocked the tab.
 */
export function openSetupPage(target: SetupAddressTarget): boolean {
  if (insideTauri()) return true;
  return window.open(setupAddress(target, location.href), "mirno-setup") !== null;
}
