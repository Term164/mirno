<script lang="ts">
  import type { Environment, Permission } from "@mirno/contracts";
  import { TargetIcon, presentTarget } from "@mirno/views/light";

  /** The connections of the sample project, and a new one. The words and tones are the app's. */
  const targets: { environment: Environment; permission: Permission; snapshotAt?: string }[] = [
    { environment: "local", permission: "reviewChanges" },
    { environment: "sandbox", permission: "reviewChanges" },
    {
      environment: "productionDump",
      permission: "reviewChanges",
      snapshotAt: "2026-12-18T02:00:00Z",
    },
    { environment: "production", permission: "readOnly" },
    { environment: "unclassified", permission: "restricted" },
  ];
</script>

<section class="wide section halves">
  <div class="stack">
    <h2>You always know where you are.</h2>
    <p>
      You have the right SQL open, two connections that look alike, and your finger above Enter.
      Mirno is built for that moment.
    </p>
    <p>
      Every tab keeps the database it was opened on. Switching to another environment never moves
      your work, and the button says where it runs: <strong>Run on Production</strong>.
    </p>
    <p>
      Each connection shows its environment and what you may do there. A new one is Unknown until
      you say what it is.
    </p>
  </div>
  <ul>
    {#each targets as target (target.environment)}
      {@const { environment, detail, tone } = presentTarget(target)}
      <li data-tone={tone}>
        <TargetIcon environment={target.environment} size={28} />
        <strong>{environment}</strong>
        <span class="detail">{detail}</span>
      </li>
    {/each}
  </ul>
</section>

<style>
  ul {
    border-top: 1px solid var(--mirno-rule);
  }
  li {
    display: grid;
    grid-template-columns: 32px 1fr auto;
    align-items: center;
    gap: 0 var(--mirno-space-4);
    padding-block: 18px;
    border-bottom: 1px solid var(--mirno-rule);
    color: var(--mirno-accent);
  }
  li[data-tone="info"] {
    color: var(--mirno-info);
  }
  li[data-tone="review"] {
    color: var(--mirno-review);
  }
  li[data-tone="production"] {
    color: var(--mirno-production);
  }
  strong {
    font-weight: 600;
  }
  li strong {
    font: 700 clamp(24px, 2.6vw, 34px) / 1.15 var(--mirno-font-display);
    letter-spacing: var(--mirno-tracking-section);
  }
  .detail {
    font-size: 16px;
    font-weight: 600;
  }
  @media (max-width: 767px) {
    .detail {
      grid-column: 2;
    }
  }
</style>
