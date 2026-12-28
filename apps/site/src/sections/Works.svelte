<script lang="ts">
  import { defaults } from "@mirno/contracts";
  import { download, fileUrl, sourceIsPublic } from "../links";

  const install = download
    ? {
        today: "A signed disk image for Macs, a setup program for Windows, or build it from source",
        later: "A signed setup program for Windows, and updates from inside Mirno",
      }
    : { today: sourceIsPublic ? "Build it from source" : "", later: "Downloads and signed builds" };

  /** What docs/capabilities.md says, in short. Change both together. */
  const areas = [
    {
      area: "Read",
      today: "SQLite, PostgreSQL 14 or later, MySQL 8.0.16 or later",
      later: "Tests on hosted services, and on versions other than PostgreSQL 18 and MySQL 8.4",
    },
    {
      area: "Change and undo",
      today: `Update up to ${defaults.changes.rowsMax} rows of one table, on SQLite, PostgreSQL 18 and MySQL 8.4. Add and delete rows on a local database`,
      later: "Adding and deleting rows elsewhere, changing table definitions",
    },
    {
      area: "Agents",
      today: "Claude Code. Other programs that speak MCP can be paired",
      later:
        "Codex is built in, but has not answered a real question. An agent whose model runs on your computer",
    },
    {
      area: "Results",
      today: "Table, chart and plan. Rows can be copied, or saved as CSV or JSON",
      later: "Excel files",
    },
    {
      area: "Look",
      today: "Light and dark, Catppuccin, your own theme and your own code font",
      later: "",
    },
    {
      area: "Platforms",
      today: "macOS on Apple silicon, and 64-bit Windows",
      later: "Linux",
    },
    { area: "Install", ...install },
  ];
</script>

<section class="wide section" id="works">
  <div class="stack">
    <h2>What works today, and what does not.</h2>
    <p>Mirno is in early development and has only been tested on sample data.</p>
  </div>
  <table class="facts">
    <thead>
      <tr>
        <th scope="col"><span class="mirno-sr-only">Area</span></th>
        <th scope="col">Today</th>
        <th scope="col">Not yet</th>
      </tr>
    </thead>
    <tbody>
      {#each areas as { area, today, later } (area)}
        <tr>
          <th scope="row">{area}</th>
          <td>
            {#if today}<span class="label">Today:{" "}</span>{today}{/if}
          </td>
          <td>
            {#if later}<span class="label">Not yet:{" "}</span>{later}{/if}
          </td>
        </tr>
      {/each}
    </tbody>
  </table>
  {#if sourceIsPublic}
    <p><a href={fileUrl("docs/capabilities.md")}>The full list, with every tested version</a></p>
  {/if}
</section>

<style>
  table {
    margin-block: 32px 20px;
    table-layout: fixed;
  }
  th {
    position: relative;
  }
  th:first-child {
    width: 20%;
  }
  @media (max-width: 767px) {
    th:first-child {
      width: auto;
    }
  }
</style>
