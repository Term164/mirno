import type {
  Proposal,
  ProposalState,
  ReviewOutcome,
  ReviewRequest,
  ReviewSubject,
  ReviewTransport,
  ServiceError,
} from "@mirno/contracts";
import { fixture } from "./fixtures";

type Previewed = Extract<ProposalState, { kind: "previewed" }>;

export interface MemoryReviewOptions {
  /** Where the proposal is when the window opens. */
  state?: ProposalState;
  /** What looking the rows up finds. A preview when left out. */
  finds?: ProposalState;
  /** What the person does in the system dialog. */
  answer?: "approve" | "cancel";
  /** The service refuses the approval, and the proposal is in this state then. */
  refuses?: { error: ServiceError; state: ProposalState };
  /** How long the system dialog stays open. */
  dialog?: () => Promise<void>;
}

export interface MemoryReview extends ReviewTransport {
  readonly requests: ReviewRequest[];
}

function sample(): { subject: ReviewSubject; preview: Previewed } {
  const { seed } = fixture("preview");
  const proposal = seed.proposals![0]!;
  if (proposal.state.kind !== "previewed") throw new Error("The sample holds a preview.");
  const connection = seed.connections.find((c) => c.id === proposal.target.connectionId)!;
  const project = seed.projects.find((p) => p.id === proposal.target.projectId)!;
  return {
    subject: { projectName: project.name, connection, proposal, receipt: null },
    preview: proposal.state,
  };
}

/** The review surface in memory, with one change from the synthetic sample. */
export function createMemoryReview(options: MemoryReviewOptions = {}): MemoryReview {
  const { subject: base, preview } = sample();
  let subject: ReviewSubject = move(base, options.state ?? { kind: "draft" });
  let previews = 0;
  const requests: ReviewRequest[] = [];
  const ok = (response: Extract<ReviewOutcome, { kind: "ok" }>["response"]): ReviewOutcome => ({
    kind: "ok",
    response,
  });
  return {
    requests,
    async send(request) {
      requests.push(request);
      switch (request.kind) {
        case "loadReview":
          return ok({ kind: "loadReview", subject });
        case "preview":
          previews += 1;
          subject = move(base, options.finds ?? { ...preview, previewId: `prv_${previews}` });
          return ok({ kind: "preview", subject });
        case "askApproval": {
          await options.dialog?.();
          if (options.refuses) {
            subject = move(base, options.refuses.state);
            return { kind: "error", error: options.refuses.error };
          }
          const approved = options.answer !== "cancel";
          if (approved) {
            const receipt = fixture("receipt").seed.receipts![0]!;
            subject = {
              ...move(base, { kind: "committed", receiptId: receipt.id }),
              receipt,
            };
          }
          return ok({ kind: "askApproval", subject, approved });
        }
      }
    },
  };
}

function move(subject: ReviewSubject, state: ProposalState): ReviewSubject {
  const proposal: Proposal = { ...subject.proposal, state };
  return { ...subject, proposal };
}
