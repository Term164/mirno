<script lang="ts">
  import { onMount } from "svelte";
  import { HostBridge, type HostContext } from "./bridge";
  import ResultView from "./components/ResultView.svelte";
  import Notice from "./components/Notice.svelte";
  import { loadResult, type ViewResult } from "./load";
  import { failureOf, parseAnswer, type Failure } from "./model";

  type Phase =
    | { kind: "waiting" }
    | { kind: "loading" }
    | { kind: "result"; result: ViewResult }
    /** The host does not pass calls on, or the agent this belongs to has stopped. */
    | { kind: "unreachable"; reason: string | null }
    | { kind: "standalone" }
    | { kind: "cancelled" }
    | { kind: "closed" }
    | Failure;

  const INITIALIZE_TIMEOUT_MS = 4000;
  const rowLimit = AGENT_SUMMARY_ROWS;

  let phase = $state<Phase>({ kind: "waiting" });
  let locale = $state<string | undefined>(undefined);
  let bridge: HostBridge | null = null;
  /** Counts what the host sent, so that late rows of an earlier result are left out. */
  let turn = 0;

  function reasonOf(error: unknown): string | null {
    return error instanceof Error ? error.message : null;
  }

  function show(next: Phase): void {
    turn += 1;
    phase = next;
  }

  async function showAnswer(host: HostBridge, answer: unknown): Promise<void> {
    const parsed = parseAnswer(answer);
    if (parsed.kind !== "ticket") return show(parsed);
    if (!host.canCallTools) return show({ kind: "unreachable", reason: null });
    show({ kind: "loading" });
    const mine = turn;
    let next: Phase;
    try {
      next = await loadResult(parsed.ticket, (ticket, page) =>
        host.callTool("read_view", { ticket, page }),
      );
    } catch (error) {
      next = { kind: "unreachable", reason: reasonOf(error) };
    }
    if (mine === turn) show(next);
  }

  /** Resolves to what went wrong. */
  async function openTab(artifactId: string): Promise<string | null> {
    try {
      return failureOf(await bridge?.callTool("open_workspace", { artifactId }))?.message ?? null;
    } catch (error) {
      return `Mirno was not opened. ${reasonOf(error) ?? ""}`.trim();
    }
  }

  function applyContext(context: HostContext): void {
    const root = document.documentElement;
    if (context.theme === "light" || context.theme === "dark") {
      root.dataset["theme"] = context.theme;
    } else {
      delete root.dataset["theme"];
    }
    locale = typeof context.locale === "string" ? context.locale : undefined;
  }

  onMount(() => {
    if (window.parent === window) {
      phase = { kind: "standalone" };
      return;
    }
    const connected = new HostBridge({
      host: window.parent,
      self: window,
      appInfo: { name: "mirno-result", version: "0.1.0" },
      initializeTimeoutMs: INITIALIZE_TIMEOUT_MS,
      handlers: {
        onHostContext: applyContext,
        onToolResult: (result) => void showAnswer(connected, result),
        onToolCancelled: () => show({ kind: "cancelled" }),
        onTeardown: () => show({ kind: "closed" }),
      },
    });
    bridge = connected;
    connected.connect().catch(() => show({ kind: "standalone" }));

    let frame = 0;
    const report = (): void => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => {
        const height = Math.ceil(document.documentElement.getBoundingClientRect().height);
        connected.sendSizeChanged(Math.ceil(window.innerWidth), height);
      });
    };
    const observer = new ResizeObserver(report);
    observer.observe(document.documentElement);
    observer.observe(document.body);
    return () => {
      observer.disconnect();
      cancelAnimationFrame(frame);
      connected.close();
    };
  });
</script>

<main class="mirno-view">
  {#if phase.kind === "result"}
    {const { artifactId } = $derived(phase.result)}
    <ResultView
      result={phase.result}
      {locale}
      {rowLimit}
      openInMirno={artifactId === null ? null : () => openTab(artifactId)}
    />
  {:else if phase.kind === "error"}
    <Notice
      tone="production"
      title="Mirno could not show this"
      text={phase.message}
      code={phase.code}
    />
  {:else if phase.kind === "unsupported"}
    <Notice tone="review" title="Nothing to show" text={phase.message} code={null} />
  {:else if phase.kind === "cancelled"}
    <Notice
      tone="review"
      title="Cancelled"
      text="The tool call was cancelled before it finished. Nothing was returned."
      code={null}
    />
  {:else if phase.kind === "closed"}
    <Notice tone="review" title="Closed" text="This view was closed by the host." code={null} />
  {:else if phase.kind === "standalone"}
    <Notice
      tone="review"
      title="Open this from an MCP host"
      text="This view shows results from the Mirno MCP server. It does nothing on its own."
      code={null}
    />
  {:else if phase.kind === "unreachable"}
    <Notice
      tone="review"
      title="Open Mirno to see this result"
      text="The rows are not kept here, and Mirno could not be asked for them. The result has its own tab in Mirno. You can also ask the agent to show it again."
      code={phase.reason}
    />
  {:else if phase.kind === "loading"}
    <Notice tone="info" title="Loading the rows from Mirno" text="" code={null} />
  {:else}
    <Notice tone="info" title="Waiting for the result" text="" code={null} />
  {/if}
</main>
