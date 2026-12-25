import { afterEach, describe, expect, it } from "vitest";
import { prefs } from "../prefs.svelte";
import { gate, open } from "../testing/harness";

afterEach(() => {
  prefs.setProvider(null, null);
  prefs.setEffort(null);
});

describe("the model that answers", () => {
  it("is the one the program would choose, until a person chooses another", async () => {
    const { app } = await open("investigation");
    expect(app.providers.model?.id).toBe("standard");
    expect(app.providers.effort).toBeNull();
    prefs.setProvider("claude-code", "small");
    expect(app.providers.model?.name).toBe("Small");
    prefs.setProvider("claude-code", "gone");
    expect(app.providers.model?.id).toBe("large");
  });

  it("thinks as hard as the person chose, where it can", async () => {
    const { app } = await open("investigation");
    prefs.setEffort("high");
    expect(app.providers.effort).toBe("high");
    prefs.setProvider("codex", "fast");
    expect(app.providers.effort).toBeNull();
    prefs.setProvider("claude-code", "large");
    expect(app.providers.effort).toBe("high");
  });

  it("is sent along with a question", async () => {
    const { app, transport } = await open("investigation");
    const prompts = gate(transport, "sendPrompt");
    prefs.setProvider("claude-code", "large");
    prefs.setEffort("max");
    app.threads.composer.text = "Go on";
    await app.threads.composer.send();
    expect(prompts.seen).toMatchObject([
      { providerId: "claude-code", model: "large", effort: "max" },
    ]);
  });
});
