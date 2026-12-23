import type { ProposalState } from "@mirno/contracts";

/** Whole seconds left before a preview expires, never below zero. */
export function secondsUntil(expiresAt: string, now: number): number {
  return Math.max(0, Math.floor((Date.parse(expiresAt) - now) / 1000));
}

const EXPIRED: ProposalState = { kind: "expired" };

/** A preview whose time is over cannot be approved, whether or not the service has said so yet. */
export function stateAt(state: ProposalState, now: number): ProposalState {
  const over = state.kind === "previewed" && secondsUntil(state.expiresAt, now) === 0;
  return over ? EXPIRED : state;
}
