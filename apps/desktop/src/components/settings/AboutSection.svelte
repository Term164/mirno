<script lang="ts">
  import { dialectLabel, environmentLabel, repeatsEnvironment } from "@mirno/views";
  import { useApp } from "../../context";
  import ThirdPartyNotices from "./ThirdPartyNotices.svelte";

  const app = useApp();
</script>

<dl class="about">
  <dt>Version</dt>
  <dd>{app.appVersion || "unknown"}</dd>
  <dt>Project</dt>
  <dd>{app.project?.name ?? "none"}</dd>
  <dt>Connections</dt>
  <dd>
    {#each app.projectConnections as c (c.id)}<div>
        {c.name}{repeatsEnvironment(c.environment, c.name)
          ? ""
          : ` · ${environmentLabel(c.environment)}`} · {dialectLabel(c.dialect)}
      </div>{/each}
  </dd>
  <dt>Licence</dt>
  <dd>The source code is under the MIT licence.</dd>
</dl>
<ThirdPartyNotices />

<style>
  .about {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 6px 16px;
    margin: 0;
  }
  .about dt {
    color: var(--mirno-muted);
    font-weight: 600;
  }
  .about dd {
    margin: 0;
  }
</style>
