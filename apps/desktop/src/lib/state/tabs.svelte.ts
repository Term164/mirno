import type {
  Artifact,
  ArtifactId,
  ArtifactVersion,
  Connection,
  ConnectionId,
  Dialect,
  ExplainPlan,
  Proposal,
  ProposalId,
  QueryId,
  QueryParam,
  ResultView,
  ServiceError,
} from "@mirno/contracts";
import { toServiceError } from "@mirno/contracts";
import { editedText, type EditedCell } from "@mirno/views";
import { SvelteMap } from "svelte/reactivity";
import { announcer } from "../announce.svelte";
import { FocusSignal } from "../focus.svelte";
import { bindingsFor } from "../params";
import { parametersAt, writeAt, type Caret, type LocatedStatement } from "../statements";
import { nextClose, type CloseAction, type CloseEvent, type CloseState } from "./close-lifecycle";
import { listOf } from "../text";
import type { EditorDocument } from "./editor.svelte";
import type { ResultSet } from "./results.svelte";
import { IDLE, isBusy, nextRun, queryOf, type RunEvent, type RunState } from "./run-lifecycle";

export type TabKind = Tab["kind"];

/** What a tab learns from the window to describe itself. */
export interface TabLookup {
  connection(id: ConnectionId): Connection | null;
  proposal(id: ProposalId): Proposal | null;
}

/** What happens to an open tab when a connection is removed. */
export type TabFate = "close" | "keep" | "unaffected";

/** How a request to close a tab ended. `kept` means the tab stays, and says why. */
export type CloseOutcome = "closed" | "kept" | "ignored";

/**
 * What differs between kinds of tab. A new kind implements this, joins `Tab`, and gets a view in
 * `components/tab-views.ts`. The window asks `kind` only for work that belongs to one kind, such as
 * what happens to a query tab's artifact and run after it is closed.
 */
export interface TabBase {
  readonly kind: TabKind;
  readonly id: string;
  /** "SQL", for the tab's tooltip. */
  readonly typeLabel: string;
  /** Whether the person can rename it. Only then does `rename` exist. */
  readonly renamable: boolean;
  /** Whether something is running in it. */
  readonly busy: boolean;
  /** The artifact the tab shows, if it shows one. */
  readonly artifactId: ArtifactId | null;
  label(lookup: TabLookup): string;
  /** The connection whose target the tab shows. */
  connectionOf(lookup: TabLookup): ConnectionId | null;
  connectionRemoved(gone: Connection): TabFate;
  /** Asks the tab to close. A tab with something to save first may refuse. */
  requestClose(): Promise<CloseOutcome>;
}

export type ExplainState =
  | { status: "idle" }
  | { status: "loading" }
  | { status: "ready"; plan: ExplainPlan; sql: string }
  | { status: "error"; error: ServiceError };

/** A durable SQL tab. Its target is fixed by the artifact and never follows the project default. */
export class QueryTab implements TabBase {
  readonly kind = "query" as const;
  readonly typeLabel = "SQL";
  readonly renamable = true as const;
  readonly id: string;
  artifact = $state.raw<Artifact>() as Artifact;
  /** Everything typed in this tab. */
  readonly editor: EditorDocument;
  view = $state<ResultView>("table");
  /** Set once the person picks a view, so a newer version never overrides it. */
  #viewChosen = false;
  activeVersion = $state<number | null>(null);
  readonly results = new SvelteMap<number, ResultSet>();
  /** Where the run is. Changed only through `advanceRun`. */
  runState = $state.raw<RunState>(IDLE);
  runError = $state.raw<ServiceError | null>(null);
  explain = $state.raw<ExplainState>({ status: "idle" });
  sqlOpen = $state(false);
  /** Set when a run was blocked by missing parameter values. */
  missingBindings = $state(false);
  /** Closing saves the text first. When that fails, closing again drops it. */
  closeState = $state<CloseState>("open");
  /** The edited cells that kept the tab open, and the sentence that says so. */
  #refusedOver = $state.raw<{ message: string; edits: readonly EditedCell[] } | null>(null);
  /** Caret position in the editor, as a UTF-16 index. */
  cursor = $state(0);
  /** Selection in the editor, as UTF-16 indexes. Equal when nothing is selected. */
  selectionFrom = $state(0);
  selectionTo = $state(0);
  /** Asks the editor to take focus. */
  readonly focus = new FocusSignal();
  /** Set when the person removed the connection this tab used. The SQL stays, nothing can run. */
  removed = $state.raw<{ name: string; dialect: Dialect } | null>(null);

  constructor(artifact: Artifact, editor: EditorDocument) {
    this.id = artifact.id;
    this.artifact = artifact;
    this.editor = editor;
    this.activeVersion = artifact.versions.at(-1)?.version ?? null;
    if (this.active?.chart) this.view = "chart";
  }

  get sql(): string {
    return this.editor.text;
  }

  get params(): QueryParam[] {
    return this.editor.params;
  }

  get statements(): readonly LocatedStatement[] {
    return this.editor.statements;
  }

  get saveError(): ServiceError | null {
    return this.editor.saveError;
  }

  get artifactId(): ArtifactId {
    return this.artifact.id;
  }

  get connectionId(): ConnectionId {
    return this.artifact.target.connectionId;
  }

  get title(): string {
    return this.artifact.title;
  }

  get versions(): ArtifactVersion[] {
    return this.artifact.versions;
  }

  get active(): ArtifactVersion | null {
    return this.artifact.versions.find((v) => v.version === this.activeVersion) ?? null;
  }

  get activeResult(): ResultSet | null {
    return this.activeVersion === null ? null : (this.results.get(this.activeVersion) ?? null);
  }

  get busy(): boolean {
    return isBusy(this.runState);
  }

  label(): string {
    return this.title;
  }

  connectionOf(): ConnectionId {
    return this.connectionId;
  }

  connectionRemoved(gone: Connection): TabFate {
    if (gone.id !== this.connectionId) return "unaffected";
    this.removed = { name: gone.name, dialect: gone.dialect };
    return "keep";
  }

  /** The query the service named for this run, while it runs or is being stopped. */
  get runningQueryId(): QueryId | null {
    return queryOf(this.runState);
  }

  /** Returns the query the caller must now ask the service to stop, if any. */
  advanceRun(event: RunEvent): QueryId | null {
    const step = nextRun(this.runState, event);
    this.runState = step.state;
    return step.cancel;
  }

  advanceClose(event: CloseEvent): CloseAction {
    const step = nextClose(this.closeState, event);
    this.closeState = step.state;
    return step.action;
  }

  /** Edited cells that were not proposed yet. They are kept nowhere but in this tab. */
  #unproposed(): readonly EditedCell[] {
    return [...this.results.values()].flatMap(({ edits }) => edits.list());
  }

  /** The versions with edited cells, each with how many there are. */
  get editedVersions(): { version: number; text: string }[] {
    return [...this.results]
      .filter(([, { edits }]) => edits.count > 0)
      .map(([version, { edits }]) => ({ version, text: editedText(edits.count, edits.rowCount) }));
  }

  #isAbout(edits: readonly EditedCell[]): boolean {
    const now = this.#unproposed();
    return now.length === edits.length && now.every((cell, at) => cell === edits[at]);
  }

  /** Why the last close did not happen, for as long as the edited cells it is about are the same. */
  get closeProblem(): string | null {
    const refused = this.#refusedOver;
    return refused && this.#isAbout(refused.edits) ? refused.message : null;
  }

  /** Whether closing was refused before. Cells that were edited since start this over. */
  hasRefused(): boolean {
    if (this.#refusedOver && this.closeProblem === null) {
      this.#refusedOver = null;
      this.advanceClose("edited");
    }
    return this.closeState === "refused";
  }

  /**
   * Keeps the tab when closing it would lose something, and says how to drop that. Returns whether
   * nothing would be lost. What was typed is stored first.
   */
  async keepAll(how: string): Promise<boolean> {
    try {
      await this.editor.flush();
    } catch (error) {
      const message = `${toServiceError(error).message} ${how}`;
      this.editor.saveError = { code: "INTERNAL", message };
      this.#refuseClose(message);
      return false;
    }
    const edited = this.editedVersions;
    if (edited.length === 0) return true;
    const parts = edited.map(({ version, text }) => `${text} of version ${version}`);
    const message = `Not proposed yet: ${listOf(parts)}. ${how}`;
    this.#refusedOver = { message, edits: this.#unproposed() };
    this.#refuseClose(message);
    return false;
  }

  #refuseClose(message: string): void {
    this.advanceClose("failed");
    announcer.say(message, "assertive");
  }

  /** What would be lost is kept first. When that fails the tab stays, and closing it again drops it. */
  async requestClose(): Promise<CloseOutcome> {
    this.hasRefused();
    const first = this.advanceClose("request");
    if (first === "ignore") return "ignored";
    if (first === "save") {
      if (!(await this.keepAll("Close the tab again to drop this."))) return "kept";
      this.advanceClose("saved");
    }
    return "closed";
  }

  get caret(): Caret {
    return { cursor: this.cursor, from: this.selectionFrom, to: this.selectionTo };
  }

  /** The values the statement at the caret needs, with empty ones where the tab has none yet. */
  get statementParams(): QueryParam[] {
    return bindingsFor(this.params, parametersAt(this.statements, this.caret));
  }

  /**
   * The statement at the caret when it would change data. It can be proposed, never run here. For
   * display only, because it lags behind while someone types.
   */
  get writeAtCaret(): string | null {
    return writeAt(this.statements, this.caret);
  }

  /** The same, of exactly the text on screen. */
  async currentWrite(): Promise<string | null> {
    const { caret } = this;
    return writeAt(await this.editor.statementsOf(this.editor.text), caret);
  }

  setSql(sql: string): void {
    this.advanceClose("edited");
    this.editor.setText(sql);
  }

  /** Sets one value. The tab keeps the others, also those another statement needs. */
  setParam(index: number, param: QueryParam): void {
    const params = bindingsFor(this.params, Math.max(this.params.length, index + 1));
    params[index] = param;
    this.advanceClose("edited");
    this.editor.setParams(params);
    this.missingBindings = false;
  }

  /** A failure is shown next to the editor. */
  async rename(title: string): Promise<void> {
    await this.editor.save(title).catch(() => undefined);
  }

  /** An unexecuted copy has no versions yet. */
  get isCopy(): boolean {
    return this.artifact.copiedFrom !== null && this.artifact.versions.length === 0;
  }

  /** Replaces the stored artifact. The text being edited is never overwritten. */
  update(artifact: Artifact): void {
    const hadChart = this.active?.chart != null;
    this.artifact = artifact;
    if (
      this.activeVersion === null ||
      !artifact.versions.some((v) => v.version === this.activeVersion)
    ) {
      this.activeVersion = artifact.versions.at(-1)?.version ?? null;
    }
    // A result that arrives with a chart opens on it, unless the person already chose a view.
    if (!this.#viewChosen && !hadChart && this.active?.chart != null) this.view = "chart";
  }

  chooseView(view: ResultView): void {
    this.#viewChosen = true;
    this.view = view;
  }
}

export class SchemaTab implements TabBase {
  readonly kind = "schema" as const;
  readonly typeLabel = "Schema";
  readonly renamable = false as const;
  readonly busy = false;
  readonly artifactId = null;
  readonly id: string;
  readonly connectionId: ConnectionId;
  selectedTable = $state<string | null>(null);

  constructor(connectionId: ConnectionId) {
    this.id = `schema:${connectionId}`;
    this.connectionId = connectionId;
  }

  label(lookup: TabLookup): string {
    return `Schema · ${lookup.connection(this.connectionId)?.name ?? ""}`;
  }

  connectionOf(): ConnectionId {
    return this.connectionId;
  }

  connectionRemoved(gone: Connection): TabFate {
    return gone.id === this.connectionId ? "close" : "unaffected";
  }

  async requestClose(): Promise<CloseOutcome> {
    return "closed";
  }
}

export class ProposalTab implements TabBase {
  readonly kind = "proposal" as const;
  readonly typeLabel = "Change proposal";
  readonly renamable = false as const;
  readonly busy = false;
  readonly artifactId = null;
  readonly id: string;
  readonly proposalId: ProposalId;

  constructor(proposalId: ProposalId) {
    this.id = `proposal:${proposalId}`;
    this.proposalId = proposalId;
  }

  label(lookup: TabLookup): string {
    return lookup.proposal(this.proposalId)?.title ?? "Change proposal";
  }

  connectionOf(lookup: TabLookup): ConnectionId | null {
    return lookup.proposal(this.proposalId)?.target.connectionId ?? null;
  }

  /** The proposal stays readable. Its receipt says what it was aimed at. */
  connectionRemoved(): TabFate {
    return "unaffected";
  }

  async requestClose(): Promise<CloseOutcome> {
    return "closed";
  }
}

export type Tab = QueryTab | SchemaTab | ProposalTab;

/** Open tabs and which one is in front. */
export class TabSet {
  tabs = $state.raw<Tab[]>([]);
  activeId = $state<string | null>(null);

  get active(): Tab | null {
    return this.tabs.find((tab) => tab.id === this.activeId) ?? null;
  }

  get activeQuery(): QueryTab | null {
    const tab = this.active;
    return tab?.kind === "query" ? tab : null;
  }

  find(id: string): Tab | undefined {
    return this.tabs.find((tab) => tab.id === id);
  }

  queryTabs(): QueryTab[] {
    return this.tabs.filter((tab): tab is QueryTab => tab.kind === "query");
  }

  /** Adds the tab unless one with the same id is open, and returns the one that is. */
  open<T extends Tab>(tab: T, activate = true): T {
    const existing = this.find(tab.id) as T | undefined;
    const result = existing ?? tab;
    if (!existing) this.tabs = [...this.tabs, tab];
    if (activate) this.activeId = result.id;
    return result;
  }

  close(id: string): void {
    const index = this.tabs.findIndex((tab) => tab.id === id);
    if (index < 0) return;
    const next = this.tabs.filter((tab) => tab.id !== id);
    this.tabs = next;
    if (this.activeId === id)
      this.activeId = (next[Math.min(index, next.length - 1)] ?? null)?.id ?? null;
  }

  move(id: string, direction: -1 | 1): void {
    const index = this.tabs.findIndex((tab) => tab.id === id);
    const target = index + direction;
    if (index < 0 || target < 0 || target >= this.tabs.length) return;
    const next = [...this.tabs];
    const [tab] = next.splice(index, 1);
    if (tab) next.splice(target, 0, tab);
    this.tabs = next;
  }
}

/**
 * Which connection a new tab starts on. The project default seeds new tabs only. When the default
 * is missing or gone, the first connection of the project is used so a tab is never left untargeted.
 */
export function connectionForNewTab(
  defaultConnectionId: ConnectionId | null,
  connections: readonly Connection[],
): Connection | null {
  return (
    connections.find((connection) => connection.id === defaultConnectionId) ??
    connections[0] ??
    null
  );
}

/** Label of the run button. Names the pinned target and keeps the word Production wherever it applies. */
export function runLabel(connection: Pick<Connection, "name" | "environment">): string {
  if (connection.environment === "production" && !/production/i.test(connection.name)) {
    return `Run on ${connection.name} (Production)`;
  }
  return `Run on ${connection.name}`;
}
