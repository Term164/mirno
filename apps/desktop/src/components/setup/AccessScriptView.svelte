<script lang="ts">
  import { defaults } from "@mirno/contracts";
  import { Check, Copy } from "@lucide/svelte";
  import type { AccessScript } from "@mirno/contracts";
  import { announcer } from "../../lib/announce.svelte";

  interface Props {
    script: AccessScript;
    /** Open the script by default, for example when agents cannot use the account. */
    open: boolean;
  }

  let { script, open }: Props = $props();

  let copied = $state(false);
  let block = $state<HTMLTextAreaElement | undefined>();
  let timer: ReturnType<typeof setTimeout> | null = null;

  async function copy(sql: string): Promise<void> {
    try {
      await navigator.clipboard.writeText(sql);
      copied = true;
      announcer.say("The script was copied.");
      if (timer) clearTimeout(timer);
      timer = setTimeout(() => (copied = false), defaults.setupWindow.copiedNoticeMs);
    } catch {
      // The clipboard can be refused. Selecting the text lets the person copy it themselves.
      block?.select();
      announcer.say(
        "The script could not be copied. It is selected, so you can copy it yourself.",
        "assertive",
      );
    }
  }
</script>

{#if script.kind === "script"}
  <details class="script" {open}>
    <summary>Script for a read-only account</summary>
    <div class="inner">
      <p>
        Give this to your database administrator. Mirno never runs it. Replace the placeholder
        password before it is run.
      </p>
      <div class="bar">
        <button type="button" class="m-btn small" onclick={() => void copy(script.sql)}>
          {#if copied}<Check size={16} aria-hidden="true" />{:else}<Copy
              size={16}
              aria-hidden="true"
            />{/if}
          {copied ? "Copied" : "Copy script"}
        </button>
      </div>
      <textarea
        bind:this={block}
        class="m-input sql"
        readonly
        spellcheck="false"
        wrap="off"
        rows={Math.min(script.sql.split("\n").length, defaults.setupWindow.scriptPreviewRows)}
        aria-label="SQL script"
        value={script.sql}></textarea>
      {#if script.notes.length > 0}
        <ul class="notes">
          {#each script.notes as note (note)}
            <li>{note}</li>
          {/each}
        </ul>
      {/if}
    </div>
  </details>
{:else if script.kind === "unavailable"}
  <p class="unavailable">
    <strong>No script for a read-only account.</strong>
    {script.reason}
  </p>
{/if}

<style>
  .script {
    border: 1px solid var(--mirno-rule);
    border-radius: var(--mirno-radius-control);
  }
  summary {
    min-height: var(--mirno-row-height);
    padding: 4px var(--mirno-space-3);
    font-weight: 600;
    cursor: pointer;
  }
  .inner {
    display: grid;
    gap: var(--mirno-space-2);
    padding: 0 var(--mirno-space-3) var(--mirno-space-3);
  }
  .inner p {
    color: var(--mirno-muted);
  }
  .bar {
    display: flex;
  }
  .sql {
    padding: var(--mirno-space-3);
    background: var(--mirno-header-fill);
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-code);
    line-height: var(--mirno-leading-code);
    white-space: pre;
    overflow: auto;
    resize: vertical;
  }
  .notes {
    margin: 0;
    padding-left: 18px;
    list-style: disc;
    display: grid;
    gap: 4px;
    color: var(--mirno-ink);
  }
  .unavailable {
    color: var(--mirno-muted);
  }
</style>
