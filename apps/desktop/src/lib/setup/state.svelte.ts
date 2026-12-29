import {
  limitsFromDefaults,
  mayCreateAccounts,
  mayReadWithoutAsking,
  toServiceError,
  type CheckReport,
  type Connection,
  type ConnectionId,
  type CreatedAccounts,
  type DatabaseSource,
  type Dialect,
  type Environment,
  type FilePurpose,
  type FoundTable,
  type HostKeyFinding,
  type IdentityFinding,
  type NotAdded,
  type SameServer,
  type Project,
  type ProjectId,
  type SecretState,
  type SecureStorage,
  type ServiceError,
  type SetupLimits,
  type SetupRequestKind,
  type SetupRequestOf,
  type SetupResponseOf,
} from "@mirno/contracts";
import { counted } from "@mirno/views/plain";
import { readConnectionUrl } from "./url";
import { announcer } from "../announce.svelte";
import { FocusSignal } from "../focus.svelte";
import type { SetupClient } from "./client";
import { CheckSession, type CheckKeys } from "./check.svelte";
import { HiddenColumns } from "./columns.svelte";
import { DatabasePicker } from "./databases.svelte";
import { FieldProblems } from "./fields.svelte";
import { HostKeyPins } from "./pins.svelte";
import { ProjectEditor } from "./projects.svelte";
import { SecretFields } from "./secrets.svelte";
import { checkedNote, checkSummary } from "./text";
import {
  blankValues,
  fromDraft,
  isLowering,
  isOnThisComputer,
  opensReading,
  portAfterEngineChange,
  routeOf,
  serverKeyOf,
  toDraft,
  type FormValues,
  type TlsChoice,
} from "./form";
import { SECRET_KINDS, usesSecret, type SecretInput, type SecretKind } from "./secret-input";
import { validateSecrets, validateValues, type FieldErrors } from "./validate";
import { SetupWizard } from "./wizard.svelte";

export interface SetupTarget {
  projectId: ProjectId | null;
  connectionId: ConnectionId | null;
  /** Lists the other databases of the server of that connection right away. */
  otherDatabases?: boolean;
}

export type SetupPhase = "loading" | "ready" | "failed";
/** What the page is waiting for the host to ask the person, in a dialog of its own. */
export type NativeWait = "none" | "lowering" | "reading" | "accounts" | "removal";

/**
 * How agents get an account that can only read, when the one that signed in is not: Mirno creates
 * it, the person signs in with a login that lets Mirno do so, it needs a place for the password
 * first, or a database administrator runs the script.
 */
export type AccountWay = "create" | "signIn" | "store" | "script";

export interface SavedNotice {
  connection: Connection;
  revisionChanged: boolean;
  created: boolean;
  /** The connection has another name than before. */
  renamed: boolean;
  /** `willBeLearned` after an edit means Mirno remembers the database it finds at this address. */
  identity: IdentityFinding;
  /** What Mirno created on the server with this save. */
  accounts: CreatedAccounts | null;
  /** What became of the other databases of the server. */
  sameServer: SameServer | null;
}

/** The databases that were picked and added. */
export interface AddedNotice {
  connections: Connection[];
  failed: NotAdded | null;
}

/** Why the last save or removal did not happen. */
export interface FailedStep {
  step: "save" | "removal" | "opening";
  error: ServiceError;
}

function errorOf(error: unknown): ServiceError {
  return toServiceError(error, "Something went wrong in the window. Try again.");
}

function cloneValues(values: FormValues): FormValues {
  return { ...values, restricted: values.restricted.map((row) => ({ ...row })) };
}

/** The secret that the service wants again, by the error it answers with. */
const REFUSED_SECRET: Partial<Record<ServiceError["code"], SecretKind>> = {
  PASSWORD_NEEDED: "password",
  CHANGE_PASSWORD_NEEDED: "changePassword",
  PASSPHRASE_NEEDED: "sshPassphrase",
};

const FILE_FIELD: Record<FilePurpose, string> = {
  sqliteFile: "sqlitePath",
  caFile: "caFile",
  sshKeyFile: "sshKeyPath",
};

/**
 * Everything the setup window shows. All service traffic goes through `client`, which can send
 * setup requests and nothing else.
 *
 * Secret text lives in `secrets` and in the field that edits it. It goes only
 * into a check or a save request and is dropped after a successful save, after a removal and
 * when the window closes.
 */
export class SetupState {
  readonly client: SetupClient;
  readonly target: SetupTarget;

  phase = $state<SetupPhase>("loading");
  failure = $state.raw<ServiceError | null>(null);
  link = $state<"connected" | "disconnected">("connected");
  /** Set when a request found the service gone, so the window can say so and offer to retry. */
  serviceGone = $state(false);

  limits = $state.raw<SetupLimits>(limitsFromDefaults());
  secureStorage = $state.raw<SecureStorage>({ available: true, reason: null });
  projects = $state.raw<Project[]>([]);

  values = $state<FormValues>(blankValues());
  original = $state.raw<FormValues | null>(null);
  #initial = $state.raw("");
  readonly pins = new HostKeyPins(() => this.values);
  /** Typed secrets. They go only into a check or a save request. */
  readonly secrets = new SecretFields();
  readonly checkSession = new CheckSession();
  sessionOnly = $state(false);
  /** Mirno creates the accounts it needs, unless the person wants to do that. */
  wantsAccounts = $state(true);

  /** What the checks of the window find, for `fields`. */
  found: FieldErrors = $derived.by(() => ({
    ...validateValues(this.values, this.limits, {
      projectRequired: !this.editing,
      environmentRequired: this.guided,
      databaseListed: this.guided,
    }),
    ...validateSecrets(this.values, this.secrets.inputs, this.limits),
  }));
  readonly fields = new FieldProblems(this);
  readonly projectEditor = new ProjectEditor(this);
  readonly columns = new HiddenColumns(this);
  /** Databases of this server that other connections in Mirno are for. */
  sameServer = $state.raw<string[]>([]);
  readonly databases = new DatabasePicker(this);
  readonly wizard = new SetupWizard(this);

  saving = $state(false);
  removing = $state(false);
  opening = $state(false);
  wait = $state<NativeWait>("none");
  failed = $state.raw<FailedStep | null>(null);
  saved = $state.raw<SavedNotice | null>(null);
  added = $state.raw<AddedNotice | null>(null);
  removed = $state.raw<{ name: string } | null>(null);

  closeAsk = $state(false);
  closeHint = $state(false);
  choosing = $state<FilePurpose | null>(null);
  /** Moves focus to the name after a project was made or renamed. */
  readonly focusName = new FocusSignal();
  /** Moves focus to the alert that explains a failed save or removal. */
  readonly focusAlert = new FocusSignal();
  /** Moves focus to the start of the check results. */
  readonly focusResults = new FocusSignal();

  #stopLink: (() => void) | null = null;

  constructor(client: SetupClient, target: SetupTarget) {
    this.client = client;
    this.target = target;
    const observe = client.transport.onLink;
    if (observe) {
      this.#stopLink = observe.call(client.transport, (connected) => {
        this.link = connected ? "connected" : "disconnected";
        if (connected) this.serviceGone = false;
      });
    }
  }

  /* ---------- loading ---------- */

  async load(): Promise<void> {
    this.phase = "loading";
    this.failure = null;
    const sent = await this.send({
      kind: "loadDraft",
      projectId: this.target.projectId,
      connectionId: this.target.connectionId,
    });
    if (!sent.ok) {
      this.failure = sent.error;
      this.phase = "failed";
      return;
    }
    const { response } = sent;
    this.limits = response.limits;
    this.secureStorage = response.secureStorage;
    this.projects = response.projects;
    this.secrets.states = response.secrets;
    this.sameServer = response.sameServer;
    const values = fromDraft(response.draft);
    if (values.connectionId === null && values.projectId === null) {
      const own = response.projects.filter((project) => !project.sampleData);
      if (own.length === 1 && own[0]) values.projectId = own[0].id;
    }
    this.#adopt(values);
    this.phase = "ready";
    if (this.userProjects.length === 0 && values.connectionId === null) {
      this.projectEditor.begin("create");
    }
  }

  /** Makes `values` the starting point the form is compared with. */
  #adopt(values: FormValues): void {
    this.values = values;
    this.#unencryptedRoute = values.tls === "unencrypted" ? routeOf(values) : null;
    this.encryptionReset = false;
    this.pins.adopt(values);
    this.columns.adopt();
    this.#markSaved(values, null);
  }

  /** Records which values the service holds. Later edits in the form stay unsaved. */
  #markSaved(values: FormValues, pins: Record<string, string> | null): void {
    this.original = cloneValues(values);
    this.#initial = JSON.stringify(values);
    if (pins) this.pins.markSaved(pins);
  }

  /**
   * Sends a setup request. A failure comes back as the error to show, and one that means the
   * service is gone is remembered so the window can offer to retry.
   */
  async send<K extends SetupRequestKind>(
    request: SetupRequestOf<K>,
  ): Promise<{ ok: true; response: SetupResponseOf<K> } | { ok: false; error: ServiceError }> {
    try {
      const response = await this.client.request(request);
      this.serviceGone = false;
      return { ok: true, response };
    } catch (error) {
      const detail = errorOf(error);
      this.#noteFailure(detail);
      return { ok: false, error: detail };
    }
  }

  #noteFailure(error: ServiceError): void {
    if (error.code === "DISCONNECTED" || error.code === "APP_NOT_RUNNING") this.serviceGone = true;
  }

  /* ---------- derived ---------- */

  get editing(): boolean {
    return this.values.connectionId !== null;
  }

  /** A new connection is made step by step. A stored one is edited on one page. */
  get guided(): boolean {
    return !this.editing;
  }

  /** The new connection is saved and nothing was typed since. */
  get finished(): boolean {
    if (this.guided && this.added) return !this.unsaved;
    return this.saved?.created === true && !this.unsaved;
  }

  /** What was added last and can be opened now: the first one of several. */
  get toOpen(): Connection | null {
    if (this.added) return this.added.connections[0] ?? null;
    return this.saved?.created ? this.saved.connection : null;
  }

  get userProjects(): Project[] {
    return this.projects.filter((project) => !project.sampleData);
  }

  get project(): Project | null {
    return this.projects.find((project) => project.id === this.values.projectId) ?? null;
  }

  /** What may be sent now, whether or not the form has already taken the choice back. */
  draft = $derived.by(() =>
    toDraft({
      ...this.values,
      tls: this.#isChoiceForElsewhere ? "verify" : this.values.tls,
      sshHostKey: this.pins.key,
    }),
  );

  get lowering(): boolean {
    return this.original !== null && this.editing
      ? isLowering(this.original.environment, this.values.environment)
      : false;
  }

  /** Whether a save lets agents read something new without a question, which the host confirms. */
  get opensReading(): boolean {
    return opensReading(this.editing ? this.original : null, this.values);
  }

  /** The server and the way there that the choice to connect unencrypted was made for. */
  #unencryptedRoute = $state<string | null>(null);
  /** The choice was taken back because the form leads elsewhere now. */
  encryptionReset = $state(false);

  chooseEncryption(tls: TlsChoice): void {
    this.values.tls = tls;
    this.#unencryptedRoute = tls === "unencrypted" ? routeOf(this.values) : null;
    this.encryptionReset = false;
    this.fields.leave("tls");
  }

  get #isChoiceForElsewhere(): boolean {
    return this.values.tls === "unencrypted" && routeOf(this.values) !== this.#unencryptedRoute;
  }

  /** One server is no reason to send anything unencrypted to another one. */
  keepEncryptionToItsServer(): void {
    if (this.#isChoiceForElsewhere) this.#takeUnencryptedBack();
  }

  #takeUnencryptedBack(): void {
    this.values.tls = "verify";
    this.#unencryptedRoute = null;
    this.encryptionReset = true;
  }

  /** The passwords of new accounts would cross the network readable. The service refuses it too. */
  get exposesNewAccounts(): boolean {
    return this.values.engine === "mysql" && this.values.tls === "unencrypted";
  }

  /** For a server on this computer. The person chose it, and the test says whether it works. */
  async testWithoutEncryption(): Promise<void> {
    this.chooseEncryption("loopbackOnly");
    await this.check();
  }

  get onThisComputer(): boolean {
    return isOnThisComputer(this.values);
  }

  /** Secrets of this connection stay in memory only. */
  get #keepsNothing(): boolean {
    return this.sessionOnly || !this.secureStorage.available;
  }

  get accountWay(): AccountWay {
    if (this.values.engine === "sqlite" || !mayCreateAccounts(this.values.environment))
      return "script";
    if (this.exposesNewAccounts) return "script";
    if (this.connectionReport?.accountCreation.kind !== "possible") return "signIn";
    return this.#keepsNothing ? "store" : "create";
  }

  /** Whether the next save creates the accounts. Only agents need them. */
  get createsAccounts(): boolean {
    return (
      this.wantsAccounts &&
      !this.databases.several &&
      this.values.agentReads !== "never" &&
      this.connectionReport?.agentAccess.kind === "refused" &&
      this.accountWay === "create"
    );
  }

  /**
   * Fills in the form from a connection URL that was pasted or typed as the host. Returns whether
   * the text was one. It can hold a password, so it never stays in the host field.
   */
  takeUrl(text: string): boolean {
    const read = readConnectionUrl(text);
    if (!read) return false;
    if (read.kind === "unreadable") {
      this.fields.fail("host", read);
      return true;
    }
    const { values, password } = read.parts;
    if (this.editing && values.engine !== this.values.engine) {
      this.fields.fail("host", {
        message:
          "This connection URL is for another engine, and the engine cannot change. Add a new connection for it.",
      });
      return true;
    }
    this.fields.clear("host");
    Object.assign(this.values, values);
    this.encryptionReset = false;
    // What was typed before belongs to the server before. It must not go to this one.
    this.secrets.choose("password", "keep");
    this.secrets.choose("changePassword", "keep");
    if (password) {
      this.secrets.choose("password", "set");
      this.secrets.type("password", password);
    }
    announcer.say(
      password
        ? "Filled in from the URL, with the password."
        : "Filled in from the URL. It has no password.",
    );
    return true;
  }

  /**
   * What a check looks at. The environment is part of it, because the rights the account for
   * changes needs depend on it. The name is not.
   */
  #keys: CheckKeys = $derived.by(() => {
    const { endpoint, environment, restrictedColumns } = this.draft;
    const secrets = SECRET_KINDS.map((kind) =>
      usesSecret(this.values, kind) ? this.secrets.edits(kind) : 0,
    );
    return {
      form: JSON.stringify([endpoint, environment, restrictedColumns, secrets]),
      connection: JSON.stringify([endpoint, secrets]),
      endpoint: JSON.stringify(endpoint),
    };
  });

  /** The server and the login that a list of databases belongs to. */
  get serverKey(): string {
    return serverKeyOf(this.values);
  }

  get formKey(): string {
    return this.#keys.form;
  }

  get endpointKey(): string {
    return this.#keys.endpoint;
  }

  /** The last report, when it is about the address and accounts in the form now. */
  get connectionReport(): CheckReport | null {
    return this.checkSession.forConnection(this.#keys.connection);
  }

  /** What agents could read in this database, or null when no check has read it. */
  get tables(): FoundTable[] | null {
    return this.checkSession.tablesOf(this.endpointKey);
  }

  /** The report matches what is in the form now. */
  get reportFresh(): boolean {
    return this.freshReport !== null;
  }

  get freshReport(): CheckReport | null {
    return this.checkSession.fresh(this.formKey);
  }

  /** The form holds input that nobody saved. A form that is not there yet, or no more, has none. */
  unsaved: boolean = $derived(
    this.phase === "ready" &&
      this.removed === null &&
      (JSON.stringify(this.values) !== this.#initial || this.pins.changed || this.secrets.touched),
  );

  /** Whether exactly the values in the form were checked, in words for the footer. */
  get checkNote(): { checked: boolean; text: string } {
    const fresh = this.freshReport;
    return {
      checked: fresh !== null,
      text: checkedNote(fresh, this.checkSession.report !== null),
    };
  }

  /** A changed connection can be loaded again. A taken name cannot be helped that way. */
  get reloadOffered(): boolean {
    return this.failed?.error.code === "CONFLICT" && this.editing;
  }

  get busy(): boolean {
    return this.saving || this.removing || this.checkSession.checking;
  }

  /** What stops any step that talks to the service, or null. */
  #stepBlocker(): string | null {
    if (this.phase !== "ready") return "The connection is still loading.";
    if (this.removed) return "This connection was removed.";
    if (this.busy) return "Wait for the current step to finish.";
    if (this.link === "disconnected") return "Mirno's service is not reachable.";
    return null;
  }

  /** Why Save cannot be pressed yet, in words. `null` when it can. */
  get saveBlocker(): string | null {
    const step = this.#stepBlocker();
    if (step) return step;
    if (this.values.engine !== "sqlite" && this.values.ssh && this.pins.key === "") {
      return "Test the connection and confirm the SSH host key first.";
    }
    const report = this.freshReport;
    if (report?.outcome === "needsHostKey") {
      return "Confirm the SSH host key, or change the host, before saving.";
    }
    if (report?.identity === "different" && this.checkSession.differentChoice !== "use") {
      return this.checkSession.differentChoice === "decline"
        ? "You chose not to use the other database. Change the address and test again."
        : "Choose whether to use the other database before saving.";
    }
    return null;
  }

  get checkBlocker(): string | null {
    return this.#stepBlocker();
  }

  /* ---------- editing ---------- */

  setEngine(engine: Dialect): void {
    if (this.editing || engine === this.values.engine) return;
    this.values.port = portAfterEngineChange(this.values.port, engine);
    if (engine !== "postgres") this.values.schema = "";
    this.values.engine = engine;
  }

  /** A name is taken only in its project, so the news of that goes with the choice. */
  chooseProject(id: ProjectId | null): void {
    if (id === this.values.projectId) return;
    this.values.projectId = id;
    this.fields.clear("name");
    if (this.failed?.error.code === "NAME_TAKEN") this.failed = null;
  }

  /** Whether a secret that is held goes with the next save, because the form has no use for it. */
  dropsSecret(kind: SecretKind): boolean {
    return this.secrets.state(kind) !== "notSet" && !usesSecret(this.values, kind);
  }

  /** Reading without a question belongs to a local database, so another answer ends it. */
  chooseEnvironment(environment: Environment): void {
    this.values.environment = environment;
    if (this.values.agentReads === "withoutAsking" && !mayReadWithoutAsking(environment))
      this.values.agentReads = "ask";
  }

  typeSecret(kind: SecretKind, text: string): void {
    this.fields.clear(kind);
    this.secrets.type(kind, text);
  }

  chooseSecretOption(kind: SecretKind, change: "keep" | "clear" | "set"): void {
    this.fields.clear(kind);
    this.secrets.choose(kind, change);
  }

  /* ---------- files ---------- */

  async chooseFile(purpose: FilePurpose): Promise<void> {
    if (this.choosing) return;
    const field = FILE_FIELD[purpose];
    this.choosing = purpose;
    this.fields.clear(field);
    try {
      const sent = await this.send({ kind: "chooseFile", purpose });
      if (!sent.ok) {
        this.fields.fail(field, sent.error);
        return;
      }
      const { path } = sent.response;
      if (path !== null) {
        if (purpose === "sqliteFile") this.values.sqlitePath = path;
        else if (purpose === "caFile") this.values.caFile = path;
        else this.values.sshKeyPath = path;
        this.fields.leave(field);
      }
    } finally {
      this.choosing = null;
    }
  }

  /* ---------- check ---------- */

  /** Whether the fields the person has come to are filled in well. Shows what is not. */
  validate(): boolean {
    return this.#validateOrFocus((field) => !this.guided || this.wizard.hasReached(field));
  }

  /** True when the early checks pass. Otherwise the problems show and focus moves to the first. */
  #validateOrFocus(concerns: (field: string) => boolean): boolean {
    const problems = Object.keys(this.fields.all).filter(concerns);
    const count = problems.length;
    if (count === 0) {
      this.fields.attempted = true;
      return true;
    }
    this.#showProblems(problems);
    announcer.say(
      `${counted(count, "field needs", "fields need")} attention before this can go on.`,
      "assertive",
    );
    return false;
  }

  /** Shows the problems, on the step that has the first of them. */
  #showProblems(fields: readonly string[]): void {
    if (this.guided) this.wizard.reveal(fields);
    this.fields.showAll();
  }

  /**
   * The service says when a stored secret belongs to something else now. The window does not
   * work that out itself: the answer lands beside the secret, which then asks for a new one.
   */
  #secretRefused(detail: ServiceError): boolean {
    const kind = REFUSED_SECRET[detail.code];
    if (!kind) return false;
    this.fields.fail(kind, detail);
    this.secrets.demandNew(kind);
    this.#showProblems([kind]);
    return true;
  }

  /** Connects and says what was found. `quietly` leaves the focus where it is. */
  async check({ quietly = false } = {}): Promise<void> {
    if (this.checkBlocker) return;
    // The service decides again at every attempt, so an earlier refusal never lingers.
    this.fields.clear(...SECRET_KINDS);
    if (!this.validate()) return;
    const session = this.checkSession;
    session.checking = true;
    session.error = null;
    this.failed = null;
    const keys = this.#keys;
    const { serverKey } = this;
    try {
      const sent = await this.send({
        kind: "checkDraft",
        draft: this.draft,
        secrets: this.secrets.changes(this.values),
      });
      if (!sent.ok) {
        if (!this.#secretRefused(sent.error)) {
          session.error = sent.error;
          announcer.say(sent.error.message, "assertive");
        }
        return;
      }
      session.record(sent.response.report, keys);
      this.databases.record(sent.response.report, serverKey);
      announcer.say(
        checkSummary(sent.response.report),
        sent.response.report.outcome === "failed" ? "assertive" : "polite",
      );
      if (!quietly) this.focusResults.request();
    } finally {
      session.checking = false;
    }
  }

  /** Lists the other databases of the server, for a window that was opened to add some. */
  async listOthers(): Promise<void> {
    await this.check({ quietly: true });
    if (this.databases.names !== null) this.wizard.focusPicker.request();
    else if (this.checkSession.report) this.focusResults.request();
  }

  /** The person compared the fingerprint and trusts it. The check then goes on with the key pinned. */
  async acceptHostKey(): Promise<void> {
    const finding = this.freshReport?.hostKey;
    if (!finding || this.busy) return;
    if (this.pins.changedFrom(finding) !== null && !this.checkSession.keyChangeConfirmed) return;
    // Another key can mean another machine, and the choice was made for the one before.
    if (this.pins.changedFrom(finding) !== null && this.values.tls === "unencrypted")
      this.#takeUnencryptedBack();
    this.pins.pin(finding.fingerprint);
    this.fields.leave("sshHost");
    await (this.guided && this.wizard.step === "connect" ? this.wizard.resume() : this.check());
  }

  /* ---------- save and remove ---------- */

  async save(): Promise<void> {
    const blocker = this.saveBlocker;
    if (blocker) {
      this.fields.attempted = true;
      announcer.say(blocker, "assertive");
      return;
    }
    this.fields.clear(...SECRET_KINDS);
    if (!this.#validateOrFocus(() => true)) return;
    if (this.databases.several) return this.#addPicked();
    this.saving = true;
    this.failed = null;
    this.saved = null;
    this.added = null;
    this.wait = this.#saveWait();
    const wasNew = !this.editing;
    const nameBefore = this.original?.name.trim();
    const fresh = this.freshReport;
    // What the report showed, so only that database is accepted.
    const accepted =
      fresh?.identity === "different" && this.checkSession.differentChoice === "use" ? fresh : null;
    // Everything the request carries is taken now. The form stays editable while it runs, and
    // only what was sent counts as saved afterwards.
    const sentValues = cloneValues(this.values);
    const sentPins = this.pins.snapshot();
    const sentSecrets = this.secrets.snapshot();
    const sentKey = this.formKey;
    try {
      const sent = await this.send({
        kind: "saveDraft",
        draft: this.draft,
        secrets: this.secrets.changes(sentValues, sentSecrets),
        acceptDatabase: accepted?.identityToken ?? null,
        keepSecretsForSessionOnly: this.#keepsNothing,
        createAccounts: this.createsAccounts,
      });
      if (!sent.ok) {
        this.#saveFailed(sent.error);
        return;
      }
      const { response } = sent;
      const connection = response.connection;
      const checkedAsSent = this.checkSession.isFor(sentKey) && this.formKey === sentKey;
      for (const target of [this.values, sentValues]) {
        target.connectionId = connection.id;
        target.projectId = connection.projectId;
        target.baseRevision = connection.revision;
        if (response.accounts) {
          target.user = response.accounts.reader;
          target.changeUser = response.accounts.change ?? target.changeUser;
        }
      }
      this.secrets.states = response.secrets;
      this.secrets.dropSent(sentSecrets);
      this.#markSaved(sentValues, sentPins);
      this.columns.keep();
      // The typed secrets are gone from the form, so its key changed without an edit. The report
      // still holds only when it is about exactly what was saved.
      this.checkSession.rekey(checkedAsSent ? this.#keys : null);
      this.saved = {
        connection,
        revisionChanged: response.revisionChanged,
        created: wasNew,
        renamed: connection.name !== nameBefore,
        identity: response.identity,
        accounts: response.accounts,
        sameServer: response.sameServer,
      };
      // The decision was made for this report and is carried out, or the connection signs in with
      // other accounts now. Another check says what holds from here on.
      if (accepted || response.accounts) this.checkSession.clear();
      this.checkSession.differentChoice = null;
      announcer.say(`Saved ${connection.name}.`);
    } finally {
      this.saving = false;
      this.wait = "none";
    }
  }

  /** Adds the picked databases of a new server, with what was typed for all of them. */
  async #addPicked(): Promise<void> {
    const sentSecrets = this.secrets.snapshot();
    const added = await this.#addDatabases({
      kind: "new",
      draft: this.draft,
      secrets: this.secrets.changes(this.values, sentSecrets),
      keepSecretsForSessionOnly: this.#keepsNothing,
    });
    if (!added) return;
    this.secrets.drop();
    this.#markSaved(this.values, this.pins.snapshot());
  }

  /** Why the picked databases cannot be added to this stored connection's server, or null. */
  get addBlocker(): string | null {
    const step = this.#stepBlocker();
    if (step) return step;
    // They get the login that is stored, not the one being typed.
    return this.unsaved ? "Save or undo your changes first." : null;
  }

  /** Adds the picked databases of the server of this stored connection. */
  async addOthers(): Promise<void> {
    const { connectionId } = this.values;
    const { picked } = this.databases;
    if (connectionId === null || picked.length === 0 || this.addBlocker) return;
    if (!(await this.#addDatabases({ kind: "existing", connectionId }))) return;
    this.sameServer = [
      ...this.sameServer,
      ...(this.added?.connections.map((connection) => connection.database) ?? []),
    ];
    this.databases.clear();
  }

  async #addDatabases(source: DatabaseSource): Promise<boolean> {
    this.saving = true;
    this.failed = null;
    this.saved = null;
    this.added = null;
    try {
      const sent = await this.send({
        kind: "addDatabases",
        source,
        databases: [...this.databases.picked],
        listed: [...this.databases.listed],
      });
      if (!sent.ok) {
        this.#saveFailed(sent.error);
        return false;
      }
      const { added, failed } = sent.response;
      this.added = { connections: added, failed };
      announcer.say(
        failed
          ? `Added ${counted(added.length, "database", "databases")}. ${failed.database} could not be added.`
          : `Added ${counted(added.length, "database", "databases")}.`,
        failed ? "assertive" : "polite",
      );
      return true;
    } finally {
      this.saving = false;
    }
  }

  /** What the host asks the person about when this form is saved. */
  #saveWait(): NativeWait {
    if (this.lowering) return "lowering";
    if (this.opensReading) return "reading";
    return this.createsAccounts && !this.onThisComputer ? "accounts" : "none";
  }

  #saveFailed(detail: ServiceError): void {
    if (this.#secretRefused(detail)) return;
    this.failed = { step: "save", error: detail };
    if (detail.code === "NAME_TAKEN") {
      this.fields.tell("name", detail.message);
      this.#showProblems(["name"]);
    } else {
      this.focusAlert.request();
    }
    announcer.say(detail.message, "assertive");
  }

  async remove(): Promise<void> {
    const id = this.values.connectionId;
    if (!id || this.busy) return;
    this.removing = true;
    this.wait = "removal";
    this.failed = null;
    try {
      const sent = await this.send({ kind: "removeConnection", connectionId: id });
      if (!sent.ok) {
        this.failed = { step: "removal", error: sent.error };
        this.focusAlert.request();
        announcer.say(sent.error.message, "assertive");
        return;
      }
      this.removed = { name: this.values.name.trim() || "The connection" };
      this.secrets.drop();
      this.#adopt(cloneValues(this.values));
      announcer.say("The connection was removed.");
    } finally {
      this.removing = false;
      this.wait = "none";
    }
  }

  /** Lets the main window go on with a connection. Returns whether it was asked to. */
  async open({ id }: Connection): Promise<boolean> {
    if (this.opening) return false;
    this.opening = true;
    this.failed = null;
    try {
      const sent = await this.send({ kind: "showConnection", connectionId: id });
      if (sent.ok) return true;
      this.failed = { step: "opening", error: sent.error };
      announcer.say(sent.error.message, "assertive");
      return false;
    } finally {
      this.opening = false;
    }
  }

  /** The load that follows a conflict: the form starts again from what is stored now. */
  async reload(): Promise<void> {
    this.secrets.drop();
    this.checkSession.clear();
    this.failed = null;
    this.saved = null;
    this.fields.reset();
    await this.load();
  }

  /* ---------- closing ---------- */

  /** Asks before dropping input. Returns true when the window may close now. */
  requestClose(): boolean {
    if (this.unsaved) {
      this.closeAsk = true;
      return false;
    }
    return true;
  }

  keepEditing(): void {
    this.closeAsk = false;
  }

  dispose(): void {
    this.secrets.drop();
    this.#stopLink?.();
    this.#stopLink = null;
  }
}
