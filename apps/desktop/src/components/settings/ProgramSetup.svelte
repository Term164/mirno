<script lang="ts">
  import { defaults, type ClientStart } from "@mirno/contracts";
  import { Check, Copy } from "@lucide/svelte";
  import { announcer } from "../../lib/announce.svelte";
  import { startCommand, startConfig } from "../../lib/rules/pairing";

  interface Props {
    name: string;
    start: ClientStart;
    open: boolean;
  }

  let { name, start, open }: Props = $props();

  type Form = "command" | "config";
  const forms: { id: Form; label: string }[] = [
    { id: "command", label: "Copy command" },
    { id: "config", label: "Copy JSON" },
  ];

  let copied = $state<Form | null>(null);
  let refused = $state(false);

  async function copy(form: Form): Promise<void> {
    try {
      await navigator.clipboard.writeText(
        form === "command" ? startCommand(start) : startConfig(start),
      );
      refused = false;
      copied = form;
      announcer.say("Copied.");
    } catch {
      refused = true;
    }
  }

  $effect(() => {
    if (!copied) return;
    const timer = setTimeout(() => (copied = null), defaults.setupWindow.copiedNoticeMs);
    return () => clearTimeout(timer);
  });
</script>

<details {open}>
  <summary>How to connect {name}</summary>
  <div class="inner">
    <p>Add an MCP server in its settings, with this program and these arguments.</p>
    <dl>
      <dt>Program</dt>
      <dd><code>{start.program}</code></dd>
      <dt>Arguments</dt>
      <dd>
        {#each start.arguments as argument (argument)}<code>{argument}</code>{/each}
      </dd>
    </dl>
    <div class="buttons">
      {#each forms as form (form.id)}
        <button type="button" class="m-btn" onclick={() => void copy(form.id)}>
          {#if copied === form.id}<Check size={16} aria-hidden="true" />Copied
          {:else}<Copy size={16} aria-hidden="true" />{form.label}{/if}
        </button>
      {/each}
    </div>
    {#if refused}
      <p role="alert">Mirno could not use the clipboard. Select the text above and copy it.</p>
    {/if}
  </div>
</details>

<style>
  summary {
    min-height: var(--mirno-hit);
    font-size: var(--mirno-text-meta);
    font-weight: 600;
    cursor: pointer;
  }
  .inner {
    display: grid;
    gap: 8px;
    padding: 4px 0;
  }
  p {
    margin: 0;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
  dl {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 4px 12px;
    margin: 0;
    font-size: var(--mirno-text-meta);
  }
  dt {
    color: var(--mirno-muted);
    font-weight: 600;
  }
  dd {
    display: grid;
    gap: 2px;
    margin: 0;
    min-width: 0;
  }
  code {
    font-family: var(--mirno-font-mono);
    overflow-wrap: anywhere;
    user-select: text;
  }
  .buttons {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
</style>
