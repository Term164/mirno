<script lang="ts">
  import type { Provider } from "@mirno/contracts";
  import { StateNotice } from "@mirno/views";
  import { useApp } from "../../context";
  import { announcer } from "../../lib/announce.svelte";
  import { providerObstacle, providerStatusText } from "../../lib/rules/provider";
  import { isMac } from "../../lib/shortcuts";

  const app = useApp();
  const programs = app.agentPrograms;

  function announce(provider: Provider | null): void {
    if (provider) announcer.say(`${provider.name}: ${providerStatusText(provider.status)}.`);
  }

  function source(program: NonNullable<Provider["program"]>): string {
    if (program.chosen) return "Chosen by you";
    return program.path === null ? "Not found in the usual folders" : "Found by Mirno";
  }
</script>

<div class="row">
  <p class="muted">
    Mirno uses agents that are already on this device. It does not sell model credits.
  </p>
  <button
    type="button"
    class="m-btn"
    disabled={app.providersRefreshing}
    onclick={() => void app.refreshProviders()}
  >
    {app.providersRefreshing ? "Checking" : "Check again"}
  </button>
</div>
<ul>
  {#each app.providers as provider (provider.id)}
    {const program = $derived(provider.program)}
    {const obstacle = $derived(providerObstacle(provider.status))}
    <li>
      <div class="name">
        <strong>{provider.name}</strong>
        <span class="muted">
          {providerStatusText(provider.status)}{"version" in provider.status
            ? ` · ${provider.status.version}`
            : ""}
        </span>
      </div>
      <p>
        {provider.leavesDevice
          ? "Sends the data you allow to a remote service."
          : "Stays on this device."}
      </p>
      {#if provider.disclosure}<p>{provider.disclosure}</p>{/if}
      {#if obstacle}<p>{obstacle}</p>{/if}
      {#if program}
        <div class="program">
          <p>
            <span class="muted">Program · {source(program)}</span>
            {#if program.path !== null}<code>{program.path}</code>{/if}
          </p>
          <div class="buttons">
            <button
              type="button"
              class="m-btn"
              disabled={programs.busy !== null}
              onclick={async () => announce(await programs.choose(provider.id))}
              aria-label="Choose the program of {provider.name}"
            >
              Choose…
            </button>
            {#if program.chosen}
              <button
                type="button"
                class="m-btn"
                disabled={programs.busy !== null}
                onclick={async () => announce(await programs.forget(provider.id))}
                aria-label="Let Mirno find the program of {provider.name}"
              >
                Find it for me
              </button>
            {/if}
          </div>
        </div>
        {#if programs.busy === provider.id}
          <p role="status">
            {isMac
              ? "Waiting for the program. In the file dialog, Command-Shift-Period shows hidden folders."
              : "Waiting for the program."}
          </p>
        {/if}
      {/if}
      {#if programs.failure?.providerId === provider.id}
        <p class="error" role="alert">{programs.failure.error.message}</p>
      {/if}
    </li>
  {/each}
</ul>
{#if app.providers.length === 0}
  <StateNotice tone="neutral" title="No providers were found" />
{/if}

<style>
  p {
    margin: 0;
  }
  ul {
    display: grid;
    gap: 8px;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: grid;
    gap: 4px;
    padding: 8px 12px;
    border: 1px solid var(--mirno-rule);
    border-radius: var(--mirno-radius-control);
    font-size: var(--mirno-text-meta);
  }
  .muted {
    color: var(--mirno-muted);
  }
  .row,
  .name,
  .program {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }
  .name {
    font-size: var(--mirno-text-ui);
  }
  .program {
    flex-wrap: wrap;
  }
  .program p {
    display: grid;
    flex: 1 1 240px;
    gap: 2px;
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
  .error {
    color: var(--mirno-production);
    font-weight: 600;
  }
</style>
