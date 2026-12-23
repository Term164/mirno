<script lang="ts">
  import type { Environment, Permission } from "@mirno/contracts";
  import {
    ChangeReviewCard,
    GeneratedRows,
    ReceiptCard,
    ResultGrid,
    StateNotice,
    TargetBadge,
    Wordmark,
  } from "@mirno/views";
  import "../../app.css";
  import { prefs } from "../prefs.svelte";
  import { ACTIVITY_COLUMNS, activitySample } from "./lumen";
  import { fixture } from "./fixtures";

  const grid: [Environment, Permission][] = [
    ["local", "reviewChanges"],
    ["sandbox", "reviewChanges"],
    ["productionDump", "readOnly"],
    ["production", "readOnly"],
    ["production", "reviewChanges"],
    ["unclassified", "readOnly"],
  ];

  const preview = fixture("preview").seed.proposals?.find((p) => p.state.kind === "previewed");
  const unknown = fixture("unknown-outcome").seed.receipts?.[0];
  const rows = new GeneratedRows(1_000_000, activitySample);
  const previewState = preview?.state.kind === "previewed" ? preview.state : null;
</script>

<main class="mirno-view page">
  <header>
    <Wordmark size={22} />
    <label>
      Theme
      <select
        value={prefs.theme}
        onchange={(e) => prefs.setTheme(e.currentTarget.value as "system" | "light" | "dark")}
      >
        <option value="system">System</option><option value="light">Light</option><option
          value="dark"
        >
          Dark
        </option>
      </select>
    </label>
  </header>

  <section aria-labelledby="h-target">
    <h2 id="h-target">Target badges</h2>
    <ul class="row">
      {#each grid as [environment, permission] (`${environment}-${permission}`)}
        <li>
          <TargetBadge
            {environment}
            {permission}
            snapshotAt={environment === "productionDump" ? "2026-12-14T03:00:00Z" : null}
            variant="pill"
          />
        </li>
      {/each}
    </ul>
  </section>

  <section aria-labelledby="h-notice">
    <h2 id="h-notice">State notices</h2>
    <StateNotice tone="neutral" title="Neutral" body="Plain information." />
    <StateNotice tone="info" title="Info" body="Something is happening." />
    <StateNotice tone="review" title="Review" body="This needs a look." />
    <StateNotice tone="production" title="Problem" body="This did not work." />
    <StateNotice tone="success" title="Done" body="This worked." />
  </section>

  {#if preview && previewState}
    <section aria-labelledby="h-review">
      <h2 id="h-review">Change review</h2>
      <ChangeReviewCard
        projectName="Lumen"
        environment="production"
        connectionName="Production"
        endpoint="lumen_production.sqlite"
        database={preview.target.database}
        server={previewState.server}
        dialect="sqlite"
        plan={previewState.plan}
        recovery={previewState.recovery}
        secondsRemaining={540}
        review={{ mode: "inspect", onOpenReview: () => undefined }}
        onCancel={() => undefined}
      />
    </section>
  {/if}

  {#if unknown}
    <section aria-labelledby="h-receipt">
      <h2 id="h-receipt">Receipt</h2>
      <ReceiptCard
        receipt={unknown}
        environment="production"
        permission="reviewChanges"
        connectionName="Production"
      />
    </section>
  {/if}

  <section aria-labelledby="h-grid">
    <h2 id="h-grid">One million rows</h2>
    <div class="grid">
      <ResultGrid
        columns={ACTIVITY_COLUMNS}
        source={rows}
        label="Activity samples, one million rows"
      />
    </div>
  </section>
</main>

<style>
  .page {
    max-width: 960px;
    margin: 0 auto;
    padding: 24px;
    display: grid;
    gap: 24px;
    min-height: 100%;
    background: var(--mirno-canvas);
    color: var(--mirno-ink);
  }
  header {
    display: flex;
    justify-content: space-between;
    align-items: center;
  }
  h2 {
    font-size: var(--mirno-text-heading);
    margin-bottom: 8px;
  }
  section {
    display: grid;
    gap: 8px;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: 12px;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .grid {
    display: grid;
    height: 420px;
    border: 1px solid var(--mirno-rule);
  }
</style>
