import {
  defaults,
  toServiceError,
  type CheckReport,
  type Connection,
  type ConnectionId,
  type Dialect,
  type FilePurpose,
  type HostKeyFinding,
  type IdentityFinding,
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
import { announcer } from "../announce.svelte";
import type { SetupClient } from "./client";
import { CheckSession } from "./check.svelte";
import { HostKeyPins } from "./pins.svelte";
import { SecretFields } from "./secrets.svelte";
import { checkedNote, checkSummary } from "./text";
import {
  blankValues,
  fieldInUse,
  fromDraft,
  isLowering,
  newRestrictedRow,
  portAfterEngineChange,
  toDraft,
  usesPassphrase,
  usesPassword,
  validateSecrets,
  validateValues,
  type FieldErrors,
  type FormValues,
  type SecretInput,
  type SecretKind,
} from "./form";

export interface SetupTarget {
  projectId: ProjectId | null;
  connectionId: ConnectionId | null;
}

export type SetupPhase = "loading" | "ready" | "failed";
/** What the page is waiting for the host to ask the person, in a dialog of its own. */
export type NativeWait = "none" | "lowering" | "removal";

export interface ProjectEditor {
  mode: "create" | "rename";
  name: string;
  busy: boolean;
}

export interface SavedNotice {
  connection: Connection;
  revisionChanged: boolean;
  created: boolean;
  /** `willBeLearned` after an edit means Mirno remembers the database it finds at the new address. */
  identity: IdentityFinding;
}

function errorOf(error: unknown): ServiceError {
  return toServiceError(error, "Something went wrong in the window. Try again.");
}

function cloneValues(values: FormValues): FormValues {
  return { ...values, restricted: values.restricted.map((row) => ({ ...row })) };
}

const FILE_FIELD: Record<FilePurpose, string> = {
  sqliteFile: "sqlitePath",
  caFile: "caFile",
  sshKeyFile: "sshKeyPath",
};

/** What the window assumes until the service answers: the same numbers the service starts from. */
function configuredLimits(): SetupLimits {
  const setup = defaults.setup;
  return {
    nameMaxChars: setup.nameMaxChars,
    projectNameMaxChars: setup.projectNameMaxChars,
    hostMaxChars: setup.hostMaxChars,
    identifierMaxChars: setup.identifierMaxChars,
    userMaxChars: setup.userMaxChars,
    pathMaxChars: setup.pathMaxChars,
    entryMaxChars: setup.entryMaxChars,
    restrictedColumnsMax: setup.restrictedColumnsMax,
  };
}

/**
 * Everything the setup window shows. All service traffic goes through `client`, which can send
 * setup requests and nothing else.
 *
 * Secret text lives in `password` and `passphrase` and in the field that edits it. It goes only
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

  limits = $state.raw<SetupLimits>(configuredLimits());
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

  touched = $state<Record<string, boolean>>({});
  attempted = $state(false);
  /** Errors from a request that concerned one field, such as a file chooser. */
  fieldProblems = $state<Record<string, string>>({});

  projectEditor = $state<ProjectEditor | null>(null);

  saving = $state(false);
  removing = $state(false);
  wait = $state<NativeWait>("none");
  saveError = $state.raw<ServiceError | null>(null);
  saved = $state.raw<SavedNotice | null>(null);
  removed = $state.raw<{ name: string } | null>(null);

  closeAsk = $state(false);
  closeHint = $state(false);
  choosing = $state<FilePurpose | null>(null);
  /** Bumped after a project was made or renamed, so focus can move on to the name. */
  focusName = $state(0);
  /** Bumped to move focus to the first field with a problem. */
  focusProblem = $state(0);
  /** Bumped to move focus to the alert that explains a failed save or removal. */
  focusAlert = $state(0);
  /** Bumped to move focus to the start of the check results. */
  focusResults = $state(0);

  #stopLink: (() => void) | null = null;

  get secretStates() {
    return this.secrets.states;
  }

  set secretStates(states) {
    this.secrets.states = states;
  }

  get password() {
    return this.secrets.password;
  }

  set password(input) {
    this.secrets.replace("password", input);
  }

  get passphrase() {
    return this.secrets.passphrase;
  }

  set passphrase(input) {
    this.secrets.replace("sshPassphrase", input);
  }

  get checking(): boolean {
    return this.checkSession.checking;
  }

  get report(): CheckReport | null {
    return this.checkSession.report;
  }

  get checkError(): ServiceError | null {
    return this.checkSession.error;
  }

  get differentChoice() {
    return this.checkSession.differentChoice;
  }

  set differentChoice(choice) {
    this.checkSession.differentChoice = choice;
  }

  get keyChangeConfirmed(): boolean {
    return this.checkSession.keyChangeConfirmed;
  }

  set keyChangeConfirmed(confirmed: boolean) {
    this.checkSession.keyChangeConfirmed = confirmed;
  }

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
    const sent = await this.#send({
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
    const values = fromDraft(response.draft);
    if (values.connectionId === null && values.projectId === null) {
      const own = response.projects.filter((project) => !project.sampleData);
      if (own.length === 1 && own[0]) values.projectId = own[0].id;
    }
    this.#adopt(values);
    this.phase = "ready";
    if (this.userProjects.length === 0 && values.connectionId === null) {
      this.projectEditor = { mode: "create", name: "", busy: false };
    }
  }

  /** Makes `values` the starting point the form is compared with. */
  #adopt(values: FormValues): void {
    this.values = values;
    this.pins.adopt(values);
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
  async #send<K extends SetupRequestKind>(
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

  get userProjects(): Project[] {
    return this.projects.filter((project) => !project.sampleData);
  }

  get project(): Project | null {
    return this.projects.find((project) => project.id === this.values.projectId) ?? null;
  }

  /** The pinned SSH host key for the host and port in the form, or empty when there is none. */
  get pinnedKey(): string {
    return this.pins.key;
  }

  /** True when keys are pinned, but none for the host and port in the form. */
  get pinnedKeyDropped(): boolean {
    return this.pins.dropped;
  }

  changedFrom(finding: HostKeyFinding): string | null {
    return this.pins.changedFrom(finding);
  }

  draft = $derived.by(() => toDraft({ ...this.values, sshHostKey: this.pinnedKey }));

  get lowering(): boolean {
    return this.original !== null && this.editing
      ? isLowering(this.original.environment, this.values.environment)
      : false;
  }

  /** Only a problem with a field in use can block. A hidden field's old answer waits for its return. */
  errors: FieldErrors = $derived.by(() => {
    const inUse = Object.fromEntries(
      Object.entries(this.fieldProblems).filter(([field]) => fieldInUse(this.values, field)),
    );
    return {
      ...validateValues(this.values, this.limits, { projectRequired: !this.editing }),
      ...validateSecrets(this.values, this.password, this.passphrase, this.limits),
      ...inUse,
    };
  });

  /** The problem to show beside a field: after the person leaves it or tries to continue. */
  problem(field: string): string | null {
    if (!(this.attempted || this.touched[field])) {
      return fieldInUse(this.values, field) ? (this.fieldProblems[field] ?? null) : null;
    }
    return this.errors[field] ?? null;
  }

  touch(field: string): void {
    if (!this.touched[field]) this.touched[field] = true;
  }

  clearProblem(field: string): void {
    if (this.fieldProblems[field]) {
      const { [field]: _gone, ...rest } = this.fieldProblems;
      this.fieldProblems = rest;
    }
  }

  formKey: string = $derived.by(() => {
    const draft = this.draft;
    return JSON.stringify([
      draft.endpoint,
      draft.restrictedColumns,
      usesPassword(this.values) ? this.secrets.edits("password") : 0,
      usesPassphrase(this.values) ? this.secrets.edits("sshPassphrase") : 0,
    ]);
  });

  /** The report matches what is in the form now. */
  get reportFresh(): boolean {
    return this.freshReport !== null;
  }

  get freshReport(): CheckReport | null {
    return this.checkSession.fresh(this.formKey);
  }

  dirty: boolean = $derived(
    JSON.stringify(this.values) !== this.#initial || this.pins.changed || this.secrets.touched,
  );

  /** Whether exactly the values in the form were checked, in words for the footer. */
  get checkNote(): { checked: boolean; text: string } {
    const fresh = this.freshReport;
    return {
      checked: fresh !== null,
      text: checkedNote(fresh, this.report !== null),
    };
  }

  /** A changed connection can be loaded again. A taken name cannot be helped that way. */
  get reloadOffered(): boolean {
    return this.saveError?.code === "CONFLICT" && this.editing;
  }

  get busy(): boolean {
    return this.saving || this.removing || this.checking;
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
    if (this.values.engine !== "sqlite" && this.values.ssh && this.pinnedKey === "") {
      return "Check the connection and confirm the SSH host key first.";
    }
    const report = this.freshReport;
    if (report?.outcome === "needsHostKey") {
      return "Confirm the SSH host key, or change the host, before saving.";
    }
    if (report?.identity === "different" && this.differentChoice !== "use") {
      return this.differentChoice === "decline"
        ? "You chose not to use the other database. Change the address and check again."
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

  addRestricted(): void {
    if (this.values.restricted.length >= this.limits.restrictedColumnsMax) return;
    this.values.restricted.push(newRestrictedRow());
  }

  removeRestricted(key: number): void {
    this.values.restricted = this.values.restricted.filter((row) => row.key !== key);
  }

  secret(kind: SecretKind): SecretInput {
    return this.secrets.input(kind);
  }

  secretState(kind: SecretKind): SecretState {
    return this.secrets.state(kind);
  }

  typeSecret(kind: SecretKind, text: string): void {
    this.clearProblem(kind);
    this.secrets.type(kind, text);
  }

  chooseSecretOption(kind: SecretKind, change: "keep" | "clear" | "set"): void {
    this.clearProblem(kind);
    this.secrets.choose(kind, change);
  }

  dropSecrets(): void {
    this.secrets.drop();
  }

  /* ---------- projects ---------- */

  beginProject(mode: "create" | "rename"): void {
    this.projectEditor = {
      mode,
      name: mode === "rename" ? (this.project?.name ?? "") : "",
      busy: false,
    };
    this.clearProblem("projectName");
  }

  cancelProject(): void {
    this.projectEditor = null;
    this.clearProblem("projectName");
  }

  async submitProject(): Promise<void> {
    const editor = this.projectEditor;
    if (!editor || editor.busy) return;
    const name = editor.name.trim();
    if (name === "") {
      this.fieldProblems = { ...this.fieldProblems, projectName: "Enter a name for the project." };
      this.touched["projectName"] = true;
      return;
    }
    if ([...name].length > this.limits.projectNameMaxChars) {
      this.fieldProblems = {
        ...this.fieldProblems,
        projectName: `Use at most ${this.limits.projectNameMaxChars} characters for the name.`,
      };
      this.touched["projectName"] = true;
      return;
    }
    this.clearProblem("projectName");
    editor.busy = true;
    if (editor.mode === "create") {
      const sent = await this.#send({ kind: "createProject", name });
      if (!sent.ok) return this.#projectFailed(editor, sent.error);
      this.projects = [...this.projects, sent.response.project];
      if (!this.editing) this.values.projectId = sent.response.project.id;
      announcer.say(`Created the project ${sent.response.project.name}.`);
    } else if (this.values.projectId) {
      const sent = await this.#send({
        kind: "renameProject",
        projectId: this.values.projectId,
        name,
      });
      if (!sent.ok) return this.#projectFailed(editor, sent.error);
      const { project } = sent.response;
      this.projects = this.projects.map((p) => (p.id === project.id ? project : p));
      announcer.say(`Renamed the project to ${project.name}.`);
    }
    this.projectEditor = null;
    this.focusName += 1;
  }

  #projectFailed(editor: ProjectEditor, detail: ServiceError): void {
    this.#problemFor("projectName", detail);
    editor.busy = false;
  }

  /** Shows a failure beside the field it concerned and says it aloud. */
  #problemFor(field: string, detail: ServiceError): void {
    this.fieldProblems = { ...this.fieldProblems, [field]: detail.message };
    this.touched[field] = true;
    announcer.say(detail.message, "assertive");
  }

  /* ---------- files ---------- */

  async chooseFile(purpose: FilePurpose): Promise<void> {
    if (this.choosing) return;
    const field = FILE_FIELD[purpose];
    this.choosing = purpose;
    this.clearProblem(field);
    try {
      const sent = await this.#send({ kind: "chooseFile", purpose });
      if (!sent.ok) {
        this.#problemFor(field, sent.error);
        return;
      }
      const { path } = sent.response;
      if (path !== null) {
        if (purpose === "sqliteFile") this.values.sqlitePath = path;
        else if (purpose === "caFile") this.values.caFile = path;
        else this.values.sshKeyPath = path;
        this.touched[field] = true;
      }
    } finally {
      this.choosing = null;
    }
  }

  /* ---------- check ---------- */

  /** True when the early checks pass. Otherwise the problems show and focus moves to the first. */
  #validateOrFocus(): boolean {
    this.attempted = true;
    const count = Object.keys(this.errors).length;
    if (count === 0) return true;
    this.focusProblem += 1;
    announcer.say(
      `${count} ${count === 1 ? "field needs" : "fields need"} attention before this can go on.`,
      "assertive",
    );
    return false;
  }

  /**
   * The service says when a stored secret belongs to something else now. The window does not
   * work that out itself: the answer lands beside the secret, which then asks for a new one.
   */
  #secretRefused(detail: ServiceError): boolean {
    const kind: SecretKind | null =
      detail.code === "PASSWORD_NEEDED"
        ? "password"
        : detail.code === "PASSPHRASE_NEEDED"
          ? "sshPassphrase"
          : null;
    if (!kind) return false;
    this.fieldProblems = { ...this.fieldProblems, [kind]: detail.message };
    this.touched[kind] = true;
    this.secrets.demandNew(kind);
    this.attempted = true;
    this.focusProblem += 1;
    announcer.say(detail.message, "assertive");
    return true;
  }

  /** The service decides again at every attempt, so an earlier refusal never lingers. */
  #forgetSecretProblems(): void {
    const { password: _p, sshPassphrase: _s, ...rest } = this.fieldProblems;
    this.fieldProblems = rest;
  }

  async check(): Promise<void> {
    if (this.checkBlocker) return;
    this.#forgetSecretProblems();
    if (!this.#validateOrFocus()) return;
    const session = this.checkSession;
    session.checking = true;
    session.error = null;
    this.saveError = null;
    const key = this.formKey;
    try {
      const sent = await this.#send({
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
      session.record(sent.response.report, key);
      announcer.say(
        checkSummary(sent.response.report),
        sent.response.report.outcome === "failed" ? "assertive" : "polite",
      );
      this.focusResults += 1;
    } finally {
      session.checking = false;
    }
  }

  /** The person compared the fingerprint and trusts it. The check then goes on with the key pinned. */
  async acceptHostKey(): Promise<void> {
    const finding = this.freshReport?.hostKey;
    if (!finding || this.busy) return;
    if (this.changedFrom(finding) !== null && !this.keyChangeConfirmed) return;
    this.pins.pin(finding.fingerprint);
    this.touched["sshHost"] = true;
    await this.check();
  }

  /* ---------- save and remove ---------- */

  async save(): Promise<void> {
    const blocker = this.saveBlocker;
    if (blocker) {
      this.attempted = true;
      announcer.say(blocker, "assertive");
      return;
    }
    this.#forgetSecretProblems();
    if (!this.#validateOrFocus()) return;
    this.saving = true;
    this.saveError = null;
    this.saved = null;
    this.wait = this.lowering ? "lowering" : "none";
    const wasNew = !this.editing;
    const fresh = this.freshReport;
    // What the report showed, so only that database is accepted.
    const accepted =
      fresh?.identity === "different" && this.differentChoice === "use" ? fresh : null;
    // Everything the request carries is taken now. The form stays editable while it runs, and
    // only what was sent counts as saved afterwards.
    const sentValues = cloneValues(this.values);
    const sentPins = this.pins.snapshot();
    const sentSecrets = this.secrets.snapshot();
    const sentKey = this.formKey;
    try {
      const sent = await this.#send({
        kind: "saveDraft",
        draft: this.draft,
        secrets: this.secrets.changes(sentValues, sentSecrets),
        acceptDatabase: accepted?.identityToken ?? null,
        keepSecretsForSessionOnly: this.sessionOnly || !this.secureStorage.available,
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
      }
      this.secrets.states = response.secrets;
      this.secrets.dropSent(sentSecrets);
      this.#markSaved(sentValues, sentPins);
      // The typed secrets are gone from the form, so its key changed without an edit. The report
      // still holds only when it is about exactly what was saved.
      this.checkSession.rekey(checkedAsSent ? this.formKey : null);
      this.saved = {
        connection,
        revisionChanged: response.revisionChanged,
        created: wasNew,
        identity: response.identity,
      };
      // The decision was made for this report and is carried out. Another check says what
      // answers now.
      if (accepted) this.checkSession.clear();
      this.differentChoice = null;
      announcer.say(`Saved ${connection.name}.`);
    } finally {
      this.saving = false;
      this.wait = "none";
    }
  }

  #saveFailed(detail: ServiceError): void {
    if (this.#secretRefused(detail)) return;
    this.saveError = detail;
    if (detail.code === "NAME_TAKEN") {
      this.fieldProblems = { ...this.fieldProblems, name: detail.message };
      this.touched["name"] = true;
      this.attempted = true;
      this.focusProblem += 1;
    } else {
      this.focusAlert += 1;
    }
    announcer.say(detail.message, "assertive");
  }

  async remove(): Promise<void> {
    const id = this.values.connectionId;
    if (!id || this.busy) return;
    this.removing = true;
    this.wait = "removal";
    this.saveError = null;
    try {
      const sent = await this.#send({ kind: "removeConnection", connectionId: id });
      if (!sent.ok) {
        this.saveError = sent.error;
        this.focusAlert += 1;
        announcer.say(sent.error.message, "assertive");
        return;
      }
      this.removed = { name: this.values.name.trim() || "The connection" };
      this.dropSecrets();
      this.#adopt(cloneValues(this.values));
      announcer.say("The connection was removed.");
    } finally {
      this.removing = false;
      this.wait = "none";
    }
  }

  /** The load that follows a conflict: the form starts again from what is stored now. */
  async reload(): Promise<void> {
    this.dropSecrets();
    this.checkSession.clear();
    this.saveError = null;
    this.saved = null;
    this.attempted = false;
    this.touched = {};
    this.fieldProblems = {};
    await this.load();
  }

  /* ---------- closing ---------- */

  /** Asks before dropping input. Returns true when the window may close now. */
  requestClose(): boolean {
    if (this.dirty && !this.removed) {
      this.closeAsk = true;
      return false;
    }
    return true;
  }

  keepEditing(): void {
    this.closeAsk = false;
  }

  dispose(): void {
    this.dropSecrets();
    this.#stopLink?.();
    this.#stopLink = null;
  }
}
