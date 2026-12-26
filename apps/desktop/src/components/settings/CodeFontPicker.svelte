<script lang="ts">
  import { defaults } from "@mirno/contracts";
  import { FilePlus2, X } from "@lucide/svelte";
  import { SqlLineText, StateNotice } from "@mirno/views";
  import { announcer } from "../../lib/announce.svelte";
  import { codeFont, type FontAdded } from "../../lib/code-font.svelte";

  /** Has what tells code fonts apart: 0 and O, 1 and l, quotes, and symbols that can be joined. */
  const SAMPLE =
    "SELECT id, total FROM orders WHERE total >= 100 AND status != 'paid' LIMIT 10; -- 0O 1lI";

  let picker = $state<HTMLInputElement>();
  let outcome = $state<FontAdded | null>(null);

  async function add(event: Event): Promise<void> {
    const input = event.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    // Emptied, so that the same file can be chosen again.
    input.value = "";
    if (file) outcome = await codeFont.addOwn(file);
  }

  async function remove(name: string): Promise<void> {
    outcome = null;
    await codeFont.removeOwn();
    announcer.say(`${name} was removed.`);
  }
</script>

<section class="font" aria-labelledby="code-font">
  <h3 id="code-font">Code font</h3>
  <p class="muted">For SQL, names, values and timings.</p>
  <div class="choices" role="radiogroup" aria-labelledby="code-font">
    {#each codeFont.options as { id, label, family } (id)}
      <div class="choice">
        <label style:font-family={family}>
          <input
            type="radio"
            name="code-font"
            value={id}
            checked={codeFont.chosen === id}
            onchange={() => codeFont.choose(id)}
          />
          <span class="name">{label}</span>
        </label>
        {#if id === "own"}
          <button
            type="button"
            class="remove"
            aria-label="Remove {label}"
            title="Remove"
            onclick={() => void remove(label)}
          >
            <X size={14} aria-hidden="true" />
          </button>
        {/if}
      </div>
    {/each}
  </div>
  <figure aria-label="Sample">
    <SqlLineText sql={SAMPLE} dialect="postgres" />
  </figure>
  <div class="bar">
    <button type="button" class="m-btn" onclick={() => picker?.click()}>
      <FilePlus2 size={16} aria-hidden="true" />
      Add a font…
    </button>
    <input
      bind:this={picker}
      type="file"
      accept=".ttf,.otf,.woff,.woff2"
      hidden
      tabindex="-1"
      aria-label="Font file"
      onchange={(event) => void add(event)}
    />
    <label>
      Size
      <select
        class="m-input"
        value={codeFont.sizePx}
        onchange={(event) => codeFont.setSize(Number(event.currentTarget.value))}
      >
        {#each defaults.codeFont.sizesPx as size (size)}<option value={size}>{size}</option>{/each}
      </select>
    </label>
    <label>
      <input
        type="checkbox"
        checked={codeFont.joinSymbols}
        onchange={(event) => codeFont.setJoinSymbols(event.currentTarget.checked)}
      />
      Join symbols such as != and >= in the editor
    </label>
  </div>
  {#if outcome && "added" in outcome}
    <StateNotice
      tone="neutral"
      title="{outcome.added} was added"
      body="It is now the code font. The window that approves a change on Production does not use it."
      live="status"
      compact
    />
  {:else if outcome}
    <StateNotice
      tone="review"
      title="The font was not added"
      body={outcome.refused}
      live="alert"
      compact
    />
  {/if}
</section>

<style>
  .font {
    display: grid;
    gap: var(--mirno-space-2);
    min-width: 0;
  }
  h3 {
    font-weight: 700;
  }
  .muted {
    color: var(--mirno-muted);
  }
  .choices {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(220px, 1fr));
    gap: var(--mirno-space-1) var(--mirno-space-4);
  }
  .choice {
    display: flex;
    align-items: center;
    gap: var(--mirno-space-1);
    min-width: 0;
  }
  label {
    display: flex;
    align-items: center;
    gap: var(--mirno-space-2);
    min-width: 0;
    min-height: var(--mirno-hit);
  }
  .name {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .remove {
    display: inline-flex;
    flex: none;
    align-items: center;
    justify-content: center;
    width: var(--mirno-hit);
    height: var(--mirno-hit);
    border-radius: var(--mirno-radius-control);
    color: var(--mirno-muted);
  }
  .remove:hover {
    background: var(--mirno-hover);
    color: var(--mirno-ink);
  }
  figure {
    margin: 0;
    padding: var(--mirno-space-3);
    border: 1px solid var(--mirno-rule);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-canvas);
    line-height: var(--mirno-leading-code);
    font-variant-ligatures: var(--mirno-code-ligatures);
    overflow-wrap: anywhere;
  }
  .bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--mirno-space-2) var(--mirno-space-4);
  }
</style>
