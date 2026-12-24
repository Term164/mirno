<script lang="ts">
  let { command }: { command: string } = $props();

  let answer = $state("");

  async function copy(): Promise<void> {
    try {
      await navigator.clipboard.writeText(command);
      answer = "Copied";
    } catch {
      answer = "Select it to copy";
    }
  }
</script>

<div class="command">
  <!-- A long command scrolls, so the keyboard has to reach it. -->
  <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
  <code tabindex="0" role="group" aria-label="Command">{command}</code>
  <button type="button" data-needs-script aria-label="Copy {command}" onclick={copy}>
    {answer || "Copy"}
  </button>
  <span class="mirno-sr-only" role="status">{answer}</span>
</div>

<style>
  .command {
    position: relative;
    display: flex;
    align-items: center;
    gap: var(--mirno-space-3);
    padding: 6px 6px 6px var(--mirno-space-4);
    border: 1px solid var(--mirno-rule);
    border-radius: var(--mirno-radius-panel);
    background: var(--mirno-surface);
  }
  code {
    flex: 1;
    min-width: 0;
    padding-block: 10px;
    overflow-x: auto;
    font: 15px / 24px var(--mirno-font-mono);
    white-space: nowrap;
  }
  button {
    flex: none;
    min-height: 44px;
    padding: 0 var(--mirno-space-4);
    border: 1px solid var(--mirno-edge);
    border-radius: var(--mirno-radius-control);
    background: none;
    color: var(--mirno-accent);
    font-size: 15px;
    font-weight: 600;
    cursor: pointer;
  }
  button:hover {
    background: var(--mirno-hover);
  }
</style>
