import {
  envelopeOf,
  type ReviewOutcome,
  type ReviewRequest,
  type ReviewResponseEnvelope,
  type ReviewTransport,
} from "@mirno/contracts";
import { invokeHost } from "./host";

/** The review window's command for the service is `review_request`. */
export function createTauriReviewTransport(): ReviewTransport {
  return {
    send(request: ReviewRequest): Promise<ReviewOutcome> {
      return invokeHost<ReviewResponseEnvelope>("review_request", envelopeOf(request));
    },
  };
}
