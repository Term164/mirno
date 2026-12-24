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

<fieldset aria-describedby={shown ? `theme-${kind}-now` : undefined}>
  <legend>{kind === "light" ? "Light theme" : "Dark theme"}</legend>
  <!-- Beside the legend, not in it, so the group keeps its name. -->
  {#if shown}<p class="now" id="theme-{kind}-now">Shown now</p>{/if}
  <div class="cards">
    {#each themes as theme (theme.id)}
      <div class="card">
        <label>
          <ThemePreview {theme} />
          <span class="choice">
            <input
              type="radio"
              name="theme-{kind}"
              value={theme.id}
              checked={chosen.id === theme.id}
              onchange={() => prefs.setThemeFor(kind, theme.id)}
            />
            <span class="name">{theme.name}</span>
          </span>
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
</fieldset>

<style>
  fieldset {
    position: relative;
    min-width: 0;
    margin: 0;
    padding: 0;
    border: 0;
  }
  legend {
    padding: 0;
    margin-bottom: var(--mirno-space-2);
    font-weight: 700;
  }
  .now {
    position: absolute;
    top: 0;
    right: 0;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-ui);
  }
  .cards {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(112px, 1fr));
    gap: var(--mirno-space-3);
  }
  .card {
    position: relative;
    min-width: 0;
  }
  label {
    display: grid;
    gap: 6px;
    cursor: pointer;
  }
  /* The ring is on the picture, so the chosen theme shows without reading the marks. */
  label:has(input:checked) > :global(.preview) {
    outline: var(--mirno-ring) solid var(--mirno-accent);
    outline-offset: 1px;
  }
  .choice {
    display: flex;
    align-items: center;
    gap: var(--mirno-space-2);
    min-height: var(--mirno-hit);
    /* Room for the button that removes a theme, which lies over this row. */
    padding-right: var(--mirno-hit);
  }
  .name {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .remove {
    position: absolute;
    right: 0;
    bottom: 0;
    display: inline-flex;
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
