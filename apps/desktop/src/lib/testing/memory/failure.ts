import type { Connection, Outcome, ServiceError } from "@mirno/contracts";

/** A refusal the in-memory service answers with, the way the real one answers with an error. */
export class Failure extends Error {
  constructor(readonly detail: ServiceError) {
    super(detail.message);
  }
}

/** The refusal for something that is not there, worded the way the service words it. */
export const notFound = (what: string): Failure =>
  new Failure({ code: "NOT_FOUND", message: `That ${what} does not exist.` });

export const failureOutcome = (code: ServiceError["code"], message: string): Outcome => ({
  kind: "error",
  error: { code, message },
});

export const sleep = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

export const disconnected = (connection: Connection): ServiceError => ({
  code: "DISCONNECTED",
  message: `${connection.name} is disconnected.`,
  nextAction: "reconnect",
});
