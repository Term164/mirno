import type { Classification, StatementSpan } from "@mirno/contracts";

function utf8Length(text: string): number {
  return new TextEncoder().encode(text).length;
}

/** Splits SQL on semicolons outside strings and comments. Offsets are UTF-8 bytes, like the service. */
export function analyze(sql: string): StatementSpan[] {
  const spans: StatementSpan[] = [];
  let start = -1;
  let quote: string | null = null;
  let params = 0;
  let maxDollar = 0;
  const flush = (end: number) => {
    if (start < 0) return;
    const text = sql.slice(start, end);
    const word = /^[A-Za-z]+/.exec(text.trim())?.[0]?.toLowerCase() ?? "";
    let classification: Classification;
    if (["select", "with", "explain", "values"].includes(word)) {
      classification = { kind: "read", parameters: Math.max(params, maxDollar) };
    } else if (word === "") {
      classification = {
        kind: "rejected",
        error: { code: "SQL_NOT_UNDERSTOOD", message: "Mirno could not read this statement." },
      };
    } else {
      classification = { kind: "write", action: word };
    }
    spans.push({
      start: utf8Length(sql.slice(0, start)),
      end: utf8Length(sql.slice(0, end)),
      classification,
    });
    start = -1;
    params = 0;
    maxDollar = 0;
  };
  for (let k = 0; k < sql.length; k += 1) {
    const ch = sql[k] as string;
    if (quote) {
      if (quote === "--" && ch === "\n") quote = null;
      else if (quote === "/*" && ch === "*" && sql[k + 1] === "/") ((quote = null), (k += 1));
      else if (quote === ch) quote = null;
      continue;
    }
    if (ch === "-" && sql[k + 1] === "-") {
      quote = "--";
      continue;
    }
    if (ch === "/" && sql[k + 1] === "*") {
      quote = "/*";
      continue;
    }
    if (ch === "'" || ch === '"') {
      if (start < 0) start = k;
      quote = ch;
      continue;
    }
    if (ch === ";") {
      flush(k);
      continue;
    }
    if (/\s/.test(ch)) continue;
    if (start < 0) start = k;
    if (ch === "?") {
      const number = /^\d+/.exec(sql.slice(k + 1))?.[0];
      params = number ? Math.max(params, Number(number)) : params + 1;
    }
    if (ch === "$") {
      const digits = /^\d+/.exec(sql.slice(k + 1))?.[0];
      if (digits) maxDollar = Math.max(maxDollar, Number(digits));
    }
  }
  flush(sql.length);
  return spans;
}
