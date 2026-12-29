import type {
  AreaName,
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
import { defaults } from "@mirno/contracts";
import { SvelteMap } from "svelte/reactivity";
import type { RowStep } from "../follow/step.svelte";
import { FocusSignal } from "../focus.svelte";
import { bindingsFor } from "../params";
import { sameStatement } from "../sql";
import { parametersAt, writeAt, type LocatedStatement } from "../statements";
import { Ask } from "./ask.svelte";
import { NewRow } from "./new-row.svelte";
import { CloseGuard, editedVersions, type CloseOutcome } from "./close-guard.svelte";
import type { EditorDocument } from "./editor.svelte";
import type { ResultSet } from "./results.svelte";
import { IDLE, isBusy, nextRun, queryOf, type RunEvent, type RunState } from "./run-lifecycle";
import { SqlView } from "./sql-view.svelte";
import { TabAsks } from "./tab-asks.svelte";

export type { CloseOutcome };
export type TabKind = Tab["kind"];

/** What a tab learns from the window to describe itself. */
export interface TabLookup {
  connection(id: ConnectionId): Connection | null;
  proposal(id: ProposalId): Proposal | null;
}

/** What happens to an open tab when a connection is removed. */
export type TabFate = "close" | "keep" | "unaffected";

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
  /** Something arrived in it while another was in front, and it has not been looked at. */
  unseen: boolean;
  /** The artifact the tab shows, if it shows one. */
  readonly artifactId: ArtifactId | null;
  label(lookup: TabLookup): string;
  /** The question whose answer stands in this tab as it is shown now. */
  askInFront(): Ask | null;
  /** The connection whose target the tab shows. */
  connectionOf(lookup: TabLookup): ConnectionId | null;
  /** The connection a prompt would read from while this tab is in front, if the tab says one. */
  promptConnectionOf(lookup: TabLookup): ConnectionId | null;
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
  #replacing = $state.raw<{ version: number; sql: string; params: QueryParam[] } | null>(null);
  explain = $state.raw<ExplainState>({ status: "idle" });
  readonly asks = new TabAsks();
  readonly sqlView = new SqlView();
  /** The row the person writes for the table in front. */
  readonly newRow = new NewRow();
  /** The text as it was last kept in Saved, or null when this tab was not saved. */
  savedSql = $state<string | null>(null);
  unseen = $state(false);
  /** Set when a run was blocked by missing parameter values. */
  missingBindings = $state(false);
  /** Whether the tab may close, and why not. */
  readonly closing: CloseGuard;
  /** Set when the person removed the connection this tab used. The SQL stays, nothing can run. */
  removed = $state.raw<{ name: string; dialect: Dialect } | null>(null);

  constructor(artifact: Artifact, editor: EditorDocument) {
    this.id = artifact.id;
    this.artifact = artifact;
    this.editor = editor;
    this.closing = new CloseGuard(editor, this.results, this.newRow);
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

  /**
   * Other rows of the same table are on their way. Until they are here the ones before stay in
   * view, and they come back when the new ones do not arrive.
   */
  get replacing(): boolean {
    return this.#replacing !== null;
  }

  /** Puts a statement for other rows in the place of the one that gave the rows in view. */
  beginReplacing(sql: string, params: QueryParam[]): void {
    const { active, activeResult } = this;
    const before = { sql: this.sql, params: this.params };
    this.setStatement(sql, params);
    if (active && activeResult?.status === "ready")
      this.#replacing = { version: active.version, ...before };
  }

  /** Shows the new rows once they are here, or goes back when they do not come. */
  settleReplacing(): void {
    const before = this.#replacing;
    const run = this.activeResult;
    if (!before) return;
    const failed = run?.status === "failed" || run?.status === "cancelled";
    if (this.runError || (failed && this.activeVersion !== before.version)) {
      this.runError ??= run?.error ?? null;
      this.#replacing = null;
      this.activeVersion = before.version;
      this.setStatement(before.sql, before.params);
    } else if (this.activeVersion !== before.version && run && run.status !== "running") {
      this.#replacing = null;
    }
  }

  /** Puts the rows of one version in view. */
  showVersion(version: number): void {
    this.#replacing = null;
    this.activeVersion = version;
    this.runError = null;
  }

  /** The version whose rows are in view. */
  get shown(): ArtifactVersion | null {
    const before = this.#replacing;
    if (!before) return this.active;
    return this.versions.find((v) => v.version === before.version) ?? this.active;
  }

  get shownResult(): ResultSet | null {
    const { shown } = this;
    return shown ? (this.results.get(shown.version) ?? null) : null;
  }

  get busy(): boolean {
    return isBusy(this.runState);
  }

  label(): string {
    return this.title;
  }

  /** Nothing ran, or the last run gave no result. */
  get withoutResult(): boolean {
    return this.active === null || this.runError !== null || this.activeResult?.status === "failed";
  }

  askInFront(): Ask | null {
    if (this.view === "chart") return this.asks.chart;
    if (this.view === "explain") return this.asks.plan;
    if (this.withoutResult) return this.asks.query;
    return this.asks.describingChange ? this.asks.change : null;
  }

  /**
   * Puts a statement where `old` stands, or below everything else when that is gone. Values that
   * other statements use stay as they are.
   */
  replaceStatement(old: string | null, sql: string, params: readonly QueryParam[]): void {
    const text = this.sql;
    const at = old === null ? -1 : text.indexOf(old);
    const rest = old === null || at < 0 ? text : text.slice(0, at) + text.slice(at + old.length);
    const alone = rest.replaceAll(";", "").trim() === "";
    if (old !== null && at >= 0) this.setSql(text.slice(0, at) + sql + text.slice(at + old.length));
    else this.setSql(alone ? sql : `${text.trimEnd().replace(/;?$/, ";")}\n\n${sql}`);
    params.forEach((param, index) => {
      if (alone || (this.params[index]?.value ?? null) === null) this.setParam(index, param);
    });
  }

  connectionOf(): ConnectionId {
    return this.connectionId;
  }

  promptConnectionOf(): ConnectionId {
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

  /** The versions with edited cells, each with how many there are. */
  get editedVersions(): { version: number; text: string }[] {
    return editedVersions(this.results);
  }

  requestClose(): Promise<CloseOutcome> {
    return this.closing.request();
  }

  /** The values the statement at the caret needs, with empty ones where the tab has none yet. */
  get statementParams(): QueryParam[] {
    return bindingsFor(this.params, parametersAt(this.statements, this.sqlView.caret));
  }

  /**
   * The statement at the caret when it is a change that can be reviewed. It can be proposed, never run here. For
   * display only, because it lags behind while someone types.
   */
  get writeAtCaret(): string | null {
    return writeAt(this.statements, this.sqlView.caret);
  }

  /** The same, of exactly the text on screen. */
  async currentWrite(): Promise<string | null> {
    const { caret } = this.sqlView;
    return writeAt(await this.editor.statementsOf(this.editor.text), caret);
  }

  /** Whether the text still has this statement, alone or among others. */
  holds(sql: string): boolean {
    return (
      sameStatement(sql, this.sql) || this.statements.some((one) => sameStatement(one.sql, sql))
    );
  }

  /** Puts a whole statement with its values in the place of everything typed here. */
  setStatement(sql: string, params: QueryParam[]): void {
    this.setSql(sql);
    this.editor.setParams(params);
    this.missingBindings = false;
  }

  setSql(sql: string): void {
    this.closing.advance("edited");
    this.editor.setText(sql);
  }

  /** Sets one value. The tab keeps the others, also those another statement needs. */
  setParam(index: number, param: QueryParam): void {
    const params = bindingsFor(this.params, Math.max(this.params.length, index + 1));
    params[index] = param;
    this.closing.advance("edited");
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

  /** Whether one line can stand for the SQL. Its parameters stay in view below that line. */
  get canFold(): boolean {
    return this.versions.length > 0 && this.removed === null;
  }

  /**
   * Puts the SQL on one line for someone who comes for the answer. An editor that was opened on
   * purpose, or that holds other text than what gave the rows, stays as it is.
   */
  foldUntouched(): void {
    const { active } = this;
    if (active && sameStatement(active.sql, this.sql)) this.sqlView.foldUnlessOpened();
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
  unseen = false;
  readonly artifactId = null;
  readonly id: string;
  readonly connectionId: ConnectionId;
  /** The id of the table, function, type or sequence in front, as the Explorer names it. */
  selected = $state<string | null>(null);
  /** The table in front, when it is one. */
  shownTable = $state<string | null>(null);
  readonly #asks = new Map<string, Ask>();

  constructor(connectionId: ConnectionId) {
    this.id = `schema:${connectionId}`;
    this.connectionId = connectionId;
  }

  label(lookup: TabLookup): string {
    return `Schema · ${lookup.connection(this.connectionId)?.name ?? ""}`;
  }

  /** What was asked about one table. */
  askAbout(table: string): Ask {
    const ask = this.#asks.get(table) ?? new Ask("words");
    this.#asks.set(table, ask);
    return ask;
  }

  askInFront(): Ask | null {
    return this.shownTable === null ? null : this.askAbout(this.shownTable);
  }

  connectionOf(): ConnectionId {
    return this.connectionId;
  }

  promptConnectionOf(): ConnectionId {
    return this.connectionId;
  }

  connectionRemoved(gone: Connection): TabFate {
    return gone.id === this.connectionId ? "close" : "unaffected";
  }

  async requestClose(): Promise<CloseOutcome> {
    return "closed";
  }
}

/**
 * How large a map is drawn, where 1 is its own size. "whole" brings all of it into the window. Null
 * does so too, but not so small that it cannot be read.
 */
export type MapZoom = number | "whole" | null;

/** What a map holds and how large it is drawn. */
interface MapStep {
  readonly asked: readonly string[];
  readonly shown: readonly string[] | null;
  readonly zoom: MapZoom;
  /** The area that `shown` is, while it is exactly that. */
  readonly area?: MapArea | null;
}

/** An area of the database as the map keeps it: see `lib/map/areas`. */
export interface MapArea {
  readonly key: string;
  readonly label: string;
  /** Whether it is one of the whole database. Those can have a name of the person. */
  readonly nameable: boolean;
}

/**
 * A map of how tables connect. It keeps names only and is drawn from the index, so it shows the
 * tables as they were read last.
 */
export class MapTab implements TabBase {
  readonly kind = "map" as const;
  readonly typeLabel = "Map";
  readonly renamable = false as const;
  readonly busy = false;
  unseen = false;
  readonly artifactId = null;
  readonly id: string;
  readonly connectionId: ConnectionId;
  /** The tables it is about, by their key. None for all of the database. */
  asked = $state.raw<readonly string[]>([]);
  /** The tables on it. Null until someone chose: then it is `asked` and the ones next to them. */
  shown = $state.raw<readonly string[] | null>(null);
  /** The area whose tables are on it, if they are those of one. */
  area = $state.raw<MapArea | null>(null);
  zoom = $state<MapZoom>(null);
  /** Names the agent was asked for. */
  readonly naming = new Ask("words");
  /** Names from a conversation that a person wants to see here before they decide. */
  offered = $state.raw<readonly AreaName[] | null>(null);
  /** The areas, by their key, whose suggested name was turned down. */
  refused = $state.raw<readonly string[]>([]);
  /** What it held before, the last one at the end. */
  #before = $state.raw<readonly MapStep[]>([]);

  constructor(connectionId: ConnectionId) {
    this.id = `map:${connectionId}`;
    this.connectionId = connectionId;
  }

  /** The table it is about, if that is one. */
  get about(): string | null {
    return this.asked.length === 1 ? (this.asked[0] ?? null) : null;
  }

  get canGoBack(): boolean {
    return this.#before.length > 0;
  }

  /** Puts the suggested names away. */
  clearNames(): void {
    this.naming.clear();
    this.offered = null;
    this.refused = [];
  }

  /** Starts anew on these tables, from outside the map. */
  start(asked: readonly string[], shown: readonly string[] | null): void {
    this.#take({ asked, shown, zoom: null });
    this.#before = [];
  }

  /** Keeps one table and the ones next to it. */
  focus(key: string): void {
    this.#go({ asked: [key], shown: null, zoom: null });
  }

  /** Adds tables to the ones that are there. */
  grow(shown: readonly string[]): void {
    this.#go({ asked: this.asked, shown, zoom: this.zoom });
  }

  /** The tables of one area. */
  openArea(area: MapArea, shown: readonly string[]): void {
    this.#go({ asked: [], shown, zoom: null, area });
  }

  /** These tables and no areas, although there are enough of them for some. */
  showEvery(shown: readonly string[]): void {
    this.#go({ asked: [], shown, zoom: null });
  }

  /** Every table, or their areas, at the size they had when they were there before. */
  showAll(): void {
    const all = this.#before.find(({ asked, shown }) => asked.length === 0 && shown === null);
    this.#take(all ?? { asked: [], shown: null, zoom: null });
    this.#before = [];
  }

  back(): void {
    const last = this.#before.at(-1);
    if (!last) return;
    this.#before = this.#before.slice(0, -1);
    this.#take(last);
  }

  #go(step: MapStep): void {
    const { asked, shown, zoom, area } = this;
    this.#before = [...this.#before, { asked, shown, zoom, area }];
    this.#take(step);
  }

  #take({ asked, shown, zoom, area = null }: MapStep): void {
    this.asked = asked;
    this.shown = shown;
    this.zoom = zoom;
    this.area = area;
  }

  label(lookup: TabLookup): string {
    return `Map · ${lookup.connection(this.connectionId)?.name ?? ""}`;
  }

  askInFront(): Ask {
    return this.naming;
  }

  connectionOf(): ConnectionId {
    return this.connectionId;
  }

  promptConnectionOf(): ConnectionId {
    return this.connectionId;
  }

  connectionRemoved(gone: Connection): TabFate {
    return gone.id === this.connectionId ? "close" : "unaffected";
  }

  async requestClose(): Promise<CloseOutcome> {
    return "closed";
  }
}

/** One row of a table and the rows it is connected to, with the way a person came along. */
export class RowTab implements TabBase {
  readonly kind = "row" as const;
  readonly typeLabel = "Row";
  readonly renamable = false as const;
  readonly busy = false;
  unseen = false;
  readonly artifactId = null;
  readonly id: string;
  readonly connectionId: ConnectionId;
  /** The rows on the way, the one in the middle at the end. */
  steps = $state.raw<readonly RowStep[]>([]);
  /** Asked for when another row comes to the middle. */
  readonly focus = new FocusSignal();

  constructor(connectionId: ConnectionId) {
    this.id = `row:${connectionId}`;
    this.connectionId = connectionId;
  }

  get here(): RowStep | null {
    return this.steps.at(-1) ?? null;
  }

  /** Starts a new way at this row. */
  start(step: RowStep): void {
    this.steps = [step];
    this.focus.request();
  }

  /** Goes on to a row. The first steps of a long way are let go. */
  go(step: RowStep): void {
    this.steps = [...this.steps, step].slice(-defaults.row.stepsMax);
    this.focus.request();
  }

  backTo(at: number): void {
    this.steps = this.steps.slice(0, at + 1);
    this.focus.request();
  }

  label(): string {
    const { here } = this;
    return here ? `${here.table.name} ${here.label.key}`.trim() : "Row";
  }

  askInFront(): null {
    return null;
  }

  connectionOf(): ConnectionId {
    return this.connectionId;
  }

  promptConnectionOf(): ConnectionId {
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
  unseen = false;
  readonly artifactId = null;
  readonly id: string;
  readonly proposalId: ProposalId;
  readonly ask = new Ask("words");

  constructor(proposalId: ProposalId) {
    this.id = `proposal:${proposalId}`;
    this.proposalId = proposalId;
  }

  label(lookup: TabLookup): string {
    return lookup.proposal(this.proposalId)?.title ?? "Change proposal";
  }

  askInFront(): Ask {
    return this.ask;
  }

  connectionOf(lookup: TabLookup): ConnectionId | null {
    return lookup.proposal(this.proposalId)?.target.connectionId ?? null;
  }

  /**
   * A question asked while a change is in front is about the database the change is for, the one
   * the window names above the tab. A change whose connection is gone says none.
   */
  promptConnectionOf(lookup: TabLookup): ConnectionId | null {
    return this.connectionOf(lookup);
  }

  /** The proposal stays readable. Its receipt says what it was aimed at. */
  connectionRemoved(): TabFate {
    return "unaffected";
  }

  async requestClose(): Promise<CloseOutcome> {
    return "closed";
  }
}

export type Tab = QueryTab | SchemaTab | MapTab | RowTab | ProposalTab;

/** Open tabs and which one is in front. None is while the conversation has the window. */
export class TabSet {
  tabs = $state.raw<Tab[]>([]);
  #activeId = $state<string | null>(null);
  /** The tab that was in front when the tabs were put aside. */
  #before: string | null = null;
  #askedAbout = $state<ConnectionId | null>(null);

  get activeId(): string | null {
    return this.#activeId;
  }

  /** The tab in front has been looked at, so its mark for something new goes. */
  set activeId(id: string | null) {
    if (id !== this.#activeId) this.#askedAbout = null;
    this.#activeId = id;
    const tab = id === null ? undefined : this.find(id);
    if (tab) tab.unseen = false;
  }

  /**
   * The connection a person picked for their next question while the tab in front has another one.
   * It holds until a different tab comes to the front.
   */
  get askedAbout(): ConnectionId | null {
    return this.#askedAbout;
  }

  askAbout(connectionId: ConnectionId): void {
    this.#askedAbout = connectionId;
  }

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

  /** Puts the tabs aside. They stay open. */
  hide(): void {
    this.#before = this.activeId ?? this.#before;
    this.activeId = null;
  }

  /** Brings the tabs back: with something new in front, else as they were. */
  show(): void {
    if (this.active) return;
    const next =
      this.tabs.findLast((tab) => tab.unseen) ??
      (this.#before === null ? undefined : this.find(this.#before)) ??
      this.tabs.at(-1);
    this.activeId = next?.id ?? null;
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
