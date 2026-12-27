<script lang="ts">
  import {
    CircleAlert,
    CircleCheck,
    CircleX,
    Minus,
    ShieldQuestion,
    TriangleAlert,
  } from "@lucide/svelte";
  import type { CheckReport, CheckStep, StepStatus } from "@mirno/contracts";
  import { StateNotice } from "@mirno/views";
  import { useSetup } from "../../lib/setup/context";
  import { checkTitle, identityText, statusLabel, stepLabel } from "../../lib/setup/text";
  import AccessScriptView from "./AccessScriptView.svelte";
  import AgentAccount from "./AgentAccount.svelte";
  import HostKeyCard from "./HostKeyCard.svelte";

  interface Props {
    report: CheckReport;
    /** Whether the report is about what is in the form now. */
    fresh: boolean;
    /** Whether to say what the accounts may do, beside whether Mirno could connect. */
    accounts?: boolean;
  }

  let { report, fresh, accounts = true }: Props = $props();
  const setup = useSetup();

  let results = $state<HTMLElement | undefined>();
  // The results take the focus only from the button that asked for them, or from nowhere. Someone
  // who went on to a field keeps typing there.
  $effect(() =>
    setup.focusResults.consume(() => {
      const at = document.activeElement;
      if (at === null || at === document.body || at instanceof HTMLButtonElement) results?.focus();
    }),
  );

  const TONE: Record<StepStatus, string> = {
    passed: "success",
    warning: "review",
    failed: "production",
    needsConfirmation: "review",
    skipped: "muted",
  };

  function toneOf(step: CheckStep): string {
    return TONE[step.status];
  }

  const steps = $derived(
    accounts
      ? report.steps
      : report.steps.filter(({ step }) => step !== "agentAccess" && step !== "changeAccount"),
  );
  const changeAccountUnfit = $derived(
    report.steps.some((step) => step.step === "changeAccount" && step.status !== "passed"),
  );
  /** A server on this computer often has a certificate nobody signed, and does not need one. */
  const needsNoCertificate = $derived(
    fresh &&
      setup.onThisComputer &&
      setup.values.tls === "verify" &&
      report.steps.some(({ step, status }) => step === "tls" && status === "failed"),
  );
  const identity = $derived(identityText(report.identity));
  const different = $derived(fresh && report.identity === "different");
</script>

<div
  class="results"
  role="region"
  tabindex="-1"
  bind:this={results}
  aria-labelledby="results-title"
>
  <h3 id="results-title">
    {#if fresh}
      {checkTitle(report)}
    {:else}
      Earlier result
    {/if}
  </h3>

  {#if !fresh}
    <StateNotice
      tone="review"
      compact
      title="You changed the form after this test."
      body="This is the result for the earlier settings. Test again to see the current ones."
      live="status"
    />
  {/if}

  {#if report.server}
    <p class="facts">
      {report.server.serverVersion}{report.server.database ? ` · ${report.server.database}` : ""}
    </p>
  {/if}

  <ol class={["steps", !fresh && "stale"]}>
    {#each steps as step, index (index)}
      <li data-tone={toneOf(step)}>
        <span class="mark" aria-hidden="true">
          {#if step.status === "passed"}<CircleCheck size={16} />
          {:else if step.status === "warning"}<TriangleAlert size={16} />
          {:else if step.status === "failed"}<CircleX size={16} />
          {:else if step.status === "needsConfirmation"}<ShieldQuestion size={16} />
          {:else}<Minus size={16} />{/if}
        </span>
        <div class="text">
          <p class="head">
            <span class="name">{stepLabel(step.step)}</span>
            <span class="status">{statusLabel(step.status)}</span>
          </p>
          <p class="message">{step.message}</p>
        </div>
      </li>
    {/each}
  </ol>

  {#if needsNoCertificate}
    <StateNotice
      compact
      title="This server is on your computer"
      body="What Mirno sends to it does not leave the computer, so it works without a certificate."
      actions={[
        {
          label: "Connect without encryption",
          onclick: () => void setup.testWithoutEncryption(),
          disabled: setup.busy,
        },
      ]}
    />
  {/if}

  {#if fresh && report.hostKey && report.outcome === "needsHostKey"}
    <HostKeyCard finding={report.hostKey} />
  {/if}

  {#if different}
    <div class="decision" role="group" aria-labelledby="different-title" data-tone="production">
      <p id="different-title" class="decision-title">
        <CircleAlert size={16} aria-hidden="true" /> Another database answers here
      </p>
      <p>{identity}</p>
      <p class="muted">
        Saving it for this connection treats it as the new database. Earlier access grants end.
      </p>
      <div class="choices" role="radiogroup" aria-labelledby="different-title">
        <label class="s-choice">
          <input
            type="radio"
            name="different"
            checked={setup.checkSession.differentChoice === "use"}
            onchange={() => (setup.checkSession.differentChoice = "use")}
          />
          Use this database for the connection
        </label>
        <label class="s-choice">
          <input
            type="radio"
            name="different"
            checked={setup.checkSession.differentChoice === "decline"}
            onchange={() => (setup.checkSession.differentChoice = "decline")}
          />
          Do not use it. I will check the address first.
        </label>
      </div>
    </div>
  {:else if identity && fresh && report.outcome === "connected"}
    <p class="identity">{identity}</p>
  {/if}

  {#if accounts}
    {#if report.agentAccess.kind === "allowed"}
      <StateNotice
        tone="success"
        compact
        title="Agents can use this account"
        body="The account can only read."
      />
    {/if}
    {#if report.agentAccess.kind === "refused"}
      <AgentAccount reasons={report.agentAccess.reasons}>
        {#snippet script(open)}
          <AccessScriptView creates="a read-only account" script={report.accessScript} {open} />
        {/snippet}
      </AgentAccount>
    {:else}
      <AccessScriptView creates="a read-only account" script={report.accessScript} open={false} />
    {/if}
    {#if !setup.createsAccounts || changeAccountUnfit}
      <AccessScriptView
        creates="an account for changes"
        script={report.changeScript}
        open={changeAccountUnfit}
      />
    {/if}
  {/if}
</div>

<style>
  .results {
    display: grid;
    gap: var(--mirno-space-3);
    outline-offset: 4px;
  }
  h3 {
    font-size: var(--mirno-text-chat);
  }
  .facts {
    color: var(--mirno-muted);
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-code);
  }
  .steps {
    display: grid;
    gap: 0;
    margin: 0;
    padding: 0;
    list-style: none;
    border: 1px solid var(--mirno-rule);
    border-radius: var(--mirno-radius-control);
  }
  .steps.stale {
    opacity: 0.7;
  }
  .steps li {
    --tone: var(--mirno-muted);
    display: flex;
    gap: var(--mirno-space-2);
    padding: var(--mirno-space-2) var(--mirno-space-3);
  }
  .steps li + li {
    border-top: 1px solid var(--mirno-rule);
  }
  .steps li[data-tone="success"] {
    --tone: var(--mirno-success);
  }
  .steps li[data-tone="review"] {
    --tone: var(--mirno-review);
  }
  .steps li[data-tone="production"] {
    --tone: var(--mirno-production);
  }
  .mark {
    display: inline-flex;
    padding-top: 2px;
    color: var(--tone);
    flex: none;
  }
  .text {
    min-width: 0;
  }
  .head {
    display: flex;
    flex-wrap: wrap;
    gap: 0 var(--mirno-space-2);
  }
  .name {
    font-weight: 600;
  }
  .status {
    color: var(--tone);
    font-weight: 600;
  }
  .message {
    color: var(--mirno-muted);
    overflow-wrap: anywhere;
  }
  .identity {
    color: var(--mirno-muted);
  }
  .decision {
    display: grid;
    gap: var(--mirno-space-2);
    padding: var(--mirno-space-3);
    border: 1px solid var(--mirno-rule);
    border-left: 3px solid var(--mirno-production);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-production-wash);
  }
  .decision-title {
    display: flex;
    align-items: center;
    gap: var(--mirno-space-2);
    font-weight: 600;
  }
  .decision-title :global(svg) {
    color: var(--mirno-production);
  }
  .muted {
    color: var(--mirno-muted);
  }
</style>
