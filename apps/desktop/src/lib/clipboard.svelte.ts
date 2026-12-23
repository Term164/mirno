import { defaults } from "@mirno/contracts";
import { announcer } from "./announce.svelte";

/**
 * Copies text and keeps what a button needs to show it: which item was copied, for how long, and
 * whether the clipboard refused. Create it while a component starts, so its timer ends with it.
 */
export class CopyFeedback<K = true> {
  /** The key of the item just copied, or null once the notice has faded. */
  copied = $state<K | null>(null);
  refused = $state(false);
  #timer: ReturnType<typeof setTimeout> | undefined;

  constructor() {
    $effect(() => () => clearTimeout(this.#timer));
  }

  /** True when the text is on the clipboard. `spoken` is what a screen reader hears then. */
  async copy(text: string, key: K, spoken: string): Promise<boolean> {
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      this.refused = true;
      return false;
    }
    this.refused = false;
    this.copied = key;
    announcer.say(spoken);
    clearTimeout(this.#timer);
    this.#timer = setTimeout(() => (this.copied = null), defaults.setupWindow.copiedNoticeMs);
    return true;
  }
}
