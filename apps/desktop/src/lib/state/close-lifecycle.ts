/**
 * Closing a query tab saves its last edit first. When that fails the tab stays, and asking again
 * drops the change, so a tab can always be closed.
 */
export type CloseState = "open" | "saving" | "refused";

export type CloseEvent =
  /** The person asked to close the tab. */
  | "request"
  /** The last edit was stored. */
  | "saved"
  /** The last edit could not be stored. */
  | "failed"
  /** The person typed again after a refusal. */
  | "edited";

/** What the caller does next. `ignore` means a close is already on its way. */
export type CloseAction = "save" | "close" | "ignore" | "none";

export interface CloseStep {
  state: CloseState;
  action: CloseAction;
}

export function nextClose(state: CloseState, event: CloseEvent): CloseStep {
  switch (event) {
    case "request":
      if (state === "open") return { state: "saving", action: "save" };
      if (state === "saving") return { state, action: "ignore" };
      return { state, action: "close" };
    case "saved":
      return state === "saving" ? { state: "open", action: "close" } : { state, action: "none" };
    case "failed":
      return { state: "refused", action: "none" };
    case "edited":
      return { state: state === "refused" ? "open" : state, action: "none" };
  }
}
