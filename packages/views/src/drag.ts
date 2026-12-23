export interface PointerTrack {
  onMove: (event: PointerEvent) => void;
  onEnd?: () => void;
  /**
   * "handle" keeps the pointer on the element that was pressed, which is right for a handle.
   * "window" follows it anywhere, for a drag that starts in a cell and ends elsewhere.
   */
  scope?: "handle" | "window";
}

/**
 * Follows the pointer from a press until it is released or cancelled, then removes every listener.
 * Returns a function that ends the drag early, for a component that goes away mid-drag.
 */
export function trackPointer(event: PointerEvent, track: PointerTrack): () => void {
  const handle = event.currentTarget as HTMLElement;
  const scope: HTMLElement | Window = track.scope === "window" ? window : handle;
  if (scope === handle) handle.setPointerCapture(event.pointerId);

  let ended = false;
  const stop = (): void => {
    if (ended) return;
    ended = true;
    scope.removeEventListener("pointermove", track.onMove as EventListener);
    scope.removeEventListener("pointerup", stop);
    scope.removeEventListener("pointercancel", stop);
    track.onEnd?.();
  };
  scope.addEventListener("pointermove", track.onMove as EventListener);
  scope.addEventListener("pointerup", stop);
  scope.addEventListener("pointercancel", stop);
  return stop;
}
