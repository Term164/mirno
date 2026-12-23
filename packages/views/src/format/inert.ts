// Control characters and bidirectional overrides can hide or reorder text. Show them as escapes.
const UNSAFE = /[\u0000-\u0008\u000b-\u001f\u007f-\u009f\u200e\u200f\u202a-\u202e\u2066-\u2069]/gu;

/** Text from a database, safe to place in the page. Svelte escapes markup; this removes spoofing. */
export function inert(text: string): string {
  return text.replace(UNSAFE, (ch) => `\\u{${ch.codePointAt(0)?.toString(16) ?? "?"}}`);
}
