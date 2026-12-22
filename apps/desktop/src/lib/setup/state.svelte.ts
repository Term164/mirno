import {
  defaults,
  MirnoError,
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
  type SecretStates,
  type SecureStorage,
  type ServiceError,
  type SetupLimits,
} from "@mirno/contracts";
import { announcer } from "../announce.svelte";
import type { SetupClient } from "./client";
import { checkedNote, checkSummary } from "./text";
import {
  blankValues,
  fieldInUse,
  fromDraft,
  isLowering,
  newRestrictedRow,
  noSecretInput,
  portAfterEngineChange,
  secretChanges,
  secretTouched,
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
  if (error instanceof MirnoError) return error.detail;
  return { code: "INTERNAL", message: "Something went wrong in the window. Try again." };
}

/** A small, fast, non-cryptographic fold. It tells two typed texts apart and reveals neither. */
function fold(text: string): number {
  let hash = 2166136261;
  for (let i = 0; i < text.length; i += 1) {
    hash ^= text.charCodeAt(i);
    hash = Math.imul(hash, 16777619);
  }
  return hash >>> 0;
}

function signature(input: SecretInput): string {
  return `${input.change}:${input.text.length}:${fold(input.text)}`;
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

function sameSecret(a: SecretInput, b: SecretInput): boolean {
  return a.change === b.change && a.text === b.text;
}

function hostPortOf(values: FormValues): string {
  return `${values.sshHost.trim().toLowerCase()}|${values.sshPort.trim()}`;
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
  secretStates = $state.raw<SecretStates>({ password: "notSet", sshPassphrase: "notSet" });

  values = $state<FormValues>(blankValues());
  original = $state.raw<FormValues | null>(null);
  #initial = $state.raw("");
  /** Host keys the person accepted, or that came with the loaded draft, by SSH host and port. */
  #pins = $state.raw<Record<string, string>>({});
  #initialPins = $state.raw("{}");
  #savedPins: Record<string, string> = {};

  password = $state<SecretInput>(noSecretInput());
  passphrase = $state<SecretInput>(noSecretInput());
  sessionOnly = $state(false);

  touched = $state<Record<string, boolean>>({});
  attempted = $state(false);
  /** Errors from a request that concerned one field, such as a file chooser. */
  fieldProblems = $state<Record<string, string>>({});

  projectEditor = $state<ProjectEditor | null>(null);

  checking = $state(false);
  report = $state.raw<CheckReport | null>(null);
  #reportKey = $state.raw<string | null>(null);
  checkError = $state.raw<ServiceError | null>(null);
  /** The decision about another database answering. Nothing is chosen until the person chooses. */
  differentChoice = $state<"use" | "decline" | null>(null);
  keyChangeConfirmed = $state(false);

  saving = $state(false);
  removing = $state(false);
  wait = $state<NativeWait>("none");
  saveError = $state.raw<ServiceError | null>(null);
  saved = $state.raw<SavedNotice | null>(null);
  removed = $state.raw<{ name: string } | null>(null);

  closeAsk = $state(false);
  closeHint = $state(false);
  choosing = $state<FilePurpose | null>(null);
  /** Bumped to move focus to the first field with a problem. */
  /** Bumped after a project was made or renamed, so focus can move on to the name. */
  focusName = $state(0);
  focusProblem = $state(0);
  /** Bumped to move focus to the alert that explains a failed save or removal. */
  focusAlert = $state(0);
  /** Bumped to move focus to the start of the check results. */
  focusResults = $state(0);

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
    try {
      const response = await this.client.request({
        kind: "loadDraft",
        projectId: this.target.projectId,
        connectionId: this.target.connectionId,
      });
      this.limits = response.limits;
      this.secureStorage = response.secureStorage;
      this.projects = response.projects;
      this.secretStates = response.secrets;
      const values = fromDraft(response.draft);
      if (values.connectionId === null && values.projectId === null) {
        const own = response.projects.filter((project) => !project.sampleData);
        if (own.length === 1 && own[0]) values.projectId = own[0].id;
      }
      this.#adopt(values);
      this.phase = "ready";
      this.serviceGone = false;
      if (this.userProjects.length === 0 && values.connectionId === null) {
        this.projectEditor = { mode: "create", name: "", busy: false };
      }
    } catch (error) {
      this.#noteFailure(errorOf(error));
      this.failure = errorOf(error);
      this.phase = "failed";
    }
  }

  /** Makes `values` the starting point the form is compared with. */
  #adopt(values: FormValues): void {
    this.values = values;
    this.#markSaved(
      values,
      values.sshHostKey === "" ? {} : { [hostPortOf(values)]: values.sshHostKey },
    );
    this.#pins = { ...this.#savedPins };
  }

  /** Records which values the service holds. Later edits in the form stay unsaved. */
  #markSaved(values: FormValues, pins: Record<string, string>): void {
    this.original = cloneValues(values);
    this.#initial = JSON.stringify(values);
    this.#savedPins = pins;
    this.#initialPins = JSON.stringify(pins);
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
    return this.#pins[hostPortOf(this.values)] ?? "";
  }

  /** True when keys are pinned, but none for the host and port in the form. */
  get pinnedKeyDropped(): boolean {
    return this.pinnedKey === "" && Object.keys(this.#pins).length > 0;
  }

  /**
   * The key a changed host key replaces, or null for a first-time key. The service's answer
   * decides. The form's own pin for this host and port adds a warning the service could not know.
   */
  changedFrom(finding: HostKeyFinding): string | null {
    if (finding.pinnedFingerprint !== null) return finding.pinnedFingerprint;
    const known = this.pinnedKey;
    return known !== "" && known !== finding.fingerprint ? known : null;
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
      usesPassword(this.values) ? signature(this.password) : "",
      usesPassphrase(this.values) ? signature(this.passphrase) : "",
    ]);
  });

  /** The report matches what is in the form now. */
  get reportFresh(): boolean {
    return this.report !== null && this.#reportKey === this.formKey;
  }

  get freshReport(): CheckReport | null {
    return this.reportFresh ? this.report : null;
  }

  dirty: boolean = $derived(
    JSON.stringify(this.values) !== this.#initial ||
      JSON.stringify(this.#pins) !== this.#initialPins ||
      secretTouched(this.password) ||
      secretTouched(this.passphrase),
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

  /** Why Save cannot be pressed yet, in words. `null` when it can. */
  get saveBlocker(): string | null {
    if (this.phase !== "ready") return "The connection is still loading.";
    if (this.removed) return "This connection was removed.";
    if (this.busy) return "Wait for the current step to finish.";
    if (this.link === "disconnected") return "Mirno's service is not reachable.";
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
    if (this.phase !== "ready") return "The connection is still loading.";
    if (this.removed) return "This connection was removed.";
    if (this.busy) return "Wait for the current step to finish.";
    if (this.link === "disconnected") return "Mirno's service is not reachable.";
    return null;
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

  /** Typing into a secret that is not yet set chooses to set it. Emptying it goes back to keep. */
  secret(kind: SecretKind): SecretInput {
    return kind === "password" ? this.password : this.passphrase;
  }

  secretState(kind: SecretKind): SecretState {
    return kind === "password" ? this.secretStates.password : this.secretStates.sshPassphrase;
  }

  typeSecret(kind: SecretKind, text: string): void {
    const input = this.secret(kind);
    this.clearProblem(kind);
    input.text = text;
    if (input.change === "clear") return;
    input.change = text === "" && this.secretState(kind) === "notSet" ? "keep" : "set";
  }

  chooseSecretOption(kind: SecretKind, change: "keep" | "clear" | "set"): void {
    const input = this.secret(kind);
    this.clearProblem(kind);
    input.change = change;
    if (change !== "set") input.text = "";
  }

  dropSecrets(): void {
    this.password = noSecretInput();
    this.passphrase = noSecretInput();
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
    try {
      if (editor.mode === "create") {
        const response = await this.client.request({ kind: "createProject", name });
        this.projects = [...this.projects, response.project];
        if (!this.editing) this.values.projectId = response.project.id;
        announcer.say(`Created the project ${response.project.name}.`);
      } else if (this.values.projectId) {
        const response = await this.client.request({
          kind: "renameProject",
          projectId: this.values.projectId,
          name,
        });
        this.projects = this.projects.map((p) =>
          p.id === response.project.id ? response.project : p,
        );
        announcer.say(`Renamed the project to ${response.project.name}.`);
      }
      this.projectEditor = null;
      this.focusName += 1;
      this.serviceGone = false;
    } catch (error) {
      const detail = errorOf(error);
      this.#noteFailure(detail);
      this.fieldProblems = { ...this.fieldProblems, projectName: detail.message };
      this.touched["projectName"] = true;
      editor.busy = false;
      announcer.say(detail.message, "assertive");
    }
  }

  /* ---------- files ---------- */

  async chooseFile(purpose: FilePurpose): Promise<void> {
    if (this.choosing) return;
    const field = FILE_FIELD[purpose];
    this.choosing = purpose;
    this.clearProblem(field);
    try {
      const response = await this.client.request({ kind: "chooseFile", purpose });
      if (response.path !== null) {
        if (purpose === "sqliteFile") this.values.sqlitePath = response.path;
        else if (purpose === "caFile") this.values.caFile = response.path;
        else this.values.sshKeyPath = response.path;
        this.touched[field] = true;
      }
      this.serviceGone = false;
    } catch (error) {
      const detail = errorOf(error);
      this.#noteFailure(detail);
      this.fieldProblems = { ...this.fieldProblems, [field]: detail.message };
      this.touched[field] = true;
      announcer.say(detail.message, "assertive");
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
    this.secret(kind).change = "set";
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
    this.checking = true;
    this.checkError = null;
    this.saveError = null;
    const key = this.formKey;
    try {
      const response = await this.client.request({
        kind: "checkDraft",
        draft: this.draft,
        secrets: secretChanges(this.values, this.password, this.passphrase, this.secretStates),
      });
      this.report = response.report;
      this.#reportKey = key;
      this.differentChoice = null;
      this.keyChangeConfirmed = false;
      this.serviceGone = false;
      announcer.say(
        checkSummary(response.report),
        response.report.outcome === "failed" ? "assertive" : "polite",
      );
      this.focusResults += 1;
    } catch (error) {
      const detail = errorOf(error);
      this.#noteFailure(detail);
      if (!this.#secretRefused(detail)) {
        this.checkError = detail;
        announcer.say(detail.message, "assertive");
      }
    } finally {
      this.checking = false;
    }
  }

  /** The person compared the fingerprint and trusts it. The check then goes on with the key pinned. */
  async acceptHostKey(): Promise<void> {
    const finding = this.freshReport?.hostKey;
    if (!finding || this.busy) return;
    if (this.changedFrom(finding) !== null && !this.keyChangeConfirmed) return;
    this.#pins = { ...this.#pins, [hostPortOf(this.values)]: finding.fingerprint };
    this.touched["sshHost"] = true;
    await this.check();
  }

  /* ---------- save and remove ---------- */

  async save(): Promise<void> {
    if (this.saveBlocker) {
      this.attempted = true;
      announcer.say(this.saveBlocker, "assertive");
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
    const accepted = fresh?.identity === "different" && this.differentChoice === "use";
    // Everything the request carries is taken now. The form stays editable while it runs, and
    // only what was sent counts as saved afterwards.
    const sentValues = cloneValues(this.values);
    const sentPins = { ...this.#pins };
    const sentPassword = { ...this.password };
    const sentPassphrase = { ...this.passphrase };
    const sentKey = this.formKey;
    try {
      const response = await this.client.request({
        kind: "saveDraft",
        draft: this.draft,
        secrets: secretChanges(sentValues, sentPassword, sentPassphrase, this.secretStates),
        // What the report showed, so only that database is accepted.
        acceptDatabase:
          fresh?.identity === "different" && this.differentChoice === "use"
            ? fresh.identityToken
            : null,
        keepSecretsForSessionOnly: this.sessionOnly || !this.secureStorage.available,
      });
      const connection = response.connection;
      const checkedAsSent = this.#reportKey === sentKey && this.formKey === sentKey;
      for (const target of [this.values, sentValues]) {
        target.connectionId = connection.id;
        target.projectId = connection.projectId;
        target.baseRevision = connection.revision;
      }
      this.secretStates = response.secrets;
      if (sameSecret(this.password, sentPassword)) this.password = noSecretInput();
      if (sameSecret(this.passphrase, sentPassphrase)) this.passphrase = noSecretInput();
      this.#markSaved(sentValues, sentPins);
      // The typed secrets are gone from the form, so its key changed without an edit. The report
      // still holds only when it is about exactly what was saved.
      this.#reportKey = checkedAsSent ? this.formKey : null;
      this.saved = {
        connection,
        revisionChanged: response.revisionChanged,
        created: wasNew,
        identity: response.identity,
      };
      if (accepted) {
        // The decision was made for this report and is carried out. Another check says what
        // answers now.
        this.report = null;
        this.#reportKey = null;
      }
      this.differentChoice = null;
      this.serviceGone = false;
      announcer.say(`Saved ${connection.name}.`);
    } catch (error) {
      const detail = errorOf(error);
      this.#noteFailure(detail);
      if (!this.#secretRefused(detail)) {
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
    } finally {
      this.saving = false;
      this.wait = "none";
    }
  }

  async remove(): Promise<void> {
    const id = this.values.connectionId;
    if (!id || this.busy) return;
    this.removing = true;
    this.wait = "removal";
    this.saveError = null;
    try {
      await this.client.request({ kind: "removeConnection", connectionId: id });
      this.removed = { name: this.values.name.trim() || "The connection" };
      this.dropSecrets();
      this.#adopt(cloneValues(this.values));
      this.serviceGone = false;
      announcer.say("The connection was removed.");
    } catch (error) {
      const detail = errorOf(error);
      this.#noteFailure(detail);
      this.saveError = detail;
      this.focusAlert += 1;
      announcer.say(detail.message, "assertive");
    } finally {
      this.removing = false;
      this.wait = "none";
    }
  }

  /** The load that follows a conflict: the form starts again from what is stored now. */
  async reload(): Promise<void> {
    this.dropSecrets();
    this.report = null;
    this.#reportKey = null;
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
