import type {
  DumpTest,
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
  /** What else the subject says. */
  subject?: Partial<ReviewSubject>;
  /** What the person does in the system dialog. */
  answer?: "approve" | "cancel";
  /** The service refuses the approval, and the proposal is in this state then. */
  refuses?: { error: ServiceError; state: ProposalState };
  /** What the service says to a test on a dump, when it refuses or takes its time. */
  testing?: () => Promise<ServiceError | null>;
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
    subject: {
      projectName: project.name,
      connection,
      proposal,
      receipt: null,
      dumps: seed.connections.filter((c) => c.id === "con_lumen_dump"),
      tests: [],
      meantFor: null,
    },
    preview: proposal.state,
  };
}

/** A test of the sample change that was saved on the dump. */
export function sampleTest(over: Partial<DumpTest> = {}): DumpTest {
  const { proposal, dumps } = sample().subject;
  const dump = dumps[0]!;
  const receipt = { ...fixture("receipt").seed.receipts![0]!, revertedBy: null };
  return {
    proposal: {
      ...proposal,
      id: "prp_test",
      target: { ...proposal.target, connectionId: dump.id, database: dump.database },
      title: `Test: ${proposal.title}`,
      testOf: { proposalId: proposal.id, snapshotAt: dump.snapshotAt ?? null },
      state: { kind: "committed", receiptId: receipt.id },
    },
    receipt,
    connectionName: dump.name,
    compared: { same: 3, otherValues: 0, onlyHere: 0, onlyInTest: 0 },
    ...over,
  };
}

/** The review surface in memory, with one change from the synthetic sample. */
export function createMemoryReview(options: MemoryReviewOptions = {}): MemoryReview {
  const { subject, preview } = sample();
  const base = { ...subject, ...options.subject };
  let current: ReviewSubject = move(base, options.state ?? { kind: "draft" });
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
          return ok({ kind: "loadReview", subject: current });
        case "preview":
          previews += 1;
          current = move(base, options.finds ?? { ...preview, previewId: `prv_${previews}` });
          return ok({ kind: "preview", subject: current });
        case "testOnDump": {
          const error = await options.testing?.();
          if (error) return { kind: "error", error };
          return ok({ kind: "testOnDump", proposalId: "prp_test" });
        }
        case "askApproval": {
          await options.dialog?.();
          if (options.refuses) {
            current = move(base, options.refuses.state);
            return { kind: "error", error: options.refuses.error };
          }
          const approved = options.answer !== "cancel";
          if (approved) {
            const receipt = fixture("receipt").seed.receipts![0]!;
            current = {
              ...move(base, { kind: "committed", receiptId: receipt.id }),
              receipt,
            };
          }
          return ok({ kind: "askApproval", subject: current, approved });
        }
      }
    },
  };
}

function move(subject: ReviewSubject, state: ProposalState): ReviewSubject {
  const proposal: Proposal = { ...subject.proposal, state };
  return { ...subject, proposal };
}
