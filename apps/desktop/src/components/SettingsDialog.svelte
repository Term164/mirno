<script lang="ts">
  import { X } from "@lucide/svelte";
  import { StateNotice, environmentLabel, formatUtc } from "@mirno/views";
  import { Dialog } from "bits-ui";
  import { useApp, useUi } from "../context";
  import { prefs } from "../lib/prefs.svelte";
  import type { SettingsSection } from "../lib/state/ui.svelte";

  const app = useApp();
  const ui = useUi();

  const sections: { id: SettingsSection; label: string }[] = [
    { id: "appearance", label: "Appearance" },
    { id: "access", label: "Access grants" },
    { id: "providers", label: "Providers" },
    { id: "about", label: "About" },
  ];

  const active = $derived(
    app.access.grants.filter((g) => g.revokedAt === null && Date.parse(g.expiresAt) > app.now),
  );
  const past = $derived(
    app.access.grants.filter((g) => g.revokedAt !== null || Date.parse(g.expiresAt) <= app.now),
  );

  function connectionName(id: string): string {
    return app.connection(id)?.name ?? "Removed connection";
  }

  function onNav(event: KeyboardEvent, index: number): void {
    const next = event.key === "ArrowDown" ? index + 1 : event.key === "ArrowUp" ? index - 1 : null;
    if (next === null) return;
    event.preventDefault();
    const target = sections[(next + sections.length) % sections.length];
    if (target) {
      ui.settingsSection = target.id;
      queueMicrotask(() => document.getElementById(`settings-nav-${target.id}`)?.focus());
    }
  }

  const SETUP: Record<string, string> = {
    notInstalled: "Install its command line tool, then press Check again.",
    notAuthenticated: "Sign in using the provider's own app or command, then press Check again.",
  };
</script>

<Dialog.Root bind:open={ui.settingsOpen}>
  <Dialog.Portal>
    <Dialog.Overlay class="mirno-overlay" />
    <Dialog.Content class="settings-dialog" aria-describedby={undefined}>
      <header>
        <Dialog.Title class="title">Settings</Dialog.Title>
        <Dialog.Close class="close" aria-label="Close settings">
          <X size={16} aria-hidden="true" />
        </Dialog.Close>
      </header>
      <div class="body">
        <nav aria-label="Settings sections">
          {#each sections as section, index (section.id)}
            <button
              id="settings-nav-{section.id}"
              type="button"
              aria-current={ui.settingsSection === section.id ? "page" : undefined}
              class={ui.settingsSection === section.id ? "active" : undefined}
              onclick={() => (ui.settingsSection = section.id)}
              onkeydown={(e) => onNav(e, index)}
            >
              {section.label}
            </button>
          {/each}
        </nav>

        <div class="panel">
          {#if ui.settingsSection === "appearance"}
            <fieldset>
              <legend>Theme</legend>
              {#each [["system", "Match system"], ["light", "Light"], ["dark", "Dark"]] as const as [value, label] (value)}
                <label>
                  <input
                    type="radio"
                    name="theme"
                    {value}
                    checked={prefs.theme === value}
                    onchange={() => prefs.setTheme(value)}
                  />
                  {label}
                </label>
              {/each}
            </fieldset>
            <fieldset>
              <legend>Density</legend>
              {#each [["compact", "Compact"], ["comfortable", "Comfortable"]] as const as [value, label] (value)}
                <label>
                  <input
                    type="radio"
                    name="density"
                    {value}
                    checked={prefs.density === value}
                    onchange={() => prefs.setDensity(value)}
                  />
                  {label}
                </label>
              {/each}
            </fieldset>
          {:else if ui.settingsSection === "access"}
            <h3>Active grants</h3>
            {#if active.length === 0}
              <p class="muted">
                No agent can read anything right now. Access is asked for when an agent needs it.
              </p>
            {/if}
            <ul class="grants">
              {#each active as grant (grant.id)}
                <li>
                  <div>
                    <strong>{connectionName(grant.connectionId)}</strong>
                    <span class="muted">
                      · {grant.actor.kind === "agent"
                        ? "agent"
                        : grant.actor.kind === "externalClient"
                          ? grant.actor.name
                          : "you"}
                    </span>
                    <p class="detail">
                      {grant.tables.length === 0
                        ? "Every table the restricted reader sees"
                        : grant.tables.map((t) => `${t.schema}.${t.name}`).join(", ")}
                      · {grant.actions.join(", ")}
                      {#if grant.deniedColumns.length > 0}
                        · hidden columns: {grant.deniedColumns.join(", ")}{/if}
                    </p>
                    <p class="detail">Expires {formatUtc(grant.expiresAt)}</p>
                  </div>
                  <button
                    type="button"
                    onclick={() => void app.access.revokeGrant(grant.id)}
                    aria-label="Revoke access to {connectionName(grant.connectionId)}"
                  >
                    Revoke
                  </button>
                </li>
              {/each}
            </ul>
            {#if past.length > 0}
              <h3>Ended</h3>
              <ul class="grants past">
                {#each past as grant (grant.id)}
                  <li>
                    <div>
                      {connectionName(grant.connectionId)}
                      <span class="muted">
                        · {grant.revokedAt
                          ? `revoked ${formatUtc(grant.revokedAt)}`
                          : `expired ${formatUtc(grant.expiresAt)}`}
                      </span>
                    </div>
                  </li>
                {/each}
              </ul>
            {/if}
          {:else if ui.settingsSection === "providers"}
            <div class="row">
              <p class="muted">
                Mirno uses agents that are already on this device. It does not sell model credits.
              </p>
              <button
                type="button"
                disabled={app.providersRefreshing}
                onclick={() => void app.refreshProviders()}
              >
                {app.providersRefreshing ? "Checking" : "Check again"}
              </button>
            </div>
            <ul class="providers">
              {#each app.providers as provider (provider.id)}
                <li>
                  <div class="name">
                    <strong>{provider.name}</strong>
                    <span class="st">
                      {provider.status.kind === "ready"
                        ? `Ready · ${provider.status.version}`
                        : provider.status.kind === "notInstalled"
                          ? "Not installed"
                          : provider.status.kind === "notAuthenticated"
                            ? "Not signed in"
                            : provider.status.kind === "unsupportedVersion"
                              ? `Unsupported version ${provider.status.version}`
                              : "Unavailable"}
                    </span>
                  </div>
                  <p class="detail">
                    {provider.leavesDevice
                      ? "Sends the data you allow to a remote service."
                      : "Stays on this device."}
                  </p>
                  {#if provider.disclosure}<p class="detail">{provider.disclosure}</p>{/if}
                  {#if provider.status.kind === "unavailable" || provider.status.kind === "unsupportedVersion"}<p
                      class="detail"
                    >
                      {provider.status.reason}
                    </p>{/if}
                  {#if SETUP[provider.status.kind]}<p class="detail">
                      {SETUP[provider.status.kind]}
                    </p>{/if}
                </li>
              {/each}
            </ul>
            {#if app.providers.length === 0}<StateNotice
                tone="neutral"
                title="No providers were found"
              />{/if}
          {:else}
            <dl class="about">
              <dt>Version</dt>
              <dd>{app.appVersion || "unknown"}</dd>
              <dt>Project</dt>
              <dd>{app.project?.name ?? "none"}</dd>
              <dt>Connections</dt>
              <dd>
                {#each app.projectConnections as c (c.id)}<div>
                    {c.name} · {environmentLabel(c.environment)} · {c.dialect}
                  </div>{/each}
              </dd>
              <dt>Licence</dt>
              <dd>Source under MIT. Official binaries are free for personal use.</dd>
            </dl>
          {/if}
        </div>
      </div>
    </Dialog.Content>
  </Dialog.Portal>
</Dialog.Root>

<style>
  :global(.settings-dialog) {
    position: fixed;
    z-index: 61;
    top: 10vh;
    left: 50%;
    width: min(720px, calc(100vw - 32px));
    max-height: 78vh;
    display: flex;
    flex-direction: column;
    transform: translateX(-50%);
    border: 1px solid var(--mirno-edge);
    border-radius: var(--mirno-radius-card);
    background: var(--mirno-surface);
    box-shadow: var(--mirno-shadow-float);
  }
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 8px 8px 8px 20px;
    border-bottom: 1px solid var(--mirno-rule);
  }
  :global(.settings-dialog .title) {
    font-size: var(--mirno-text-heading);
    font-weight: 700;
  }
  :global(.settings-dialog .close) {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 28px;
    height: 28px;
    border: 0;
    border-radius: var(--mirno-radius-control);
    background: none;
    color: var(--mirno-muted);
  }
  :global(.settings-dialog .close:hover) {
    background: var(--mirno-hover);
  }
  .body {
    display: flex;
    min-height: 0;
    flex: 1;
  }
  nav {
    display: flex;
    flex-direction: column;
    width: 160px;
    flex: none;
    padding: 8px;
    border-right: 1px solid var(--mirno-rule);
  }
  nav button {
    min-height: 28px;
    padding: 0 8px;
    border: 0;
    border-radius: var(--mirno-radius-control);
    background: none;
    text-align: left;
    color: var(--mirno-muted);
  }
  nav button:hover {
    background: var(--mirno-hover);
  }
  nav button.active {
    background: var(--mirno-selected);
    color: var(--mirno-ink);
    font-weight: 600;
  }
  .panel {
    flex: 1;
    min-width: 0;
    overflow: auto;
    padding: 16px 20px;
    display: grid;
    gap: 12px;
    align-content: start;
  }
  fieldset {
    display: grid;
    gap: 4px;
    margin: 0;
    padding: 0;
    border: 0;
  }
  legend {
    padding: 0;
    font-weight: 700;
    margin-bottom: 4px;
  }
  label {
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 24px;
  }
  h3 {
    font-size: var(--mirno-text-chat);
  }
  .muted,
  .detail {
    margin: 0;
    color: var(--mirno-muted);
  }
  .detail {
    font-size: var(--mirno-text-meta);
    overflow-wrap: anywhere;
  }
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
    display: grid;
    gap: 8px;
  }
  .grants li {
    display: flex;
    justify-content: space-between;
    gap: 12px;
    padding: 8px 12px;
    border: 1px solid var(--mirno-rule);
    border-radius: var(--mirno-radius-control);
  }
  .grants.past li {
    border-style: dashed;
  }
  .providers li {
    padding: 8px 12px;
    border: 1px solid var(--mirno-rule);
    border-radius: var(--mirno-radius-control);
  }
  .name {
    display: flex;
    justify-content: space-between;
  }
  .st {
    color: var(--mirno-muted);
  }
  .row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }
  button:not(nav button) {
    min-height: 28px;
    padding: 0 12px;
    border: 1px solid var(--mirno-edge);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-surface);
    color: var(--mirno-ink);
    font-weight: 600;
    align-self: start;
  }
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
