<script lang="ts">
  import { version } from "../package.json";
  import { onMount } from "svelte";
  import { HostBridge, type HostContext } from "./bridge";
  import ResultView from "./components/ResultView.svelte";
  import Notice from "./components/Notice.svelte";
  import { defaults } from "@mirno/contracts";
  import { loadResult } from "./load";
  import { ViewSession } from "./session.svelte";

  const rowLimit = AGENT_SUMMARY_ROWS;
  const session = new ViewSession(loadResult);
  let bridge: HostBridge | null = null;

  function applyContext(context: HostContext): void {
    const root = document.documentElement;
    if (context.theme === "light" || context.theme === "dark") {
      root.dataset["theme"] = context.theme;
    } else {
      delete root.dataset["theme"];
    }
  }

  onMount(() => {
    if (window.parent === window) {
      session.show({ kind: "standalone" });
      return;
    }
    const connected = new HostBridge({
      host: window.parent,
      self: window,
      appInfo: { name: defaults.viewWindow.clientName, version },
      initializeTimeoutMs: defaults.viewWindow.initializeTimeoutMs,
      handlers: {
        onHostContext: applyContext,
        onToolResult: (result) => void session.answer(connected, result),
        onToolCancelled: () => session.show({ kind: "cancelled" }),
        onTeardown: () => session.show({ kind: "closed" }),
      },
    });
    bridge = connected;
    connected.connect().catch(() => session.show({ kind: "standalone" }));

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
  {#if session.phase.kind === "result"}
    {const { artifactId } = $derived(session.phase.result)}
    <ResultView
      result={session.phase.result}
      {rowLimit}
      openInMirno={artifactId === null ? null : () => session.openTab(bridge, artifactId)}
    />
  {:else if session.phase.kind === "error"}
    <Notice
      tone="production"
      title="Mirno could not show this"
      text={session.phase.message}
      code={session.phase.code}
    />
  {:else if session.phase.kind === "unsupported"}
    <Notice tone="review" title="Nothing to show" text={session.phase.message} code={null} />
  {:else if session.phase.kind === "cancelled"}
    <Notice
      tone="review"
      title="Cancelled"
      text="The tool call was cancelled before it finished. Nothing was returned."
      code={null}
    />
  {:else if session.phase.kind === "closed"}
    <Notice tone="review" title="Closed" text="This view was closed by the host." code={null} />
  {:else if session.phase.kind === "standalone"}
    <Notice
      tone="review"
      title="Open this from an MCP host"
      text="This view shows results from the Mirno MCP server. It does nothing on its own."
      code={null}
    />
  {:else if session.phase.kind === "unreachable"}
    <Notice
      tone="review"
      title="Open Mirno to see this result"
      text="The rows are not kept here, and Mirno could not be asked for them. The result has its own tab in Mirno. You can also ask the agent to show it again."
      code={session.phase.reason}
    />
  {:else if session.phase.kind === "loading"}
    <Notice tone="info" title="Loading the rows from Mirno" text="" code={null} />
  {:else}
    <Notice tone="info" title="Waiting for the result" text="" code={null} />
  {/if}
</main>
