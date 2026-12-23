import type { Outcome, ServiceError } from "@mirno/contracts";

/** A refusal the in-memory service answers with, the way the real one answers with an error. */
export class Failure extends Error {
  constructor(readonly detail: ServiceError) {
    super(detail.message);
  }
}

export const failureOutcome = (code: ServiceError["code"], message: string): Outcome => ({
  kind: "error",
  error: { code, message },
});

export const sleep = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));
