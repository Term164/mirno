import {
  requestOf,
  toServiceError,
  type ConnectionId,
  type PreviewId,
  type ProposalId,
  type ReviewRequest,
  type ReviewRequestKind,
  type ReviewRequestOf,
  type ReviewResponseOf,
  type ReviewSubject,
  type ReviewTransport,
  type ServiceError,
} from "@mirno/contracts";
import { secondsLeft } from "../rules/preview";
import { Clock } from "../state/clock.svelte";

/**
 * What the review window shows and asks. It can look at one change, fetch current values and ask
 * for a system dialog. It cannot approve, and it sends no request a second time by itself.
 */
export class ReviewState {
  readonly #transport: ReviewTransport;
  readonly #proposalId: ProposalId;
  readonly #stopLink: (() => void) | undefined;
  readonly clock = new Clock();
  subject = $state.raw<ReviewSubject | null>(null);
  /** Why the last request did not work. */
  failure = $state.raw<ServiceError | null>(null);
  busy = $state<ReviewRequestKind | null>(null);
  /** The person said no in the system dialog. */
  declined = $state(false);
  linkUp = $state(true);

  constructor(transport: ReviewTransport, proposalId: ProposalId) {
    this.#transport = transport;
    this.#proposalId = proposalId;
    this.#stopLink = transport.onLink?.((up) => (this.linkUp = up));
    this.clock.start();
  }

  dispose(): void {
    this.clock.stop();
    this.#stopLink?.();
    this.#transport.close?.();
  }

  /** Null while no preview is shown. */
  get secondsRemaining(): number | null {
    return secondsLeft(this.subject?.proposal.state, this.clock.now);
  }

  /** The change is in the database for certain. An unknown outcome is not. */
  get saved(): boolean {
    return this.subject?.proposal.state.kind === "committed";
  }

  /** Shows the proposal. A draft was opened to be reviewed, so its rows are looked up at once. */
  async load(): Promise<void> {
    await this.#show("loadReview");
    if (this.subject?.proposal.state.kind === "draft") await this.preview();
  }

  async preview(): Promise<void> {
    await this.#show("preview");
  }

  async askApproval(previewId: PreviewId): Promise<void> {
    if (this.busy) return;
    this.busy = "askApproval";
    this.failure = null;
    this.declined = false;
    try {
      const answer = await this.#request({
        kind: "askApproval",
        proposalId: this.#proposalId,
        previewId,
      });
      this.subject = answer.subject;
      this.declined = !answer.approved;
    } catch (error) {
      const failure = toServiceError(error);
      // The proposal says what happened, for example that the preview is over.
      await this.#reload();
      this.failure = failure;
    } finally {
      this.busy = null;
    }
  }

  /**
   * Drafts the change for a production dump and says which proposal that is. The preview shown
   * here is over then, so nothing can be asked until the window has moved on to the test.
   */
  async testOnDump(connectionId: ConnectionId): Promise<ProposalId | null> {
    if (this.busy) return null;
    this.busy = "testOnDump";
    this.failure = null;
    this.declined = false;
    try {
      const proposalId = this.#proposalId;
      return (await this.#request({ kind: "testOnDump", proposalId, connectionId })).proposalId;
    } catch (error) {
      this.failure = toServiceError(error);
      this.busy = null;
      return null;
    }
  }

  async #show(kind: "loadReview" | "preview"): Promise<void> {
    if (this.busy) return;
    this.busy = kind;
    this.failure = null;
    this.declined = false;
    try {
      this.subject = (await this.#request({ kind, proposalId: this.#proposalId })).subject;
    } catch (error) {
      this.failure = toServiceError(error);
    } finally {
      this.busy = null;
    }
  }

  async #reload(): Promise<void> {
    try {
      const { subject } = await this.#request({ kind: "loadReview", proposalId: this.#proposalId });
      this.subject = subject;
    } catch {
      // What is shown may be out of date, so it is not shown.
      this.subject = null;
    }
  }

  async #request<K extends ReviewRequestKind>(
    request: ReviewRequestOf<K>,
  ): Promise<ReviewResponseOf<K>> {
    const response = await requestOf((r) => this.#transport.send(r), request as ReviewRequest);
    return response as ReviewResponseOf<K>;
  }
}
