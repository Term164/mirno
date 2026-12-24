import type { ProposalState } from "@mirno/contracts";

/** Whole seconds left before a preview expires, never below zero. */
export function secondsUntil(expiresAt: string, now: number): number {
  return Math.max(0, Math.floor((Date.parse(expiresAt) - now) / 1000));
}

/** Seconds left of a shown preview, or null while the state is not one. */
export function secondsLeft(state: ProposalState | undefined, now: number): number | null {
  return state?.kind === "previewed" ? secondsUntil(state.expiresAt, now) : null;
}

const EXPIRED: ProposalState = { kind: "expired" };

/** A preview whose time is over cannot be approved, whether or not the service has said so yet. */
export function stateAt(state: ProposalState, now: number): ProposalState {
  const over = state.kind === "previewed" && secondsUntil(state.expiresAt, now) === 0;
  return over ? EXPIRED : state;
}
