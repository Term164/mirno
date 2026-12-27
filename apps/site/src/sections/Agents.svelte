<script lang="ts">
  import { defaults } from "@mirno/contracts";
  import { formatCount } from "@mirno/views/plain";
  import { fileUrl, sourceIsPublic } from "../links";
  import Shot from "../parts/Shot.svelte";

  const { maxRows, timeoutMs } = defaults.limits.agent;
  const surfaces = [
    {
      who: "Agents",
      can: "Read what you allowed, draft a change",
      cannot: "Preview, approve, see receipts",
    },
    {
      who: "Review window",
      can: "Preview, start a test, ask for the system dialog",
      cannot: "Approve",
    },
    { who: "System dialog", can: "Approve once, when you say so", cannot: "" },
  ];
</script>

<section class="wide section" id="agents">
  <div class="stack">
    <h2>Agents ask first.</h2>
    <p>
      Mirno starts the Claude Code or Codex you have installed and signed in to. It sells no tokens
      and never reads your sign-in. No agent? The client works without one. Codex is built in, but
      has not answered a real question in Mirno yet.
    </p>
    <p>
      Before an agent reads, you see which tables it wants and whether rows go to a remote model.
      You can hide columns, and take the access back. For a local database it asks once in a
      conversation, or not at all if you say so.
    </p>
    <p>
      It reads through a connection that cannot write, one statement at a time, with at most {timeoutMs /
        1000} seconds and {formatCount(maxRows)} rows for each.
    </p>
    <table class="facts">
      <thead>
        <tr><th scope="col">Who</th><th scope="col">Can</th><th scope="col">Cannot</th></tr>
      </thead>
      <tbody>
        {#each surfaces as { who, can, cannot } (who)}
          <tr>
            <th scope="row">{who}</th>
            <td><span class="label">Can:{" "}</span>{can}</td>
            <td>
              {#if cannot}<span class="label">Cannot:{" "}</span>{cannot}{/if}
            </td>
          </tr>
        {/each}
      </tbody>
    </table>
    <p>
      This covers what goes through Mirno. An agent with its own shell and its own password for your
      database can go around it.
      {#if sourceIsPublic}
        <a href={fileUrl("docs/threat-model.md")}>Read the threat model</a>
      {/if}
    </p>
    <p>
      Mirno has no account and no telemetry. Conversations and SQL are encrypted on your computer,
      and passwords stay in its credential store.
    </p>
  </div>
  <div class="shot">
    <Shot
      name="access"
      drawn="352px"
      alt="A simulated agent asks for access to Production, which is read only. It wants to read the definition of the table accounts and run read-only queries. The column recovery_code is always hidden, and more columns can be chosen to hide. The buttons are Deny and Allow."
      caption="The question an agent has to ask first. This simulated one stays on your computer. For Claude Code and Codex it says that a remote model is used."
    />
  </div>
</section>

<style>
  section {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 352px;
    gap: 40px 72px;
    align-items: start;
  }
  .shot {
    max-width: 352px;
  }
  @media (max-width: 1023px) {
    section {
      grid-template-columns: minmax(0, 1fr);
    }
  }
</style>
