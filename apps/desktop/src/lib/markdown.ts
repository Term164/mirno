/**
 * The small, safe subset of formatting agent text may use: paragraphs, bold, inline code and lists.
 * The result is a tree of plain values that components render as elements, so no markup from the
 * agent ever reaches the document.
 */
export type Inline = { kind: "text" | "strong" | "code"; text: string };
export type Block =
  { kind: "paragraph"; inlines: Inline[] } | { kind: "list"; ordered: boolean; items: Inline[][] };

/** Code inside bold text stays code. */
const strong = (inline: Inline): Inline =>
  inline.kind === "text" ? { ...inline, kind: "strong" } : inline;

export function parseInline(source: string): Inline[] {
  const out: Inline[] = [];
  let rest = source;
  const pattern = /`([^`\n]+)`|\*\*([^*\n]+)\*\*/;
  while (rest.length > 0) {
    const match = pattern.exec(rest);
    if (!match) {
      out.push({ kind: "text", text: rest });
      break;
    }
    if (match.index > 0) out.push({ kind: "text", text: rest.slice(0, match.index) });
    if (match[1] !== undefined) out.push({ kind: "code", text: match[1] });
    else if (match[2] !== undefined) out.push(...parseInline(match[2]).map(strong));
    rest = rest.slice(match.index + match[0].length);
  }
  return out;
}

const BULLET = /^\s*[-*]\s+(.*)$/;
const NUMBERED = /^\s*\d+[.)]\s+(.*)$/;

export function parseAgentText(text: string): Block[] {
  const blocks: Block[] = [];
  const lines = text.replace(/\r\n?/g, "\n").split("\n");
  let paragraph: string[] = [];
  let list: { ordered: boolean; items: string[] } | null = null;

  const closeParagraph = () => {
    if (paragraph.length > 0)
      blocks.push({ kind: "paragraph", inlines: parseInline(paragraph.join(" ")) });
    paragraph = [];
  };
  const closeList = () => {
    if (list)
      blocks.push({ kind: "list", ordered: list.ordered, items: list.items.map(parseInline) });
    list = null;
  };

  for (const line of lines) {
    const bullet = BULLET.exec(line);
    const numbered = NUMBERED.exec(line);
    if (line.trim() === "") {
      closeParagraph();
      closeList();
    } else if (bullet || numbered) {
      closeParagraph();
      const ordered = numbered !== null && bullet === null;
      if (list && list.ordered !== ordered) closeList();
      list ??= { ordered, items: [] };
      list.items.push((bullet ?? numbered)?.[1] ?? "");
    } else {
      closeList();
      paragraph.push(line.trim());
    }
  }
  closeParagraph();
  closeList();
  return blocks;
}
