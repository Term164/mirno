<script lang="ts">
  import { onMount } from "svelte";

  interface Props {
    value: string;
    label: string;
    class?: string;
    /** No more than this can be typed. */
    maxLength?: number;
    onCommit: (text: string) => void;
    onCancel: () => void;
  }

  let { value, label, class: className = "", maxLength, onCommit, onCancel }: Props = $props();

  // The field starts from the value it was given and is then the person's.
  // svelte-ignore state_referenced_locally
  let draft = $state(value);
  let field: HTMLInputElement;
  // The first of Enter, Escape or blur decides. Removing the field fires blur, and that must not
  // save a second time or save what Escape threw away.
  let settled = false;

  onMount(() => {
    field.focus();
    field.select();
  });

  function commit(): void {
    if (settled) return;
    settled = true;
    onCommit(draft);
  }

  function cancel(): void {
    if (settled) return;
    settled = true;
    onCancel();
  }
</script>

<input
  bind:this={field}
  class={className}
  aria-label={label}
  maxlength={maxLength}
  bind:value={draft}
  onkeydown={(event) => {
    if (event.key === "Enter") {
      // The focus moves on, and the same press must not act on what gets it.
      event.preventDefault();
      commit();
    } else if (event.key === "Escape") {
      event.stopPropagation();
      cancel();
    }
  }}
  onblur={commit}
/>
