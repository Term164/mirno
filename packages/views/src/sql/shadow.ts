/**
 * CodeMirror styles itself by adding a style element to the document, which a strict
 * Content Security Policy (style-src 'self') blocks. Inside a shadow root it uses constructable
 * style sheets instead, which the policy allows, so every editor lives in one.
 * Custom properties inherit into the shadow root, so the design tokens still apply.
 */
export interface EditorHost {
  root: ShadowRoot;
  parent: HTMLElement;
}

export function attachEditorHost(host: HTMLElement): EditorHost {
  const root = host.shadowRoot ?? host.attachShadow({ mode: "open" });
  const parent = root.ownerDocument.createElement("div");
  parent.style.height = "100%";
  parent.style.minHeight = "0";
  root.replaceChildren(parent);
  return { root, parent };
}
