<script lang="ts">
  import { defaults, type ClientId, type PairedClient } from "@mirno/contracts";
  import { StateNotice, formatUtc } from "@mirno/views";
  import { onMount } from "svelte";
  import { useApp, useUi } from "../../context";
  import { announcer } from "../../lib/announce.svelte";
  import { connectedText } from "../../lib/rules/pairing";
  import ProgramSetup from "./ProgramSetup.svelte";

  const app = useApp();
  const ui = useUi();
  const programs = app.programs;

  let name = $state("");
  let projectId = $state(app.projectId ?? app.projects[0]?.id ?? "");
  let latest = $state<ClientId | null>(null);

  const waiting = $derived(app.access.ofPrograms.length);
  const ready = $derived(name.trim() !== "" && projectId !== "" && !programs.pairing);

  onMount(() => void programs.load());

  function projectName(id: string): string {
    return app.projects.find((project) => project.id === id)?.name ?? "Removed project";
  }

  async function pair(event: SubmitEvent): Promise<void> {
    event.preventDefault();
    if (!ready) return;
    const client = await programs.pair(projectId, name);
    if (!client) return;
    name = "";
    latest = client.id;
    announcer.say(`${client.name} is paired. Its settings need the program and arguments shown.`);
  }

  async function remove(client: PairedClient): Promise<void> {
    if (await programs.remove(client.id)) announcer.say(`${client.name} was removed.`);
  }
</script>

<p class="muted">
  Pair a program, such as an editor with its own agent, to let it use one project through Mirno. It
  can draft changes for you to review. Mirno asks you before it reads anything.
</p>

{#if waiting > 0}
  <StateNotice
    tone="neutral"
    title="A program is waiting for your answer"
    compact
    actions={[{ label: "Show the question", onclick: () => (ui.settingsOpen = false) }]}
  />
{/if}

{#if programs.unavailable}
  <StateNotice
    tone="neutral"
    title="Programs cannot connect now"
    body={programs.unavailable}
    compact
  />
{:else}
  <form onsubmit={(event) => void pair(event)}>
    <label>
      Program name
      <input
        class="m-input"
        bind:value={name}
        maxlength={defaults.pairing.nameMaxChars}
        placeholder="T3 Code"
        autocomplete="off"
        spellcheck="false"
      />
    </label>
    <label>
      Project
      <select class="m-input" bind:value={projectId}>
        {#each app.projects as project (project.id)}
          <option value={project.id}>{project.name}</option>
        {/each}
      </select>
    </label>
    <button type="submit" class="m-btn accent" disabled={!ready}>Pair…</button>
  </form>
{/if}
{#if programs.pairing}<p class="wait" role="status">Confirm in the Mirno dialog.</p>{/if}
{#if programs.error}<p class="error" role="alert">{programs.error.message}</p>{/if}

<h3>Paired programs</h3>
{#if programs.list.length === 0}<p class="muted">No program is paired.</p>{/if}
<ul>
  {#each programs.list as client (client.id)}
    <li>
      <div class="head">
        <div>
          <strong>{client.name}</strong>
          <span class="muted">· {projectName(client.projectId)} · {connectedText(client)}</span>
          <p class="detail">Paired {formatUtc(client.createdAt)}</p>
        </div>
        <button
          type="button"
          class="m-btn"
          onclick={() => void remove(client)}
          aria-label="Remove {client.name}"
        >
          Remove
        </button>
      </div>
      {#if client.start}
        <ProgramSetup name={client.name} start={client.start} open={client.id === latest} />
      {/if}
    </li>
  {/each}
</ul>

<style>
  p {
    margin: 0;
  }
  h3 {
    font-size: var(--mirno-text-chat);
  }
  .muted,
  .detail {
    color: var(--mirno-muted);
  }
  .detail {
    font-size: var(--mirno-text-meta);
  }
  form {
    display: flex;
    flex-wrap: wrap;
    align-items: end;
    gap: 8px 12px;
  }
  label {
    display: grid;
    flex: 1 1 160px;
    gap: 4px;
    font-size: var(--mirno-text-meta);
    font-weight: 600;
  }
  .m-input {
    font-weight: 400;
  }
  .wait {
    font-weight: 600;
    color: var(--mirno-info);
  }
  .error {
    color: var(--mirno-production);
    font-weight: 600;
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
  }
  .head {
    display: flex;
    justify-content: space-between;
    gap: 12px;
  }
  .m-btn {
    align-self: start;
  }
  form .m-btn {
    align-self: end;
  }
</style>
