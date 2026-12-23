import { describe, expect, it } from "vitest";
import { render } from "vitest-browser-svelte";
import AgentText from "./AgentText.svelte";

describe("AgentText", () => {
  it("keeps the spaces around bold and code in paragraphs and lists", async () => {
    const screen = await render(AgentText, {
      text: "Run **this** on `orders` now.\n\n- first **one** here\n- second `two` there\n\n1. step `a` done",
    });
    const root = screen.container.querySelector(".text") as HTMLElement;
    expect(root.querySelector("p")?.textContent?.replace(/\s+/g, " ").trim()).toBe(
      "Run this on orders now.",
    );
    expect(
      [...root.querySelectorAll("ul li")].map((li) => li.textContent?.replace(/\s+/g, " ").trim()),
    ).toEqual(["first one here", "second two there"]);
    expect(root.querySelector("ol li")?.textContent?.replace(/\s+/g, " ").trim()).toBe(
      "step a done",
    );
  });
});
