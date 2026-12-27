import { closedToAgents } from "../../../rules/agent-reads";
import { defaults, type Message, type Thread, type ThreadSummary } from "@mirno/contracts";
import { checkSubject } from "../about";
import { Failure, notFound } from "../failure";
import { draftSummary } from "../summary";
import type { Handlers } from "./types";

const NEW_THREAD_TITLE = "New thread";

const busy = (message: string) => new Failure({ code: "BUSY", message });

/** The first line of a question, cut like the service does. */
function titleFrom(text: string): string {
  const line = text.split("\n").find((l) => l.trim() !== "") ?? "";
  const characters = [...line.trim().replace(/\s+/g, " ")];
  const most = defaults.limits.threadTitleMaxChars;
  return characters.length <= most
    ? characters.join("")
    : `${characters.slice(0, most - 1).join("")}…`;
}

/** The service says "record" where it found nothing while changing or creating. */
const missing = (what = "thread") => notFound(what);

export const threadHandlers = {
  listThreads: (service, request) => {
    const needle = request.search?.toLowerCase();
    return {
      kind: "listThreads",
      threads: service.threads.filter(
        (t) =>
          t.projectId === request.projectId && (!needle || t.title.toLowerCase().includes(needle)),
      ),
    };
  },
  createThread: (service, request) => {
    if (!service.projects.some((p) => p.id === request.projectId)) throw missing("record");
    const thread: ThreadSummary = {
      id: service.id("thr"),
      projectId: request.projectId,
      title: request.title ?? NEW_THREAD_TITLE,
      pinned: false,
      updatedAt: new Date().toISOString(),
    };
    service.threads = [...service.threads, thread];
    service.messages.set(thread.id, []);
    return { kind: "createThread", thread };
  },
  getThread: (service, request) => {
    const summary = service.threads.find((t) => t.id === request.threadId);
    if (!summary) throw missing();
    const artifactIds = [...service.artifacts.values()]
      .filter((a) => a.threadId === summary.id)
      .map((a) => a.id);
    const thread: Thread = {
      summary,
      messages: service.messages.get(summary.id) ?? [],
      artifactIds,
      activeTurn: service.agent.activeTurn(summary.id),
    };
    return { kind: "getThread", thread };
  },
  updateThread: (service, request) => {
    const found = service.threads.find((t) => t.id === request.threadId);
    if (!found) throw missing("record");
    const next = {
      ...found,
      title: request.title ?? found.title,
      pinned: request.pinned ?? found.pinned,
    };
    service.threads = service.threads.map((t) => (t.id === found.id ? next : t));
    service.emit({ kind: "thread", thread: next });
    return { kind: "updateThread", thread: next };
  },
  deleteThread: (service, request) => {
    if (!service.threads.some((t) => t.id === request.threadId)) throw missing("record");
    if (service.agent.activeTurn(request.threadId))
      throw busy("The agent is still answering in this thread. Stop it first.");
    service.threads = service.threads.filter((t) => t.id !== request.threadId);
    for (const artifact of service.artifacts.values())
      if (artifact.threadId === request.threadId)
        service.artifacts.set(artifact.id, { ...artifact, threadId: null });
    return { kind: "deleteThread" };
  },
  sendPrompt: (service, request) => {
    const thread = service.threads.find((t) => t.id === request.threadId);
    if (!thread) throw missing();
    const connection = service.connectionOf(request.connectionId);
    if (connection.agentReads === "never") throw new Failure(closedToAgents(connection));
    if (service.agent.activeTurn(thread.id))
      throw busy("The agent is still answering. Stop it or wait for it to finish.");
    const summary = request.summary?.trim();
    const most = defaults.limits.agentSummaryMaxChars;
    if (summary && [...summary].length > most)
      throw new Failure({
        code: "INVALID_REQUEST",
        message: `The summary is too long. Shorten it to ${most} characters.`,
      });
    if (request.about) checkSubject(service, connection, request.about);
    const message: Message = {
      id: service.id("msg"),
      threadId: thread.id,
      role: "user",
      providerId: null,
      author: null,
      target: service.targetOf(connection),
      parts: [
        ...(summary ? [{ kind: "summary" as const, text: summary }] : []),
        { kind: "text", text: request.text },
      ],
      createdAt: new Date().toISOString(),
    };
    service.messages.set(thread.id, [...(service.messages.get(thread.id) ?? []), message]);
    if (thread.title === NEW_THREAD_TITLE) {
      const renamed = {
        ...thread,
        title: titleFrom(request.text),
        updatedAt: new Date().toISOString(),
      };
      service.threads = service.threads.map((t) => (t.id === thread.id ? renamed : t));
      service.emit({ kind: "thread", thread: renamed });
    }
    setTimeout(
      () =>
        void service.agent.converse(
          thread.id,
          request.connectionId,
          request.providerId,
          message,
          request.text,
          request.attachments,
          request.about,
        ),
      0,
    );
    return { kind: "sendPrompt", message };
  },
  draftSummary: (service, request) => {
    const provider = service.providers.find((p) => p.id === request.providerId);
    if (!provider)
      throw new Failure({ code: "NOT_FOUND", message: "That provider does not exist." });
    if (!service.threads.some((t) => t.id === request.threadId)) throw missing();
    return {
      kind: "draftSummary",
      draft: draftSummary(service, request.threadId, provider.id),
    };
  },
  stopTurn: (service, request) => {
    service.agent.stop(request.threadId);
    return { kind: "stopTurn" };
  },
} satisfies Partial<Handlers>;
