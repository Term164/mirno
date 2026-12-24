<script lang="ts">
  import { X } from "@lucide/svelte";
  import { isCustomTheme, type Theme, type ThemeKind } from "@mirno/views";
  import { announcer } from "../../lib/announce.svelte";
  import { prefs } from "../../lib/prefs.svelte";
  import ThemePreview from "./ThemePreview.svelte";

  interface Props {
    kind: ThemeKind;
  }

  let { kind }: Props = $props();

  const themes = $derived(prefs.themes.filter((theme) => theme.kind === kind));
  const chosen = $derived(prefs.themeFor(kind));
  const shown = $derived(prefs.shownKind === kind);

  function remove(theme: Theme): void {
    prefs.removeTheme(theme.id);
    announcer.say(`${theme.name} was removed.`);
  }
</script>

<div
  class="group"
  role="radiogroup"
  aria-labelledby="theme-{kind}-name"
  aria-describedby={shown ? `theme-${kind}-now` : undefined}
>
  <div class="head">
    <span class="legend" id="theme-{kind}-name">
      {kind === "light" ? "Light theme" : "Dark theme"}
    </span>
    {#if shown}<span class="now" id="theme-{kind}-now">Shown now</span>{/if}
  </div>
  <div class="cards">
    {#each themes as theme (theme.id)}
      <div class="card">
        <label>
          <ThemePreview {theme} />
          <input
            type="radio"
            name="theme-{kind}"
            value={theme.id}
            checked={chosen.id === theme.id}
            onchange={() => prefs.setThemeFor(kind, theme.id)}
          />
          <span class="name">{theme.name}</span>
        </label>
        {#if isCustomTheme(theme)}
          <button
            type="button"
            class="remove"
            aria-label="Remove {theme.name}"
            title="Remove"
            onclick={() => remove(theme)}
          >
            <X size={14} aria-hidden="true" />
          </button>
        {/if}
      </div>
    {/each}
  </div>
</div>

<style>
  .group {
    display: grid;
    gap: var(--mirno-space-2);
    min-width: 0;
  }
  .head {
    display: flex;
    align-items: baseline;
    gap: var(--mirno-space-2);
  }
  .legend {
    font-weight: 700;
  }
  .now {
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
  .cards {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(220px, 1fr));
    gap: var(--mirno-space-2) var(--mirno-space-4);
  }
  .card {
    display: flex;
    align-items: center;
    gap: var(--mirno-space-1);
    min-width: 0;
  }
  label {
    display: flex;
    flex: 1;
    align-items: center;
    gap: var(--mirno-space-2);
    min-width: 0;
    padding: 3px;
    border-radius: var(--mirno-radius-panel);
    cursor: pointer;
  }
  label:hover {
    background: var(--mirno-hover);
  }
  /* The ring is on the picture too, so the chosen theme shows without reading the marks. */
  label:has(input:checked) > :global(.preview) {
    outline: var(--mirno-ring) solid var(--mirno-accent);
    outline-offset: 1px;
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
</style>
