import type { Cell, SavedQuery } from "@mirno/contracts";
import { analyze } from "../analyze";
import { keptPages, shownBy } from "../edits";
import { Failure, sleep } from "../failure";
import { followRow } from "../follow";
import type { Handlers } from "./types";

const PLAN_NOTE = "This is a plan estimate. The query was not run and nothing was measured.";

export const artifactHandlers = {
  listArtifacts: (service, request) => ({
    kind: "listArtifacts",
    artifacts: [...service.artifacts.values()].filter(
      (a) => a.target.projectId === request.projectId && !service.closedArtifacts.has(a.id),
    ),
  }),
  getArtifact: (service, request) => ({
    kind: "getArtifact",
    artifact: service.artifactOf(request.artifactId),
  }),
  openArtifact: (service, request) => {
    const artifact = service.artifactOf(request.artifactId);
    service.closedArtifacts.delete(artifact.id);
    return { kind: "openArtifact", artifact };
  },
  createArtifact: (service, request) => ({
    kind: "createArtifact",
    artifact: service.createArtifact(
      request.connectionId,
      request.threadId,
      request.title,
      request.sql,
      request.params,
    ),
  }),
  updateDraft: (service, request) => {
    const artifact = service.artifactOf(request.artifactId);
    const next = {
      ...artifact,
      title: request.title ?? artifact.title,
      draftSql: request.sql,
      draftParams: request.params,
    };
    service.artifacts.set(next.id, next);
    return { kind: "updateDraft", artifact: next };
  },
  setChart: (service, request) => {
    const artifact = service.artifactOf(request.artifactId);
    const next = {
      ...artifact,
      versions: artifact.versions.map((v) =>
        v.version === request.version ? { ...v, chart: request.chart } : v,
      ),
    };
    service.artifacts.set(next.id, next);
    return { kind: "setChart", artifact: next };
  },
  copyArtifact: (service, request) => {
    const source = service.artifactOf(request.artifactId);
    const copy = service.createArtifact(
      request.connectionId,
      null,
      source.title,
      source.draftSql,
      source.draftParams,
      source.target.connectionId,
    );
    return { kind: "copyArtifact", artifact: copy };
  },
  closeArtifact: (service, request) => {
    service.closedArtifacts.add(service.artifactOf(request.artifactId).id);
    return { kind: "closeArtifact" };
  },
  analyzeSql: (_service, request) => ({ kind: "analyzeSql", statements: analyze(request.sql) }),
  runArtifact: async (service, request) => {
    const artifact = service.artifactOf(request.artifactId);
    if (service.closedArtifacts.has(artifact.id))
      throw new Failure({
        code: "CONFLICT",
        message: "This tab is closed. Reopen it to run it.",
      });
    const { queryId, version } = await service.queries.runQuery(
      artifact,
      request.sql,
      request.params,
    );
    return { kind: "runArtifact", queryId, version };
  },
  cancelQuery: (service, request) => {
    service.queries.cancel(request.queryId);
    return { kind: "cancelQuery" };
  },
  acknowledgeBatch: (service, request) => {
    service.queries.unacknowledged.get(request.queryId)?.delete(request.sequence);
    return { kind: "acknowledgeBatch" };
  },
  getPage: (service, request) => {
    const pages = keptPages(service, request.resultId);
    const rows = pages[request.sequence];
    if (!rows) throw new Failure({ code: "NOT_FOUND", message: "That page does not exist." });
    const firstRow = pages.slice(0, request.sequence).reduce((sum, p) => sum + p.length, 0);
    return {
      kind: "getPage",
      page: { resultId: request.resultId, sequence: request.sequence, firstRow, rows },
    };
  },
  getCellValue: (service, request) => {
    const { version, pages } = shownBy(service, request.resultId);
    const at = version.result?.columns.findIndex((column) => column.id === request.columnId) ?? -1;
    const cell = pages.flat()[request.row]?.[at];
    if (cell?.t !== "text" || !cell.truncated)
      throw new Failure({ code: "INVALID_REQUEST", message: "That value is not cut off." });
    throw new Failure({
      code: "RESULT_EXPIRED",
      message: "This value is too long to show in full. Select a part of it in the query.",
    });
  },
  followRow: (service, { resultId, row, link }) => ({
    kind: "followRow",
    found: followRow(service, resultId, row, link),
  }),
  saveResult: async (service, request) => {
    const { pages, title } = shownBy(service, request.resultId);
    if (service.options.confirmDelayMs > 0) await sleep(service.options.confirmDelayMs);
    if (service.options.confirmChoice === "cancel") return { kind: "saveResult", saved: null };
    const cells = pages.flat(2);
    const whole = (cell: Cell) =>
      cell.t !== "bytes" && cell.t !== "unsupported" && !(cell.t === "text" && cell.truncated);
    const name = title.replace(/[^\p{L}\p{N}_-]+/gu, " ").trim() || "result";
    return {
      kind: "saveResult",
      saved: {
        name: `${name}.${request.format === "json" ? "json" : "csv"}`,
        rows: pages.flat().length,
        notWhole: cells.filter((cell) => !whole(cell)).length,
      },
    };
  },
  explainArtifact: (service, request) => {
    const artifact = service.artifactOf(request.artifactId);
    const connection = service.connectionOf(artifact.target.connectionId);
    return {
      kind: "explainArtifact",
      plan: {
        target: service.targetOf(connection),
        nodes: [
          {
            label: "SCAN signup_comparison",
            detail: "USING covering index",
            estimatedCost: null,
            estimatedRows: 3,
            children: [],
          },
          {
            label: "USE TEMP B-TREE FOR ORDER BY",
            detail: null,
            estimatedCost: null,
            estimatedRows: null,
            children: [],
          },
        ],
        raw: "SCAN signup_comparison\nUSE TEMP B-TREE FOR ORDER BY",
        caveats: [PLAN_NOTE],
      },
    };
  },
  listSavedQueries: (service, request) => ({
    kind: "listSavedQueries",
    savedQueries: service.saved.filter((s) => s.target.projectId === request.projectId),
  }),
  saveQuery: (service, request) => {
    const artifact = service.artifactOf(request.artifactId);
    const savedQuery: SavedQuery = {
      id: service.id("sav"),
      title: request.title,
      sql: artifact.draftSql,
      target: artifact.target,
      updatedAt: new Date().toISOString(),
    };
    service.saved = [...service.saved, savedQuery];
    return { kind: "saveQuery", savedQuery };
  },
  deleteSavedQuery: (service, request) => {
    if (!service.saved.some((s) => s.id === request.savedQueryId))
      throw new Failure({ code: "NOT_FOUND", message: "That record does not exist." });
    service.saved = service.saved.filter((s) => s.id !== request.savedQueryId);
    return { kind: "deleteSavedQuery" };
  },
} satisfies Partial<Handlers>;
