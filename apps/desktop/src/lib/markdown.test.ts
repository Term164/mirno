import { describe, expect, it } from "vitest";
import { parseAgentText, parseInline } from "./markdown";

describe("agent text", () => {
  it("parses bold and inline code", () => {
    expect(parseInline("**Slovenia** gained `19` signups")).toEqual([
      { kind: "strong", text: "Slovenia" },
      { kind: "text", text: " gained " },
      { kind: "code", text: "19" },
      { kind: "text", text: " signups" },
    ]);
  });

  it("keeps code inside bold text as code", () => {
    expect(parseInline("a **full scan of `accounts` here**")).toEqual([
      { kind: "text", text: "a " },
      { kind: "strong", text: "full scan of " },
      { kind: "code", text: "accounts" },
      { kind: "strong", text: " here" },
    ]);
  });

  it("splits paragraphs and lists", () => {
    const blocks = parseAgentText("First line\ncontinues.\n\n- one\n- **two**\n\n1. a\n2. b");
    expect(blocks).toHaveLength(3);
    expect(blocks[0]).toEqual({
      kind: "paragraph",
      inlines: [{ kind: "text", text: "First line continues." }],
    });
    expect(blocks[1]).toMatchObject({ kind: "list", ordered: false });
    expect(blocks[2]).toMatchObject({ kind: "list", ordered: true });
  });

  it("keeps markup, links and HTML as plain text so nothing becomes an element", () => {
    const blocks = parseAgentText(
      "<img src=x onerror=alert(1)> [click](javascript:alert(1)) <script>x</script>",
    );
    const flat = JSON.stringify(blocks);
    expect(blocks).toHaveLength(1);
    expect(blocks[0]).toMatchObject({ kind: "paragraph" });
    expect(flat).toContain("<img src=x onerror=alert(1)>");
    expect(flat).not.toContain('"kind":"link"');
  });

  it("returns nothing for empty text and survives unclosed markers", () => {
    expect(parseAgentText("")).toEqual([]);
    expect(parseInline("a **b and `c")).toEqual([{ kind: "text", text: "a **b and `c" }]);
  });
});
