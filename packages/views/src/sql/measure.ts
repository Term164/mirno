import { Compartment, type Extension } from "@codemirror/state";
import { EditorView, ViewPlugin } from "@codemirror/view";

const measured = new Compartment();
const again = EditorView.theme({});

/**
 * Another font or size moves every letter and line, but the editor keeps the line numbers, the
 * cursor and the selection where they were. It has no event for this, so a hidden letter in the
 * same font tells it. The editor measures its lines when its theme changes, so an empty theme goes
 * in or out, and setting the selection draws the cursor again.
 */
const letter = ViewPlugin.define((view) => {
  const probe = view.dom.appendChild(view.dom.ownerDocument.createElement("span"));
  probe.className = "cm-letter";
  probe.textContent = "0";
  probe.setAttribute("aria-hidden", "true");
  let size = "";
  const observer = new ResizeObserver(() => {
    const { width, height } = probe.getBoundingClientRect();
    const now = `${width} ${height}`;
    // Hidden with its tab, it has no size. The one it had is what the lines were measured with.
    if (width === 0 || now === size) return;
    const first = size === "";
    size = now;
    if (first) return;
    const { state } = view;
    view.dispatch({
      effects: measured.reconfigure(measured.get(state) === again ? [] : again),
      selection: state.selection,
    });
  });
  observer.observe(probe);
  return {
    destroy() {
      observer.disconnect();
      probe.remove();
    },
  };
});

export const measuresLetters: Extension = [
  measured.of([]),
  letter,
  EditorView.theme({
    ".cm-letter": {
      position: "absolute",
      visibility: "hidden",
      pointerEvents: "none",
      lineHeight: "var(--mirno-leading-code)",
    },
  }),
];
