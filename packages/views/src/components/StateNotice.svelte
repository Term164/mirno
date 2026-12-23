<script lang="ts">
  import { CircleAlert, CircleCheck, Clock, Info, TriangleAlert } from "@lucide/svelte";
  import type { Snippet } from "svelte";

  import type { NoticeAction, NoticeTone } from "./notice";

  /** A Record, so a new tone fails the type check until it has an icon. */
  const ICONS: Record<NoticeTone, typeof Info> = {
    neutral: Info,
    info: Clock,
    review: TriangleAlert,
    production: CircleAlert,
    success: CircleCheck,
  };

  interface Props {
    tone?: NoticeTone;
    title: string;
    /** Plain sentence under the title. Use `children` for richer content. */
    body?: string | undefined;
    actions?: NoticeAction[];
    /** "status" announces politely, "alert" announces at once, "none" stays silent. */
    live?: "status" | "alert" | "none";
    /** Show the icon matching the tone. Colour is never the only cue. */
    compact?: boolean;
    children?: Snippet;
  }

  let {
    tone = "neutral",
    title,
    body,
    actions = [],
    live = "none",
    compact = false,
    children,
  }: Props = $props();
  const Icon = $derived(ICONS[tone]);
</script>

<section
  class={["notice", compact && "compact"]}
  data-tone={tone}
  role={live === "none" ? undefined : live}
  aria-label={live === "none" ? title : undefined}
>
  <span class="icon" aria-hidden="true">
    <Icon size={16} />
  </span>
  <div class="text">
    <p class="title">{title}</p>
    {#if body}<p class="body">{body}</p>{/if}
    {#if children}<div class="extra">{@render children()}</div>{/if}
    {#if actions.length > 0}
      <div class="actions">
        {#each actions as action (action.label)}
          <button
            type="button"
            class="action"
            disabled={action.disabled}
            title={action.disabled ? action.reason : undefined}
            onclick={action.onclick}
          >
            {action.label}
          </button>
          {#if action.disabled && action.reason}<span class="reason">{action.reason}</span>{/if}
        {/each}
      </div>
    {/if}
  </div>
</section>

<style>
  .notice {
    --tone: var(--mirno-muted);
    --wash: var(--mirno-header-fill);
    display: flex;
    gap: var(--mirno-space-2);
    padding: var(--mirno-space-3);
    border: 1px solid var(--mirno-rule);
    border-left: 3px solid var(--tone);
    border-radius: var(--mirno-radius-control);
    background: var(--wash);
    color: var(--mirno-ink);
    font-family: var(--mirno-font-sans);
    font-size: var(--mirno-text-ui);
    line-height: var(--mirno-leading-ui);
  }
  .notice.compact {
    padding: var(--mirno-space-2) var(--mirno-space-3);
  }
  .notice[data-tone="info"] {
    --tone: var(--mirno-info);
    --wash: var(--mirno-info-wash);
  }
  .notice[data-tone="review"] {
    --tone: var(--mirno-review);
    --wash: var(--mirno-review-wash);
  }
  .notice[data-tone="production"] {
    --tone: var(--mirno-production);
    --wash: var(--mirno-production-wash);
  }
  .notice[data-tone="success"] {
    --tone: var(--mirno-success);
    --wash: var(--mirno-success-wash);
  }
  .icon {
    display: inline-flex;
    padding-top: 2px;
    color: var(--tone);
    flex: none;
  }
  .text {
    min-width: 0;
    flex: 1;
  }
  .title {
    margin: 0;
    font-weight: 600;
  }
  .body {
    margin: 2px 0 0;
    color: var(--mirno-muted);
    overflow-wrap: anywhere;
  }
  .extra {
    margin-top: var(--mirno-space-1);
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--mirno-space-2);
    margin-top: var(--mirno-space-2);
  }
  .action {
    min-height: var(--mirno-hit);
    padding: 0 var(--mirno-space-3);
    border: 1px solid var(--mirno-edge);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-surface);
    color: var(--mirno-ink);
    font: inherit;
    font-weight: 500;
    cursor: pointer;
  }
  .action:hover:not(:disabled) {
    transition: background var(--mirno-duration-hover);
    background: var(--mirno-hover);
  }
  .action:disabled {
    cursor: not-allowed;
    color: var(--mirno-muted);
    border-style: dashed;
  }
  .action:focus-visible {
    outline: var(--mirno-ring) solid var(--mirno-focus);
    outline-offset: 1px;
  }
  .reason {
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-meta);
  }
</style>
