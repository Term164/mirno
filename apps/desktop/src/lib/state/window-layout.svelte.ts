import { defaults } from "@mirno/contracts";
import {
  computeLayout,
  resizePane,
  withConversation,
  type ComputedLayout,
  type SavedLayout,
} from "../layout";
import { prefs } from "../prefs.svelte";
import { canBeAsked } from "../rules/provider";
import type { AppState } from "./app.svelte";

export type Pane = "rail" | "agent";

type LayoutHost = Pick<AppState, "tabs" | "projectConnections" | "providers" | "threads">;

const OPEN = { rail: "railOpen", agent: "agentOpen" } as const satisfies Record<
  Pane,
  keyof SavedLayout
>;
const isDocked = (layout: ComputedLayout, pane: Pane): boolean =>
  pane === "rail" ? layout.railDocked : layout.agentDocked;

/** Which panes the window shows and where: beside the work, over it, or in its place. */
export class WindowLayout {
  readonly #host: LayoutHost;
  width = $state(
    typeof window === "undefined" ? defaults.layout.fallbackWidthPx : window.innerWidth,
  );
  /** A collapsed pane that was asked for, to show over the work instead of beside it. */
  #overlay = $state<Pane | null>(null);
  /** The conversation was in use when a tab opened, so it stays beside it. */
  #inUse = $state(false);
  #wasHome = false;

  constructor(host: LayoutHost) {
    this.#host = host;
  }

  /** Whether there is an agent to ask. */
  readonly agentUsable = $derived.by(() => canBeAsked(this.#host.providers.selected));

  /**
   * The conversation has the window while no tab is in front. Without an agent to ask, the window
   * starts on the tables instead.
   */
  readonly home = $derived.by(
    () =>
      this.#host.tabs.active === null &&
      this.#host.projectConnections.length > 0 &&
      (this.agentUsable || this.#host.threads.conversations.active !== null),
  );

  readonly panes = $derived.by(() =>
    computeLayout(
      this.width,
      this.home
        ? { ...prefs.layout, agentOpen: false }
        : withConversation(prefs.layout, this.#inUse || this.#host.threads.composer.inConversation),
    ),
  );

  /** The pane over the work, if there is one. */
  readonly overlay = $derived.by((): Pane | null => {
    const pane = this.#overlay;
    if (pane === null || isDocked(this.panes, pane)) return null;
    return pane === "agent" && this.home ? null : pane;
  });

  /** Whether the conversation can be seen now, in whichever place. */
  readonly conversationShown = $derived.by(
    () => this.home || this.panes.agentDocked || this.overlay === "agent",
  );

  /**
   * The conversation takes the window or makes room for a tab. The window calls this before it is
   * drawn. A conversation that was in use stays beside the tab.
   */
  settle(): void {
    const { home } = this;
    if (home === this.#wasHome) return;
    this.#wasHome = home;
    this.closeOverlay();
    if (home) return;
    const { composer, conversations } = this.#host.threads;
    this.#inUse = composer.text.trim() !== "" || composer.sending || conversations.active !== null;
    // Closed beside an earlier tab. It was just used, so it does not go away now.
    if (this.#inUse && prefs.layout.agentOpen === false)
      prefs.setLayout({ ...prefs.layout, agentOpen: null });
  }

  /** Opens or closes a pane, over the work where it does not fit beside it. */
  toggle(pane: Pane): void {
    if (isDocked(this.panes, pane)) {
      this.#save(pane, false);
      return;
    }
    const trial = computeLayout(this.width, { ...prefs.layout, [OPEN[pane]]: true });
    if (isDocked(trial, pane)) this.#save(pane, true);
    else this.#overlay = this.#overlay === pane ? null : pane;
  }

  /** Makes sure a pane can be seen. */
  show(pane: Pane): void {
    if (pane === "agent" && this.home) this.closeOverlay();
    else if (!isDocked(this.panes, pane) && this.#overlay !== pane) this.toggle(pane);
  }

  resize(pane: Pane, next: number): void {
    prefs.setLayout(resizePane(prefs.layout, pane, next, this.width, this.panes));
  }

  /** Returns whether there was a pane over the work. */
  closeOverlay(): boolean {
    const was = this.overlay !== null;
    this.#overlay = null;
    return was;
  }

  #save(pane: Pane, open: boolean): void {
    prefs.setLayout({ ...prefs.layout, [OPEN[pane]]: open });
    this.#overlay = null;
  }
}
