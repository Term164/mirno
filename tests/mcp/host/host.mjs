// A stand-in for a program that shows the view of a tool call. It has the rules of T3 Code for the
// calls a view makes: the tool has to be one for views, the person is asked unless the tool only
// reads, and the call goes over the connection of the agent, as long as that runs.

import { pathToFileURL, fileURLToPath } from "node:url";

const hostPage = pathToFileURL(fileURLToPath(new URL("./host.html", import.meta.url))).href;

/**
 * Opens the host page with one view in it. `server` is the `McpProcess` the result came from.
 * `asked` lists the tools the person was asked about. They always say yes.
 */
export async function openView(browser, options) {
  const { server, html, problems, width, theme, result, input, cancel = false } = options;
  const { passesCalls = true, stopped = false } = options;
  const context = await browser.newContext({
    viewport: { width, height: 900 },
    colorScheme: theme,
    reducedMotion: "reduce",
  });
  const page = await context.newPage();
  page.on("console", (message) => {
    if (message.type() === "error" || message.type() === "warning")
      problems.push(`${message.type()}: ${message.text()}`);
  });
  page.on("pageerror", (error) => problems.push(`pageerror: ${error.message}`));

  const { tools } = (await server.request("tools/list")).result;
  const asked = [];
  await page.exposeFunction("passCall", async (name, args) => {
    if (stopped) throw new Error("The agent session has stopped.");
    const tool = tools.find((one) => one.name === name);
    const visibility = tool?._meta?.ui?.visibility ?? ["model", "app"];
    if (!tool || !visibility.includes("app")) throw new Error(`A view cannot call ${name}.`);
    if (!tool.annotations?.readOnlyHint) asked.push(name);
    const answer = await server.callTool(name, args);
    if (answer.error) throw new Error(answer.error.message);
    return answer.result;
  });
  await page.addInitScript(
    (config) => {
      window.__HOST__ = config;
    },
    { html, result, input, theme, locale: "en-GB", cancel, passesCalls },
  );
  await page.goto(hostPage);
  return { context, page, frame: page.frameLocator("#frame"), asked };
}
