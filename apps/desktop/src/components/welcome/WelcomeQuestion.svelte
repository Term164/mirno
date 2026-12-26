<script lang="ts">
  import { environmentLabel } from "@mirno/views";
  import { useApp } from "../../context";
  import { canBeAsked } from "../../lib/rules/provider";
  import { suggestQuestions } from "../../lib/suggest";
  import WelcomeChoice from "./WelcomeChoice.svelte";

  let { onDone }: { onDone: () => void } = $props();
  const app = useApp();

  const provider = $derived(app.providers.selected);
  const agent = $derived(canBeAsked(provider));
  const connection = $derived(app.promptConnection);
  const connected = $derived(connection?.status.kind === "connected");
  const catalog = $derived(app.connections.catalogOf(connection?.id));
  const questions = $derived(
    !agent || connection?.agentReads === "never"
      ? []
      : suggestQuestions(provider, catalog, connection),
  );

  function ask(question: string): void {
    // The conversation has the window while no tab is in front.
    app.tabs.hide();
    app.threads.composer.text = question;
    onDone();
  }
</script>

{#if connection}
  <p class="aside" role="status">
    {connected ? "Connected to" : "Connecting to"}
    {connection.name} · {environmentLabel(connection.environment)}
  </p>
{/if}
{#if agent}
  <p class="how">
    Use your own words. {connection?.agentReads === "withoutAsking"
      ? "You see the SQL behind every answer."
      : "The agent asks before it reads, and you see the SQL behind every answer."}
  </p>
  {#if questions.length > 0}
    <ul aria-label="Questions to start with">
      {#each questions as question (question)}
        <li><WelcomeChoice title={question} onChoose={() => ask(question)} /></li>
      {/each}
    </ul>
    <p class="aside">A question goes into the message field. You send it.</p>
  {/if}
{:else}
  <p class="how">
    Open a table in the Explorer, or write SQL. You can set up an agent whenever you want one.
  </p>
{/if}

<style>
  .how {
    margin-top: var(--mirno-space-3);
  }
  ul {
    display: grid;
    gap: var(--mirno-space-2);
    margin: var(--mirno-space-5) 0 var(--mirno-space-3);
    padding: 0;
    list-style: none;
  }
</style>
