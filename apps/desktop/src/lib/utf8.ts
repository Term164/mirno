/** UTF-8 length of one code point. Lone surrogates encode as U+FFFD, three bytes, like TextEncoder. */
function bytesOf(codePoint: number): number {
  if (codePoint < 0x80) return 1;
  if (codePoint < 0x800) return 2;
  if (codePoint >= 0xd800 && codePoint <= 0xdfff) return 3;
  if (codePoint < 0x10000) return 3;
  return 4;
}

export function utf8Length(text: string): number {
  let total = 0;
  for (const char of text) total += bytesOf(char.codePointAt(0) ?? 0);
  return total;
}

/**
 * Converts a UTF-8 byte offset, as the service reports it, to a UTF-16 index, as editors use.
 * An offset inside a character resolves to the start of that character. Offsets past the end
 * resolve to the end of the text.
 */
export function byteOffsetToIndex(text: string, byteOffset: number): number {
  if (byteOffset <= 0) return 0;
  let bytes = 0;
  let index = 0;
  for (const char of text) {
    const size = bytesOf(char.codePointAt(0) ?? 0);
    if (bytes + size > byteOffset) return index;
    bytes += size;
    index += char.length;
  }
  return text.length;
}

/** Converts a UTF-16 index to the UTF-8 byte offset the service expects. */
export function indexToByteOffset(text: string, index: number): number {
  return utf8Length(text.slice(0, Math.max(0, Math.min(index, text.length))));
}
