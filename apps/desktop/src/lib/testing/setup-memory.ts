import {
  defaults,
  limitsFromDefaults,
  type CheckReport,
  type Connection,
  type ConnectionDraft,
  type DraftSecrets,
  type FoundTable,
  type Project,
  type SecretStates,
  type SecureStorage,
  type ServiceError,
  type SetupOutcome,
  type SetupRequest,
  type SetupResponse,
  type SetupTransport,
} from "@mirno/contracts";
import { eachSecret, type EachSecret } from "../setup/secret-input";
import { sleep } from "./memory/failure";

/**
 * An in-memory setup service for tests and the fixture gallery. It answers like the real one in
 * shape only. Every request is kept in `requests`, so a test can look at what was sent.
 */
export interface MemorySetupOptions {
  draft?: ConnectionDraft;
  /** What is held. A secret that is left out is not set. */
  secrets?: Partial<SecretStates>;
  projects?: Project[];
  /** Databases that other connections were picked for from the same server. */
  sameServer?: string[];
  secureStorage?: SecureStorage;
  /** Answers for `checkDraft`, one per call. The last one answers every later call. */
  reports?: CheckReport[];
  /** Errors for `saveDraft`, one per call, then it succeeds. */
  saveErrors?: ServiceError[];
  removeError?: ServiceError;
  /** The answer to every check that could not run at all. */
  checkError?: ServiceError;
  loadError?: ServiceError;
  /** The answer to every wish to go on with a connection in the main window. */
  showError?: ServiceError;
  /**
   * Secrets the service would refuse to keep for the values in the form, as it does when the host
   * or user changed. A check or save that keeps one is answered with the refusal.
   */
  refuseKeep?: Partial<EachSecret<boolean>>;
  /** Time every request takes, so a waiting state can be seen. */
  delayMs?: number;
  /** Time a removal or a save that needs a yes outside the window waits for the native dialog. */
  confirmMs?: number;
}

export interface MemorySetup extends SetupTransport {
  readonly requests: SetupRequest[];
  linkListeners: Set<(connected: boolean) => void>;
  /** Simulates the link dropping and coming back. */
  setLink(connected: boolean): void;
}

export function newDraft(projectId: string | null = null): ConnectionDraft {
  return {
    connectionId: null,
    projectId,
    baseRevision: null,
    name: "",
    environment: "unclassified",
    endpoint: {
      kind: "postgres",
      server: {
        host: "",
        port: defaults.setup.defaultPorts.postgres,
        database: "",
        schema: null,
        user: "",
        changeUser: null,
        tls: { kind: "verify", caFile: null },
        ssh: null,
      },
    },
    agentReads: "ask",
    restrictedColumns: [],
    followsReplaced: false,
  };
}

const column = (name: string, looksSensitive = false) => ({ name, looksSensitive });

/** What a check of the sample database finds. */
export const FOUND_TABLES: FoundTable[] = [
  {
    name: "accounts",
    columns: [
      column("id"),
      column("email"),
      column("password_hash", true),
      column("recovery_code", true),
    ],
  },
  { name: "invoices", columns: [column("id"), column("account_id"), column("total")] },
];

export const SAMPLE_PROJECTS: Project[] = [
  { id: "prj_mine", name: "Billing", defaultConnectionId: null, sampleData: false },
  { id: "prj_lumen", name: "Lumen", defaultConnectionId: "con_lumen_local", sampleData: true },
];

/** What the memory service names the database that answered. The window treats it as opaque. */
export const TOKEN = "token-of-the-database-that-answered";

export function passedReport(overrides: Partial<CheckReport> = {}): CheckReport {
  return {
    outcome: "connected",
    steps: [
      { step: "connect", status: "passed", message: "Connected." },
      { step: "catalog", status: "passed", message: "Read 12 tables and views." },
      {
        step: "identity",
        status: "passed",
        message: "New database. It will be learned on first use.",
      },
      { step: "agentAccess", status: "passed", message: "The account is a verified reader." },
    ],
    hostKey: null,
    server: { serverVersion: "PostgreSQL 16.4", database: "billing" },
    identity: "willBeLearned",
    identityToken: TOKEN,
    agentAccess: { kind: "allowed" },
    accountCreation: { kind: "impossible", reason: "This login cannot create accounts." },
    accessScript: { kind: "notNeeded" },
    changeScript: { kind: "notNeeded" },
    databases: null,
    newDatabases: [],
    tables: FOUND_TABLES,
    ...overrides,
  };
}

export const FINGERPRINT = "SHA256:abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNO0";
export const OTHER_FINGERPRINT = "SHA256:ZYXWVUTSRQPONMLKJIHGFEDCBAzyxwvutsrqponml1";

function connectionFor(draft: ConnectionDraft, id: string): Connection {
  const server = draft.endpoint.kind === "sqlite" ? null : draft.endpoint.server;
  return {
    id,
    projectId: draft.projectId ?? "prj_mine",
    name: draft.name,
    environment: draft.environment,
    dialect: draft.endpoint.kind,
    revision: (draft.baseRevision ?? 0) + 1,
    endpoint: server
      ? `${server.tls.kind === "unencrypted" ? "Unencrypted: " : ""}${server.host}:${server.port}`
      : draft.endpoint.kind === "sqlite"
        ? draft.endpoint.path
        : "",
    database: server?.database ?? "file",
    permission: "readOnly",
    agentReads: draft.agentReads,
    userDefined: true,
    missing: false,
    newOnServer: 0,
    status: { kind: "disconnected" },
    capabilities: {
      introspection: { kind: "available" },
      cancellation: { kind: "available" },
      safeReads: { kind: "available" },
      explain: { kind: "available" },
      transactionalWrites: { kind: "available" },
      recovery: { kind: "available" },
    },
  } as Connection;
}

const sharedWith = (names: string[] | undefined) =>
  names && names.length > 0 ? { changed: names, failed: [] } : null;

export function createMemorySetupTransport(options: MemorySetupOptions = {}): MemorySetup {
  const requests: SetupRequest[] = [];
  const reports = options.reports ?? [passedReport()];
  const saveErrors = [...(options.saveErrors ?? [])];
  const projects = [...(options.projects ?? SAMPLE_PROJECTS)];
  const linkListeners = new Set<(connected: boolean) => void>();
  let checks = 0;

  const held = (): SecretStates => eachSecret((kind) => options.secrets?.[kind] ?? "notSet");
  const ok = (response: SetupResponse): SetupOutcome => ({ kind: "ok", response });
  const fail = (error: ServiceError): SetupOutcome => ({ kind: "error", error });

  function refusal(secrets: DraftSecrets) {
    if (options.refuseKeep?.password && secrets.password.kind === "keep") {
      return fail({
        code: "PASSWORD_NEEDED",
        message: "Enter the password again. The stored one belongs to another server.",
      });
    }
    if (options.refuseKeep?.changePassword && secrets.changePassword.kind === "keep") {
      return fail({
        code: "CHANGE_PASSWORD_NEEDED",
        message:
          "Enter the password of the account for changes again. The stored one belongs to another server.",
      });
    }
    if (options.refuseKeep?.sshPassphrase && secrets.sshPassphrase.kind === "keep") {
      return fail({
        code: "PASSPHRASE_NEEDED",
        message: "Enter the SSH key passphrase again. The stored one belongs to another key.",
      });
    }
    return null;
  }

  async function answer(request: SetupRequest): Promise<SetupOutcome> {
    switch (request.kind) {
      case "loadDraft": {
        if (options.loadError) return fail(options.loadError);
        const draft = options.draft ?? newDraft(request.projectId);
        return ok({
          kind: "loadDraft",
          draft,
          secrets: held(),
          sameServer: options.sameServer ?? [],
          projects: [...projects],
          limits: limitsFromDefaults(),
          secureStorage: options.secureStorage ?? { available: true, reason: null },
        });
      }
      case "checkDraft": {
        if (options.checkError) return fail(options.checkError);
        // The service checks nothing that it could not save.
        if (request.draft.name.trim() === "") {
          return fail({ code: "INVALID_REQUEST", message: "Fill in the name." });
        }
        const refused = refusal(request.secrets);
        if (refused) return refused;
        const report = reports[Math.min(checks, reports.length - 1)] as CheckReport;
        checks += 1;
        return ok({ kind: "checkDraft", report });
      }
      case "saveDraft": {
        const refused = refusal(request.secrets);
        if (refused) return refused;
        const error = saveErrors.shift();
        if (error) return fail(error);
        if (options.confirmMs) await sleep(options.confirmMs);
        return ok({
          kind: "saveDraft",
          connection: connectionFor(request.draft, request.draft.connectionId ?? "con_new"),
          secrets: eachSecret((kind) => {
            if (request.secrets[kind].kind !== "set") return held()[kind];
            return request.keepSecretsForSessionOnly ? "sessionOnly" : "stored";
          }),
          revisionChanged: request.draft.connectionId !== null,
          identity:
            request.acceptDatabase !== null || request.draft.connectionId !== null
              ? "same"
              : "willBeLearned",
          accounts: request.createAccounts
            ? {
                reader: "mirno_reader_1a2b3c4d",
                change: "mirno_writer_5e6f7a8b",
                changeRefused: null,
              }
            : null,
          sameServer:
            request.draft.connectionId !== null && request.secrets.password.kind === "set"
              ? sharedWith(options.sameServer)
              : null,
        });
      }
      case "addDatabases": {
        const error = saveErrors.shift();
        if (error) return fail(error);
        const { source } = request;
        const draft = source.kind === "new" ? source.draft : (options.draft ?? newDraft());
        const server = { id: "srv_new", name: draft.name };
        return ok({
          kind: "addDatabases",
          added: request.databases.map((database) => ({
            ...connectionFor(draft, `con_${database}`),
            name: database,
            database,
            server,
          })),
          failed: null,
        });
      }
      case "removeConnection":
        if (options.confirmMs) await sleep(options.confirmMs);
        if (options.removeError) return fail(options.removeError);
        return ok({ kind: "removeConnection", connectionId: request.connectionId });
      case "showConnection":
        if (options.showError) return fail(options.showError);
        return ok({ kind: "showConnection", connectionId: request.connectionId });
      case "createProject": {
        if (projects.some((p) => p.name === request.name)) {
          return fail({ code: "NAME_TAKEN", message: "A project with this name exists." });
        }
        const project: Project = {
          id: `prj_${projects.length + 1}`,
          name: request.name,
          defaultConnectionId: null,
          sampleData: false,
        };
        projects.push(project);
        return ok({ kind: "createProject", project });
      }
      case "renameProject": {
        const at = projects.findIndex((p) => p.id === request.projectId);
        const current = projects[at];
        if (!current) return fail({ code: "NOT_FOUND", message: "That project does not exist." });
        const project = { ...current, name: request.name };
        projects[at] = project;
        return ok({ kind: "renameProject", project });
      }
      case "chooseFile":
        return ok({
          kind: "chooseFile",
          path: request.purpose === "sqliteFile" ? "/data/sample/billing.sqlite" : "/data/ca.pem",
        });
    }
  }

  return {
    requests,
    linkListeners,
    setLink(connected) {
      for (const listener of [...linkListeners]) listener(connected);
    },
    async send(request) {
      requests.push(structuredClone(request));
      if (options.delayMs) await sleep(options.delayMs);
      return answer(request);
    },
    onLink(listener) {
      linkListeners.add(listener);
      return () => {
        linkListeners.delete(listener);
      };
    },
  };
}
