<script lang="ts">
  import { Check, Copy } from "@lucide/svelte";
  import { onMount } from "svelte";
  import { useApp, useUi } from "../../context";
  import { CopyFeedback } from "../../lib/clipboard.svelte";
  import { prefs } from "../../lib/prefs.svelte";
  import { updateText } from "../../lib/state/help.svelte";

  const app = useApp();
  const ui = useUi();
  const help = app.help;
  const feedback = new CopyFeedback();
  let report = $state<string | null>(null);

  function showWelcome(): void {
    ui.settingsOpen = false;
    app.welcome.show();
  }

  onMount(async () => {
    report = await help.report();
  });
</script>

{#if help.problem}<p class="problem" role="alert">{help.problem.message}</p>{/if}

<section aria-labelledby="help-updates">
  <h3 id="help-updates">Updates</h3>
  <p>
    This is Mirno {app.appVersion || "of an unknown version"}.
    {#if help.update}{updateText(help.update)}{/if}
  </p>
  {#if help.publicPages}
    <div class="bar">
      {#if help.newer}
        <button type="button" class="m-btn primary" onclick={() => void help.open("releases")}>
          Open the download page
        </button>
      {/if}
      <button
        type="button"
        class="m-btn"
        disabled={help.checking}
        onclick={() => void help.check()}
      >
        {help.checking ? "Checking" : "Check for updates"}
      </button>
    </div>
    <label>
      <input
        type="checkbox"
        checked={prefs.checkForUpdates}
        onchange={(event) => prefs.setCheckForUpdates(event.currentTarget.checked)}
      />
      Check when Mirno starts
    </label>
    <p class="muted">
      Mirno asks GitHub for the newest version. GitHub sees your network address and the name Mirno.
      Mirno installs nothing by itself.
    </p>
  {:else}
    <p class="muted">
      Mirno has no public releases yet. The update check starts with the first one.
    </p>
  {/if}
</section>

<section aria-labelledby="help-problem">
  <h3 id="help-problem">Report a problem</h3>
  <p>
    Read this text before you share it. Mirno sends it nowhere, and it leaves out your SQL, rows and
    passwords.
  </p>
  {#if report !== null}
    <textarea readonly rows="8" aria-label="Problem report" value={report}></textarea>
  {/if}
  <div class="bar">
    <button
      type="button"
      class="m-btn"
      disabled={report === null}
      onclick={() => void feedback.copy(report ?? "", true, "Report copied.")}
    >
      {#if feedback.copied}<Check size={16} aria-hidden="true" />Copied
      {:else}<Copy size={16} aria-hidden="true" />Copy report{/if}
    </button>
    {#if help.publicPages}
      <button type="button" class="m-btn" onclick={() => void help.open("problem")}>
        Open GitHub Issues
      </button>
    {/if}
    <button type="button" class="m-btn" onclick={() => void help.open("logFile")}>
      Show log file
    </button>
  </div>
  {#if feedback.refused}
    <p role="alert">Mirno could not use the clipboard. Select the text above and copy it.</p>
  {/if}
  <p class="muted">
    {help.publicPages
      ? "Say what you did and what happened, then paste the report. Everyone can read it there."
      : "There is no public place for reports yet. Send it to the person who gave you Mirno."}
  </p>
</section>

<section aria-labelledby="help-welcome">
  <h3 id="help-welcome">Welcome</h3>
  <p>The screens of the first start, with the sample shop to look around in.</p>
  <div class="bar">
    <button type="button" class="m-btn" onclick={showWelcome}>Show the welcome again</button>
  </div>
</section>

{#if help.publicPages}
  <section aria-labelledby="help-guide">
    <h3 id="help-guide">Guide</h3>
    <div class="bar">
      <button type="button" class="m-btn" onclick={() => void help.open("guide")}>
        Read the guide
      </button>
    </div>
  </section>
{/if}

<style>
  section {
    display: grid;
    gap: 8px;
  }
  section + section {
    margin-top: 24px;
  }
  h3 {
    font-size: var(--mirno-text-ui);
    font-weight: 600;
  }
  p {
    margin: 0;
  }
  .muted {
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
  .problem {
    margin-bottom: 12px;
  }
  .bar {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  label {
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: var(--mirno-hit);
  }
  textarea {
    width: 100%;
    padding: 8px;
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-header-fill);
    color: inherit;
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-meta);
    white-space: pre;
    resize: vertical;
  }
</style>
