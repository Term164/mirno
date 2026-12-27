<script lang="ts">
  import { defaults } from "@mirno/contracts";
  import { Check, Copy, FilePlus2 } from "@lucide/svelte";
  import { StateNotice, themeFileText, type ThemeKind } from "@mirno/views";
  import { announcer } from "../../lib/announce.svelte";
  import { CopyFeedback } from "../../lib/clipboard.svelte";
  import { prefs } from "../../lib/prefs.svelte";
  import RadioGroup from "../RadioGroup.svelte";
  import CodeFontPicker from "./CodeFontPicker.svelte";
  import ThemePicker from "./ThemePicker.svelte";

  type Outcome = { added: string; kind: ThemeKind } | { refused: string };

  const feedback = new CopyFeedback<ThemeKind>();
  let picker = $state<HTMLInputElement>();
  let outcome = $state<Outcome | null>(null);
  /** The text that the clipboard did not take, for a person to copy themselves. */
  let uncopied = $state<{ name: string; text: string } | null>(null);
  let uncopiedBox = $state<HTMLTextAreaElement>();

  async function add(event: Event): Promise<void> {
    const input = event.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    // Emptied, so that the same file can be chosen again once it is corrected.
    input.value = "";
    if (!file) return;
    const { fileMaxBytes } = defaults.themes;
    // Asked of the file before any of it is read.
    const result =
      file.size > fileMaxBytes
        ? {
            refused: `The file is larger than ${Math.floor(fileMaxBytes / 1024)} KB. A theme is far smaller.`,
          }
        : prefs.addTheme(await file.text().catch(() => ""));
    outcome = "added" in result ? { added: result.added.name, kind: result.added.kind } : result;
  }

  async function copy(kind: ThemeKind): Promise<void> {
    const theme = prefs.themeFor(kind);
    const text = themeFileText(theme);
    if (await feedback.copy(text, kind, `${theme.name} was copied as JSON.`)) {
      uncopied = null;
      return;
    }
    uncopied = { name: theme.name, text };
    announcer.say("The theme could not be copied. Its text is shown, so you can copy it yourself.");
    queueMicrotask(() => uncopiedBox?.select());
  }
</script>

<div class="section">
  <RadioGroup
    legend="Mode"
    name="theme"
    options={[
      { value: "system", label: "Match system" },
      { value: "light", label: "Light" },
      { value: "dark", label: "Dark" },
    ]}
    value={prefs.theme}
    onChange={(value) => prefs.setTheme(value)}
  />
  <ThemePicker kind="light" />
  <ThemePicker kind="dark" />

  <CodeFontPicker />

  <RadioGroup
    legend="Density"
    name="density"
    options={[
      { value: "compact", label: "Compact" },
      { value: "comfortable", label: "Comfortable" },
    ]}
    value={prefs.density}
    onChange={(value) => prefs.setDensity(value)}
  />

  <section class="own" aria-labelledby="own-themes">
    <h3 id="own-themes">Your own themes</h3>
    <p class="muted">
      A theme is a JSON file with a name and colours. Copy a theme as JSON to start from, save it as
      a file and change its colours. Mirno adds a theme only if its text and its targets can be
      read.
    </p>
    <div class="bar">
      <button type="button" class="m-btn" onclick={() => picker?.click()}>
        <FilePlus2 size={16} aria-hidden="true" />
        Add from file…
      </button>
      {#each ["light", "dark"] as const as kind (kind)}
        <button type="button" class="m-btn" onclick={() => void copy(kind)}>
          {#if feedback.copied === kind}<Check size={16} aria-hidden="true" />{:else}<Copy
              size={16}
              aria-hidden="true"
            />{/if}
          {feedback.copied === kind ? "Copied" : `Copy ${kind} theme`}
        </button>
      {/each}
      <input
        bind:this={picker}
        type="file"
        accept=".json,application/json"
        hidden
        tabindex="-1"
        aria-label="Theme file"
        onchange={(event) => void add(event)}
      />
    </div>
    {#if outcome && "added" in outcome}
      <StateNotice
        tone="neutral"
        title="{outcome.added} was added"
        body="It is now the {outcome.kind} theme."
        live="status"
        compact
      />
    {:else if outcome}
      <StateNotice
        tone="review"
        title="The theme was not added"
        body={outcome.refused}
        live="alert"
        compact
      />
    {/if}
    {#if uncopied}
      <textarea
        bind:this={uncopiedBox}
        class="m-input mono json"
        readonly
        spellcheck="false"
        wrap="off"
        rows={defaults.setupWindow.scriptPreviewRows}
        aria-label="{uncopied.name} as JSON"
        value={uncopied.text}></textarea>
    {/if}
  </section>
</div>

<style>
  .section {
    display: grid;
    gap: var(--mirno-space-4);
    align-content: start;
  }
  .own {
    display: grid;
    gap: var(--mirno-space-2);
  }
  h3 {
    font-weight: 700;
  }
  .muted {
    max-width: 62ch;
    color: var(--mirno-muted);
  }
  .bar {
    display: flex;
    flex-wrap: wrap;
    gap: var(--mirno-space-2);
  }
  .json {
    width: 100%;
    padding-block: var(--mirno-space-2);
    resize: vertical;
  }
</style>
