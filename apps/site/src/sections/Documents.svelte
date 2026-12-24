<script lang="ts">
  import { fileUrl } from "../links";

  const groups = [
    {
      to: "Use it",
      read: [
        ["Demo in ten minutes", "docs/demo.md"],
        ["Accounts for Mirno", "docs/accounts.md"],
        ["Changing data", "docs/changes.md"],
        ["Backup and recovery", "docs/backup.md"],
        ["Themes", "docs/themes.md"],
      ],
    },
    {
      to: "Ask with agents",
      read: [
        ["Agents", "docs/agents.md"],
        ["Paired programs", "docs/programs.md"],
        ["Views in T3 Code", "docs/t3-code.md"],
      ],
    },
    {
      to: "Judge its safety",
      read: [
        ["Threat model", "docs/threat-model.md"],
        ["PostgreSQL and MySQL", "docs/server-engines.md"],
        ["Report a hole", "SECURITY.md"],
      ],
    },
    {
      to: "Work on it",
      read: [
        ["Contributing", "CONTRIBUTING.md"],
        ["Progress", "PROGRESS.md"],
        ["Decisions", "docs/decisions.md"],
      ],
    },
  ] as const;
</script>

<section class="wide section" id="documents">
  <h2>Read more.</h2>
  <div class="groups">
    {#each groups as { to, read } (to)}
      <div>
        <h3>{to}</h3>
        <ul>
          {#each read as [name, path] (path)}
            <li><a href={fileUrl(path)}>{name}</a></li>
          {/each}
        </ul>
      </div>
    {/each}
  </div>
</section>

<style>
  .groups {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: var(--mirno-space-6);
    margin-top: 40px;
  }
  h3 {
    margin-bottom: var(--mirno-space-2);
    font-weight: 600;
  }
  a {
    display: inline-flex;
    align-items: center;
    min-height: 44px;
    font-size: 17px;
  }
  @media (max-width: 1023px) {
    .groups {
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }
  }
</style>
