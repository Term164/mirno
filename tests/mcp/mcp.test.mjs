// Protocol tests for `mirno-mcp`. Run with: node --test tests/mcp
//
// The server is a stdio process, so these tests start the real binary and speak JSON-RPC to it.

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { after, before, describe, it } from "node:test";
import { McpProcess, UI_MIME, UI_URI, binaryPath, strings } from "./harness.mjs";

let binary;
const running = [];

before(() => {
  binary = binaryPath();
});

after(async () => {
  await Promise.all(running.map((p) => p.close()));
});

async function start({ args = [], ...init } = {}) {
  const process = new McpProcess(binary, args);
  running.push(process);
  const info = await process.initialize(init);
  return { process, info };
}

const FORBIDDEN =
  /approve|commit|credential|secret|password|token|grant|elevate|permission|execute|write|run_/i;

function cellStrings(rows) {
  return rows.flat().flatMap((cell) => (cell.t === "text" && cell.v.length >= 4 ? [cell.v] : []));
}

describe("handshake and listing", () => {
  it("answers initialize and offers tools and resources", async () => {
    const { info } = await start();
    assert.equal(info.serverInfo.name.length > 0, true);
    assert.ok(info.capabilities.tools);
    assert.ok(info.capabilities.resources);
    assert.equal(typeof info.protocolVersion, "string");
  });

  it("negotiates older protocol versions", async () => {
    for (const protocolVersion of ["2025-03-26", "2025-06-18", "2025-11-25"]) {
      const { process, info } = await start({ protocolVersion });
      assert.equal(info.protocolVersion, protocolVersion);
      const tools = await process.request("tools/list");
      assert.equal(tools.result.tools.length, 2);
    }
  });

  it("lists exactly the two tools and no forbidden ones", async () => {
    const { process } = await start({ ui: true });
    const { result } = await process.request("tools/list");
    const names = result.tools.map((t) => t.name).sort();
    assert.deepEqual(names, ["list_targets", "show_result"]);
    for (const tool of result.tools) {
      assert.equal(FORBIDDEN.test(tool.name), false, tool.name);
      assert.equal(tool.inputSchema.type, "object");
      assert.equal(tool.inputSchema.additionalProperties, false);
      assert.equal(tool.annotations.readOnlyHint, true);
    }
  });

  it("registers no UI metadata when the host does not offer MCP Apps", async () => {
    const { process } = await start({ ui: false });
    const { result } = await process.request("tools/list");
    for (const tool of result.tools) assert.equal(tool._meta, undefined, tool.name);
    const resources = await process.request("resources/list");
    assert.deepEqual(resources.result.resources, []);
    const read = await process.request("resources/read", { uri: UI_URI });
    assert.ok(read.error, "the view is not served to a host that cannot show it");
  });

  it("registers UI metadata when the host offers MCP Apps", async () => {
    const { process } = await start({ ui: true });
    const { result } = await process.request("tools/list");
    const show = result.tools.find((t) => t.name === "show_result");
    assert.equal(show._meta.ui.resourceUri, UI_URI);
    assert.deepEqual(show._meta.ui.visibility, ["model", "app"]);
    assert.equal(show._meta["ui/resourceUri"], UI_URI);
    const list = result.tools.find((t) => t.name === "list_targets");
    assert.equal(list._meta, undefined);
  });

  it("ignores an extension entry that does not list the HTML mime type", async () => {
    const { process } = await start({
      extensions: { "io.modelcontextprotocol/ui": { mimeTypes: ["text/plain"] } },
    });
    const { result } = await process.request("tools/list");
    for (const tool of result.tools) assert.equal(tool._meta, undefined);
  });

  it("serves the view with a strict, empty CSP", async () => {
    const { process } = await start({ ui: true });
    const listed = await process.request("resources/list");
    assert.equal(listed.result.resources.length, 1);
    assert.equal(listed.result.resources[0].uri, UI_URI);
    assert.equal(listed.result.resources[0].mimeType, UI_MIME);

    const read = await process.request("resources/read", { uri: UI_URI });
    const [content] = read.result.contents;
    assert.equal(content.uri, UI_URI);
    assert.equal(content.mimeType, UI_MIME);
    const csp = content._meta.ui.csp;
    for (const key of ["connectDomains", "resourceDomains", "frameDomains", "baseUriDomains"]) {
      assert.deepEqual(csp[key], [], key);
    }
    assert.equal(content._meta.ui.domain, undefined);
    assert.equal(content._meta.ui.permissions, undefined);

    const html = content.text;
    assert.match(html, /^<!doctype html>/i);
    assert.equal(/<script[^>]+src=/i.test(html), false, "no external script");
    assert.equal(/<link[^>]+href=/i.test(html), false, "no external stylesheet");
    assert.equal(/\b(?:src|href)=["']https?:/i.test(html), false);
    assert.equal(/\beval\s*\(|new Function\s*\(/.test(html), false);
    assert.equal(/@import/.test(html), false);
  });

  it("refuses to read any other resource", async () => {
    const { process } = await start({ ui: true });
    for (const uri of ["ui://mirno/other.html", "file:///etc/passwd", "https://example.com/"]) {
      const read = await process.request("resources/read", { uri });
      assert.ok(read.error, uri);
    }
  });
});

describe("without the desktop app", () => {
  it("answers every tool with APP_NOT_RUNNING", async () => {
    for (const ui of [false, true]) {
      const { process } = await start({ ui });
      for (const [name, args] of [
        ["list_targets", {}],
        ["show_result", { resultId: "anything" }],
      ]) {
        const { result } = await process.callTool(name, args);
        assert.equal(result.isError, true, name);
        assert.equal(result.structuredContent.error.code, "APP_NOT_RUNNING");
        assert.match(result.content[0].text, /Open Mirno/);
        assert.equal(result._meta, undefined);
      }
    }
  });

  it("still reports malformed input as a request problem", async () => {
    const { process } = await start();
    const { result } = await process.callTool("show_result", {});
    assert.equal(result.structuredContent.error.code, "INVALID_REQUEST");
  });
});

describe("demo mode", () => {
  it("lists four labelled sample targets", async () => {
    const { process } = await start({ args: ["--demo"] });
    const { result } = await process.callTool("list_targets", {});
    assert.equal(result.isError, undefined);
    assert.match(result.content[0].text, /^Sample data\./);
    const { targets, sample } = result.structuredContent;
    assert.equal(sample, true);
    assert.deepEqual(
      targets.map((t) => t.label),
      [
        "Local \u00b7 Review changes",
        "Sandbox \u00b7 Review changes",
        "Production dump \u00b7 18 Dec snapshot",
        "Production \u00b7 Read only",
      ],
    );
    const text = JSON.stringify(result);
    assert.equal(/postgres:\/\/|mysql:\/\/|password|secret/i.test(text), false);
  });

  it("gives a host without UI support text only, with no rows", async () => {
    const { process } = await start({ args: ["--demo"], ui: false });
    for (const resultId of ["sample_signup_change", "sample_weekly_signups", "sample_accounts"]) {
      const { result } = await process.callTool("show_result", { resultId });
      assert.equal(result.isError, undefined, resultId);
      assert.equal(result.structuredContent, undefined, resultId);
      assert.equal(result._meta, undefined, resultId);
      assert.equal(result.content.length, 1);
      assert.match(result.content[0].text, /Sample data\./);
      assert.match(result.content[0].text, /Open Mirno/);
      assert.match(result.content[0].text, /Production \u00b7 Read only/);
    }
  });

  it("puts rows in _meta and keeps every value out of model-visible content", async () => {
    const { process } = await start({ args: ["--demo"], ui: true });
    for (const resultId of ["sample_signup_change", "sample_weekly_signups", "sample_accounts"]) {
      const { result } = await process.callTool("show_result", { resultId });
      const envelope = result.structuredContent;
      assert.equal(envelope.schema, "mirno.result/1");
      assert.equal(envelope.sample, true);
      assert.equal(envelope.target.environment, "production");
      assert.equal(envelope.target.permission, "readOnly");
      const rows = result._meta["mirno/rows"];
      assert.ok(Array.isArray(rows) && rows.length === envelope.rowCount, resultId);
      for (const row of rows) assert.equal(row.length, envelope.columns.length);

      const visible = JSON.stringify([result.content, envelope]);
      for (const value of cellStrings(rows)) {
        assert.equal(visible.includes(value), false, `${resultId}: "${value}" leaked`);
      }
      assert.equal(result.content.length, 1);
      assert.equal(result.content[0].type, "text");
      assert.equal(/SENTINEL|<script|onerror/.test(visible), false);
      assert.equal("rows" in envelope, false);
      assert.match(result.content[0].text, /not shared with you/);
    }
  });

  it("describes the signup change chart and the zero week", async () => {
    const { process } = await start({ args: ["--demo"], ui: true });
    const change = (await process.callTool("show_result", { resultId: "sample_signup_change" }))
      .result;
    assert.equal(change.structuredContent.chart.chart, "bar");
    assert.equal(change.structuredContent.view, "chart");
    const rows = change._meta["mirno/rows"];
    assert.deepEqual(
      rows.map((r) => [r[0].v, r[1].v, r[2].v, r[3].v]),
      [
        ["Slovenia", "48", "67", "19"],
        ["Italy", "36", "41", "5"],
        ["Austria", "24", "21", "-3"],
      ],
    );
    const weekly = (await process.callTool("show_result", { resultId: "sample_weekly_signups" }))
      .result;
    assert.equal(weekly.structuredContent.chart.chart, "line");
    const zero = weekly._meta["mirno/rows"].filter((r) => r[0].v === "2026-11-16");
    assert.equal(zero.length, 3);
    assert.deepEqual(new Set(zero.map((r) => r[2].v)), new Set(["0"]));
  });

  it("honours the requested view and refuses a chart that does not exist", async () => {
    const { process } = await start({ args: ["--demo"], ui: true });
    const table = await process.callTool("show_result", {
      resultId: "sample_signup_change",
      view: "table",
    });
    assert.equal(table.result.structuredContent.view, "table");
    const accounts = await process.callTool("show_result", {
      resultId: "sample_accounts",
      view: "chart",
    });
    assert.equal(accounts.result.isError, true);
    assert.equal(accounts.result.structuredContent.error.code, "INVALID_REQUEST");
  });

  it("keeps hostile database text in rows only", async () => {
    const { process } = await start({ args: ["--demo"], ui: true });
    const { result } = await process.callTool("show_result", { resultId: "sample_accounts" });
    const names = result._meta["mirno/rows"].map((r) => r[1]);
    assert.ok(
      names.some((c) => c.t === "null"),
      "a NULL name",
    );
    assert.ok(
      names.some((c) => c.t === "text" && c.v === ""),
      "an empty name",
    );
    assert.ok(
      names.some((c) => c.t === "text" && c.v.includes("<script>")),
      "markup",
    );
    assert.ok(
      names.some((c) => c.t === "text" && c.v.startsWith("SENTINEL-INJECTION")),
      "an injection",
    );
    assert.ok(
      names.some((c) => c.t === "text" && c.v.startsWith("\u202e")),
      "a bidi override",
    );
  });

  it("restricts handles to the sample set", async () => {
    const { process } = await start({ args: ["--demo"] });
    const { result } = await process.request("tools/list");
    const show = result.tools.find((t) => t.name === "show_result");
    assert.deepEqual(show.inputSchema.properties.resultId.enum, [
      "sample_signup_change",
      "sample_weekly_signups",
      "sample_accounts",
    ]);
  });
});

describe("malformed input", () => {
  const cases = [
    ["a missing resultId", "show_result", {}, "INVALID_REQUEST"],
    ["a resultId of the wrong type", "show_result", { resultId: 5 }, "INVALID_REQUEST"],
    [
      "an unknown property",
      "show_result",
      { resultId: "sample_accounts", sql: "DROP TABLE x" },
      "INVALID_REQUEST",
    ],
    [
      "an unknown view",
      "show_result",
      { resultId: "sample_accounts", view: "explain" },
      "INVALID_REQUEST",
    ],
    ["arguments that are not an object", "show_result", [], "INVALID_REQUEST"],
    ["an unknown handle", "show_result", { resultId: "res_0123" }, "NOT_FOUND"],
    [
      "arguments on list_targets",
      "list_targets",
      { connectionId: "con_lumen_production" },
      "INVALID_REQUEST",
    ],
  ];
  for (const [label, name, args, code] of cases) {
    it(`reports ${label}`, async () => {
      const { process } = await start({ args: ["--demo"], ui: true });
      const response = await process.request("tools/call", { name, arguments: args });
      if (response.error) {
        // A protocol-level rejection is also acceptable for arguments that are not an object.
        assert.equal(response.error.code, -32602);
        return;
      }
      assert.equal(response.result.isError, true);
      assert.equal(response.result.structuredContent.error.code, code);
      assert.equal(response.result._meta, undefined);
    });
  }

  it("rejects an unknown tool at the protocol level", async () => {
    const { process } = await start({ args: ["--demo"] });
    for (const name of [
      "approve_change",
      "commit",
      "get_credentials",
      "grant_access",
      "run_read_query",
    ]) {
      const response = await process.callTool(name, {});
      assert.ok(response.error, name);
      assert.equal(response.result, undefined, name);
    }
  });

  it("rejects an unknown method", async () => {
    const { process } = await start();
    const response = await process.request("tools/approve", {});
    assert.equal(response.error.code, -32601);
  });

  it("survives garbage on the wire", async () => {
    const { process } = await start();
    process.sendRaw("this is not json");
    process.sendRaw('{"jsonrpc":"2.0","id":99,"method":');
    process.sendRaw("[]");
    const ping = await process.request("ping");
    assert.deepEqual(ping.result, {});
    const tools = await process.request("tools/list");
    assert.equal(tools.result.tools.length, 2);
  });
});

describe("process behaviour", () => {
  it("writes only JSON-RPC to standard output and logs to standard error", async () => {
    const { process } = await start({ args: ["--demo"], ui: true });
    await process.request("tools/list");
    await process.callTool("show_result", { resultId: "sample_accounts" });
    assert.ok(process.stdoutLines.length >= 3);
    for (const line of process.stdoutLines) {
      const message = JSON.parse(line);
      assert.equal(message.jsonrpc, "2.0");
    }
    assert.match(process.stderr, /mirno-mcp starting/);
    assert.equal(
      /SENTINEL|Slovenia|display_name/.test(process.stderr),
      false,
      "no row values in logs",
    );
  });

  it("exits cleanly when the host closes standard input", async () => {
    const { process } = await start();
    const exit = await process.close();
    assert.equal(exit.code, 0);
  });

  it("prints help and version, and refuses unknown flags", () => {
    const help = execFileSync(binary, ["--help"], { encoding: "utf8" });
    assert.match(help, /--demo/);
    assert.match(
      execFileSync(binary, ["--version"], { encoding: "utf8" }),
      /^mirno-mcp \d+\.\d+\.\d+/,
    );
    assert.throws(
      () => execFileSync(binary, ["--approve"], { stdio: "pipe" }),
      (error) => {
        assert.equal(error.status, 2);
        assert.equal(error.stdout.toString(), "");
        assert.match(error.stderr.toString(), /Unknown argument/);
        return true;
      },
    );
  });

  it("offers no strings that name a privileged action", async () => {
    const { process } = await start({ args: ["--demo"], ui: true });
    const { result } = await process.request("tools/list");
    const text = strings(result).join("\n");
    assert.equal(
      /approve|commit|credential|elevat/i.test(text.replace(/not shared with you/g, "")),
      false,
    );
  });
});
