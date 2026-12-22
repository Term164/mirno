import type {
  Artifact,
  ArtifactId,
  ArtifactVersion,
  Connection,
  ConnectionId,
  Dialect,
  ExplainPlan,
  ProposalId,
  QueryId,
  QueryParam,
  ResultView,
  ServiceError,
} from "@mirno/contracts";
import { SvelteMap } from "svelte/reactivity";
import type { LocatedStatement } from "../statements";
import type { EditorDocument } from "./editor.svelte";
import type { ResultSet } from "./results.svelte";

export type ExplainState =
  | { status: "idle" }
  | { status: "loading" }
  | { status: "ready"; plan: ExplainPlan; sql: string }
  | { status: "error"; error: ServiceError };

/** A durable SQL tab. Its target is fixed by the artifact and never follows the project default. */
export class QueryTab {
  readonly kind = "query" as const;
  readonly id: string;
  artifact = $state.raw<Artifact>() as Artifact;
  /** Everything typed in this tab. */
  readonly editor: EditorDocument;
  view = $state<ResultView>("table");
  /** Set once the person picks a view, so a newer version never overrides it. */
  #viewChosen = false;
  activeVersion = $state<number | null>(null);
  readonly results = new SvelteMap<number, ResultSet>();
  runningQueryId = $state<QueryId | null>(null);
  /** A run was asked for and the service has not answered yet. */
  starting = $state(false);
  /** Stop was pressed while the run was still starting. */
  stopRequested = false;
  runError = $state.raw<ServiceError | null>(null);
  explain = $state.raw<ExplainState>({ status: "idle" });
  sqlOpen = $state(false);
  /** Set when a run was blocked by missing parameter values. */
  missingBindings = $state(false);
  /** Closing was refused because the text could not be saved. Closing again drops it. */
  closeRefused = false;
  /** The tab is saved before it closes. A second press changes nothing. */
  closing = false;
  /** Caret position in the editor, as a UTF-16 index. */
  cursor = $state(0);
  /** Selection in the editor, as UTF-16 indexes. Equal when nothing is selected. */
  selectionFrom = $state(0);
  selectionTo = $state(0);
  /** Bumped to move focus into the editor. */
  focusRequest = $state(0);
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

  get running(): boolean {
    return this.starting || this.runningQueryId !== null;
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

export class SchemaTab {
  readonly kind = "schema" as const;
  readonly id: string;
  readonly connectionId: ConnectionId;
  selectedTable = $state<string | null>(null);

  constructor(connectionId: ConnectionId) {
    this.id = `schema:${connectionId}`;
    this.connectionId = connectionId;
  }
}

export class ProposalTab {
  readonly kind = "proposal" as const;
  readonly id: string;
  readonly proposalId: ProposalId;

  constructor(proposalId: ProposalId) {
    this.id = `proposal:${proposalId}`;
    this.proposalId = proposalId;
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
