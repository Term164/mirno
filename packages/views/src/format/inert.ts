// Control characters and bidirectional overrides can hide or reorder text. Show them as escapes.
const UNSAFE =
  /[\u0000-\u0008\u000b-\u001f\u007f-\u009f\u061c\u200b\u200e\u200f\u2028-\u202e\u2060-\u2069\ufeff\ufff9-\ufffb\u{e0000}-\u{e007f}]/gu;
// These belong into ordinary text of some languages and into emoji, but can hide a difference.
const HIDDEN = /\p{Default_Ignorable_Code_Point}|(?![ \n\t])\s/gu;

const escape = (ch: string) => `\\u{${ch.codePointAt(0)?.toString(16) ?? "?"}}`;

/** Text from a database, safe to place in the page. Svelte escapes markup; this removes spoofing. */
export function inert(text: string): string {
  return text.replace(UNSAFE, escape);
}

/** Like {@link inert}, for values that a person compares before they decide. */
export function exact(text: string): string {
  return inert(text).replace(HIDDEN, escape);
}
