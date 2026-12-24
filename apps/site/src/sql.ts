export interface SqlPart {
  text: string;
  kind: "keyword" | "string" | "number" | "plain";
}

const PARTS =
  /('[^']*')|\b(WITH|AS|SELECT|CASE|WHEN|THEN|END|FROM|CROSS|JOIN|WHERE|AND|IS|NULL|GROUP|ORDER|BY|DESC)\b|\b(\d+)\b/g;

/** Splits the statement of the sample into what has a colour. It knows only the words used there. */
export function sqlParts(sql: string): SqlPart[] {
  const parts: SqlPart[] = [];
  let end = 0;
  for (const match of sql.matchAll(PARTS)) {
    if (match.index > end) parts.push({ text: sql.slice(end, match.index), kind: "plain" });
    parts.push({ text: match[0], kind: match[1] ? "string" : match[2] ? "keyword" : "number" });
    end = match.index + match[0].length;
  }
  parts.push({ text: sql.slice(end), kind: "plain" });
  return parts;
}
