<script lang="ts">
  import { onMount } from "svelte";
  import defaults from "../../../config/defaults.json";
  import { HostBridge, type HostContext } from "./bridge";
  import ResultView from "./components/ResultView.svelte";
  import Notice from "./components/Notice.svelte";
  import { parseToolResult, type Parsed } from "./model";

  type Phase =
    | { kind: "waiting" }
    | { kind: "standalone" }
    | { kind: "cancelled" }
    | { kind: "closed" }
    | Parsed;

  const INITIALIZE_TIMEOUT_MS = 4000;
  const rowLimit = defaults.limits.agentSummaryRows;

  let phase = $state<Phase>({ kind: "waiting" });
  let locale = $state<string | undefined>(undefined);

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
    const bridge = new HostBridge({
      host: window.parent,
      self: window,
      appInfo: { name: "mirno-result", version: "0.1.0" },
      initializeTimeoutMs: INITIALIZE_TIMEOUT_MS,
      handlers: {
        onHostContext: applyContext,
        onToolResult: (result) => {
          phase = parseToolResult(result);
        },
        onToolCancelled: () => {
          phase = { kind: "cancelled" };
        },
        onTeardown: () => {
          phase = { kind: "closed" };
        },
      },
    });
    bridge.connect().catch(() => {
      phase = { kind: "standalone" };
    });

    let frame = 0;
    const report = (): void => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => {
        const height = Math.ceil(document.documentElement.getBoundingClientRect().height);
        bridge.sendSizeChanged(Math.ceil(window.innerWidth), height);
      });
    };
    const observer = new ResizeObserver(report);
    observer.observe(document.documentElement);
    observer.observe(document.body);
    return () => {
      observer.disconnect();
      cancelAnimationFrame(frame);
      bridge.close();
    };
  });
</script>

<main class="mirno-view">
  {#if phase.kind === "result"}
    <ResultView result={phase.result} {locale} {rowLimit} />
  {:else if phase.kind === "error"}
    <Notice
      tone="production"
      title="Mirno could not run this"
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
  {:else}
    <Notice tone="info" title="Waiting for the result" text="" code={null} />
  {/if}
</main>
