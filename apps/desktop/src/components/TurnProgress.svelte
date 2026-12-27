<script lang="ts">
  import { inert } from "@mirno/views";
  import { useApp } from "../context";
  import { progressOf } from "../lib/progress";
  import type { UiMessage } from "../lib/state/conversation.svelte";

  /**
   * The last line of an answer in the making. It keeps its place until the answer is there, so
   * nothing above it moves when a step ends. A tab says for itself that the agent works, so there it
   * only names the tool.
   */
  let { message, place }: { message: UiMessage; place: "conversation" | "tab" } = $props();
  const app = useApp();

  const waiting = $derived(
    message.parts.some(
      (part) => part.kind === "access" && app.access.get(part.request.id)?.decision === "pending",
    ),
  );
  const progress = $derived(progressOf(message, waiting, app.clock.now));
</script>

{#if progress && (place === "conversation" || progress.tool)}
  <!-- The seconds are for the eye. Read aloud, they would interrupt every second. -->
  <p role="status">
    {inert(progress.step)}{#if progress.elapsed}<span class="time" aria-hidden="true">
        {` · ${progress.elapsed}`}
      </span>{/if}
  </p>
{/if}

<style>
  p {
    margin: 0;
    color: var(--mirno-muted);
    overflow-wrap: anywhere;
  }
  .time {
    font-variant-numeric: tabular-nums;
  }
</style>
