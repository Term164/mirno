import { defaults } from "@mirno/contracts";
import { insideTauri } from "./transport/shared";

/** What a page tells the host when the person asks to close its window. */
type Decision = "close" | "stay";

export interface WindowCloseOptions {
  /**
   * Called when the person asks to close this window: the title bar, the keyboard, or Quit.
   * Resolve `true` to let the window close. Resolve `false` to keep it open, for example because
   * the page now shows a question; the page closes the window later with [`closeThisWindow`].
   * Answer promptly. If this does not settle in time, the host closes the window anyway, so a
   * page that hangs can always be closed. A call that throws counts as no answer.
   */
  beforeClose: () => Promise<boolean>;
  /**
   * Used by the browser build only. `beforeunload` cannot wait for an answer, so it asks this
   * instead, and shows the browser's own prompt when it says there is unsaved input. Without it,
   * `beforeunload` starts `beforeClose` as a last chance to save, and so does `pagehide`.
   */
  unsaved?: () => boolean;
}

/**
 * Lets the host ask this page before its window closes. In the desktop app the host holds the
 * close, asks through a channel and waits for the answer. In a browser the page leaves through
 * `beforeunload` and `pagehide`, which cannot wait, so the page gets one more chance to save.
 * Returns a function that stops listening.
 */
export function watchWindowClose(options: WindowCloseOptions): () => void {
  return insideTauri() ? watchInHost(options) : watchInBrowser(options);
}

/**
 * Closes this window now, without asking. Only the host can end a window, so on the desktop this
 * is a request to the host for the window that makes it. In a browser it calls `window.close()`,
 * which the browser may refuse for a tab the page did not open.
 */
export async function closeThisWindow(): Promise<void> {
  if (insideTauri()) {
    await answer("close");
    return;
  }
  window.close();
}

/**
 * Closes this window and, when it is still there a moment later, calls `stayed`. A window the host
 * or the browser did not close stays: the page says so instead of doing nothing.
 */
export function closeThisWindowOrSay(stayed: () => void): void {
  void closeThisWindow().catch(() => undefined);
  setTimeout(() => {
    if (document.visibilityState !== "hidden") stayed();
  }, defaults.setupWindow.closeHintDelayMs);
}

async function answer(decision: Decision): Promise<void> {
  const { invoke } = await import("@tauri-apps/api/core");
  await invoke("answer_close", { decision });
}

function watchInHost(options: WindowCloseOptions): () => void {
  let stopped = false;
  void (async () => {
    const { Channel, invoke } = await import("@tauri-apps/api/core");
    const channel = new Channel<unknown>();
    channel.onmessage = () => {
      void (async () => {
        let mayClose: boolean;
        try {
          mayClose = await options.beforeClose();
        } catch {
          // No answer. The host closes the window when its time runs out.
          return;
        }
        if (!stopped) await answer(mayClose ? "close" : "stay").catch(() => undefined);
      })();
    };
    if (!stopped) await invoke("watch_close", { channel }).catch(() => undefined);
  })();
  return () => {
    stopped = true;
  };
}

function watchInBrowser(options: WindowCloseOptions): () => void {
  let flushed = false;
  const flush = () => {
    if (flushed) return;
    flushed = true;
    void options.beforeClose().catch(() => undefined);
  };
  const beforeUnload = (event: BeforeUnloadEvent) => {
    if (options.unsaved) {
      if (options.unsaved()) event.preventDefault();
    } else {
      flush();
    }
  };
  const pageHide = () => {
    if (!options.unsaved) flush();
  };
  window.addEventListener("beforeunload", beforeUnload);
  window.addEventListener("pagehide", pageHide);
  return () => {
    window.removeEventListener("beforeunload", beforeUnload);
    window.removeEventListener("pagehide", pageHide);
  };
}
