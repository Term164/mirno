/**
 * The browser bridge is for development and the e2e build only. These conditions are replaced at
 * build time, so a production build drops the branch that uses it and never emits the bridge code.
 */
export const bridgeAllowed = import.meta.env.DEV || import.meta.env.MODE === "e2e";

/** The error for a page that is neither inside the desktop app nor allowed to use the bridge. */
export function desktopRequired(): Error {
  return new Error("Mirno must run inside its desktop app.");
}
