import { invoke } from "@tauri-apps/api/core";
import { toServiceError, type Outcome, type ServiceError } from "@mirno/contracts";

type ErrorOutcome = Extract<Outcome, { kind: "error" }>;

/** What a surface's host command answers: the id it was asked with and an outcome. */
interface HostAnswer {
  requestId: string;
  outcome: { kind: string };
}

/**
 * Sends one envelope to a host command. A command that rejects means the host cannot serve, for
 * example because startup failed, and comes back as an error outcome with a readable message.
 */
export async function invokeHost<Answer extends HostAnswer>(
  command: string,
  envelope: { requestId: string },
): Promise<Answer["outcome"] | ErrorOutcome> {
  try {
    const answer = await invoke<Answer>(command, { envelope });
    if (answer.requestId !== envelope.requestId) {
      return {
        kind: "error",
        error: { code: "INTERNAL", message: "The service answered a different request." },
      };
    }
    return answer.outcome;
  } catch (error) {
    return { kind: "error", error: hostError(error) };
  }
}

export function hostError(error: unknown): ServiceError {
  return toServiceError(error, "The app could not reach its service.");
}
