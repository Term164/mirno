<script lang="ts">
  import { TargetBadge, roving, signedNumber } from "@mirno/views/light";
  import { countries, question, sql, weeks } from "../sample";
  import { sqlParts } from "../sql";

  const VIEWS = ["Table", "Chart", "SQL"] as const;
  let shown: (typeof VIEWS)[number] = $state("Chart");

  const rows = countries.map((row) => ({ ...row, change: row.after - row.before }));
  const signed = (change: number) => signedNumber(String(change), { plus: true });
  const [first, ...others] = rows;
  const loss = Math.max(0, ...rows.map((row) => -row.change));
  const gain = Math.max(0, ...rows.map((row) => row.change));
  const share = (change: number) => (100 * Math.abs(change)) / (loss + gain);
  const zero = share(loss);
  const summary = `Bar chart. Change in signups: ${rows.map((row) => `${row.name} ${signed(row.change)}`).join(", ")}.`;
</script>

<section class="wide section">
  <div class="stack">
    <h2>Follow the answer back to the SQL.</h2>
    <p>
      Ask in plain English. The agent shows its query, its dates and its rows. You can edit the
      query and run it yourself.
    </p>
  </div>

  <div class="panel">
    <div class="bar">
      <h3>Signups by country, week over week</h3>
      <TargetBadge environment="production" permission="readOnly" />
    </div>
    <div class="parts">
      <div class="talk">
        <p class="question">{question}</p>
        <p class="answer">
          {first!.name} gained {first!.change} signups, from {first!.before} to {first!.after}.
        </p>
        <p>
          {others.map((row) => `${row.name} went from ${row.before} to ${row.after}.`).join(" ")}
        </p>
        <p class="quiet">
          Both are complete Monday to Sunday weeks in UTC. Deleted accounts and test accounts are
          excluded.
        </p>
      </div>
      <div class="result">
        <div
          class="tabs"
          role="tablist"
          aria-label="Ways to see the result"
          data-needs-script
          {@attach roving({ orientation: "horizontal", onMove: (i) => (shown = VIEWS[i]!) })}
        >
          {#each VIEWS as view (view)}
            <button
              type="button"
              role="tab"
              id="tab-{view}"
              aria-controls="view-{view}"
              aria-selected={shown === view}
              tabindex={shown === view ? 0 : -1}
              onclick={() => (shown = view)}
            >
              {view}
            </button>
          {/each}
        </div>

        <div
          class="view"
          id="view-Table"
          role="tabpanel"
          aria-labelledby="tab-Table"
          hidden={shown !== "Table"}
        >
          <table>
            <thead>
              <tr>
                <th scope="col">Country</th>
                <th scope="col">{weeks.before}</th>
                <th scope="col">{weeks.after}</th>
                <th scope="col">Change</th>
              </tr>
            </thead>
            <tbody>
              {#each rows as row (row.name)}
                <tr>
                  <th scope="row">{row.name}</th>
                  <td>{row.before}</td>
                  <td>{row.after}</td>
                  <td>{signed(row.change)}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>

        <div
          class="view"
          id="view-Chart"
          role="tabpanel"
          aria-labelledby="tab-Chart"
          hidden={shown !== "Chart"}
        >
          <p class="title">Change in signups by country</p>
          <p class="quiet">Absolute change, {weeks.before} to {weeks.after} 2026, UTC</p>
          <div class="chart" role="img" aria-label={summary}>
            {#each rows as row (row.name)}
              <span>{row.name}</span>
              <svg viewBox="0 0 100 28" preserveAspectRatio="none" focusable="false">
                <rect
                  x={row.change < 0 ? zero - share(row.change) : zero}
                  width={share(row.change)}
                  y="0"
                  height="28"
                  fill="var(--mirno-accent)"
                />
                <line
                  x1={zero}
                  x2={zero}
                  y1="0"
                  y2="28"
                  stroke="var(--mirno-ink)"
                  vector-effect="non-scaling-stroke"
                />
              </svg>
              <span class="value">{signed(row.change)}</span>
            {/each}
          </div>
        </div>

        <div
          class="view"
          id="view-SQL"
          role="tabpanel"
          aria-labelledby="tab-SQL"
          hidden={shown !== "SQL"}
        >
          <!-- It scrolls, so the keyboard has to reach it. -->
          <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
          <pre tabindex="0" role="group" aria-label="SQL"><code
              >{#each sqlParts(sql) as { text, kind }, i (i)}<span class={kind}>{text}</span
                >{/each}</code
            ></pre>
        </div>
      </div>
    </div>
    <p class="foot">Sample data / {rows.length} rows / nothing runs on this page</p>
  </div>
</section>

<style>
  .panel {
    margin-top: 40px;
    overflow: hidden;
    border: 1px solid var(--mirno-rule);
    border-radius: var(--mirno-radius-frame);
    background: var(--mirno-surface);
  }
  .bar {
    --mirno-text-ui: 15px;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--mirno-space-1) var(--mirno-space-4);
    padding: 14px var(--mirno-space-5);
    border-bottom: 1px solid var(--mirno-rule);
    font-size: 16px;
  }
  .parts {
    display: grid;
    grid-template-columns: minmax(0, 4fr) minmax(0, 7fr);
  }
  .talk {
    display: grid;
    align-content: start;
    gap: var(--mirno-space-4);
    padding: 28px var(--mirno-space-5);
    border-right: 1px solid var(--mirno-rule);
    font-size: 16px;
    line-height: 25px;
  }
  .question {
    padding: var(--mirno-space-3) var(--mirno-space-4);
    border-radius: var(--mirno-radius-panel);
    background: var(--mirno-rail);
  }
  .answer {
    font-size: 20px;
    font-weight: 600;
    line-height: 28px;
    text-wrap: balance;
  }
  .result {
    min-width: 0;
    padding: var(--mirno-space-4) var(--mirno-space-5) var(--mirno-space-5);
    font-size: 16px;
    line-height: 24px;
  }
  .tabs {
    display: flex;
    gap: var(--mirno-space-1);
    margin-left: -12px;
  }
  .tabs button {
    min-height: 44px;
    padding: 0 var(--mirno-space-3);
    border: 0;
    border-bottom: 2px solid transparent;
    background: none;
    color: var(--mirno-muted);
    font-weight: 600;
    cursor: pointer;
  }
  .tabs button:hover {
    color: var(--mirno-ink);
  }
  .tabs button[aria-selected="true"] {
    border-color: var(--mirno-accent);
    color: var(--mirno-accent);
  }
  /* The page below does not move when the view changes. */
  .view {
    min-height: 388px;
    padding-top: 20px;
  }
  .view :is(td, th:not(:first-child)) {
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  thead th {
    background: var(--mirno-header-fill);
    color: var(--mirno-muted);
    font-size: 15px;
  }
  .title {
    font-weight: 600;
  }
  .chart {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr) auto;
    align-items: center;
    gap: 28px var(--mirno-space-3);
    margin-top: var(--mirno-space-6);
  }
  .chart svg {
    display: block;
    width: 100%;
    height: 48px;
    overflow: visible;
  }
  .value {
    text-align: right;
    font-variant-numeric: tabular-nums;
    font-weight: 600;
  }
  pre {
    margin: 0;
    overflow-x: auto;
    font: var(--mirno-text-code) / var(--mirno-leading-code) var(--mirno-font-mono);
  }
  code {
    font: inherit;
  }
  .keyword {
    color: var(--mirno-syntax-keyword);
    font-weight: 600;
  }
  .string {
    color: var(--mirno-syntax-string);
  }
  .number {
    color: var(--mirno-syntax-number);
  }
  .foot {
    max-width: none;
    padding: var(--mirno-space-3) var(--mirno-space-5);
    border-top: 1px solid var(--mirno-rule);
    color: var(--mirno-muted);
    font: var(--mirno-text-code) / var(--mirno-leading-code) var(--mirno-font-mono);
  }
  @media (max-width: 1023px) {
    .parts {
      grid-template-columns: minmax(0, 1fr);
    }
    .talk {
      border-right: 0;
      border-bottom: 1px solid var(--mirno-rule);
    }
  }
  @media (max-width: 767px) {
    .bar,
    .talk,
    .result,
    .foot {
      padding-inline: var(--mirno-space-4);
    }
    .result {
      padding-inline: 14px;
    }
    .result :is(th, td) {
      padding-inline: 6px;
    }
  }
</style>
