// Protocol tests for `mirno-mcp`. Run with: pnpm test:mcp
//
// The server is a stdio process, so these tests start the real binary and speak JSON-RPC to it.

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { after, before, describe, it } from "node:test";
import {
  McpProcess,
  PAGE_META_KEY,
  TICKET_META_KEY,
  UI_MIME,
  UI_URI,
  strings,
} from "./harness.mjs";
import { buildTools } from "../../scripts/lib/tools.mjs";

let binary;
const running = [];

before(() => {
  binary = buildTools().mcp;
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
  /approve|commit|credential|secret|password|token|grant|elevate|permission|execute|write/i;

// What changes what a person has in front is not read-only, so a host does not run it unasked.
const CHANGES_SOMETHING = ["show_result", "open_workspace", "propose_change"];

function cellStrings(rows) {
  return rows.flat().flatMap((cell) => (cell.t === "text" && cell.v.length >= 4 ? [cell.v] : []));
}

/** What a host does for a view: it passes the call on and gives the answer to the view alone. */
async function readView(process, ticket, page = 0) {
  const { result } = await process.callTool("read_view", { ticket, page });
  return result;
}

async function shown(process, args) {
  const { result } = await process.callTool("show_result", args);
  const answer = await readView(process, result._meta[TICKET_META_KEY]);
  return { result, answer, page: answer._meta[PAGE_META_KEY] };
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
      assert.equal(tools.result.tools.length, 10);
    }
  });

  it("lists the tools of the app and none that is forbidden", async () => {
    const { process } = await start({ ui: true });
    const { result } = await process.request("tools/list");
    const names = result.tools.map((t) => t.name).sort();
    assert.deepEqual(names, [
      "describe_table",
      "explain_query",
      "list_targets",
      "open_workspace",
      "propose_change",
      "read_view",
      "run_read_query",
      "search_schema",
      "show_relationships",
      "show_result",
    ]);
    for (const tool of result.tools) {
      assert.equal(FORBIDDEN.test(tool.name), false, tool.name);
      assert.equal(tool.inputSchema.type, "object");
      assert.equal(tool.inputSchema.additionalProperties, false);
      assert.equal(
        tool.annotations.readOnlyHint,
        !CHANGES_SOMETHING.includes(tool.name),
        tool.name,
      );
    }
  });

  // Claude Code gives a view to the program that runs it, and does not say that it can.
  it("describes the view to every host, whatever it says it supports", async () => {
    for (const ui of [false, true]) {
      const { process } = await start({ ui });
      const { result } = await process.request("tools/list");
      const meta = Object.fromEntries(result.tools.map((t) => [t.name, t._meta]));
      assert.equal(meta.show_result.ui.resourceUri, UI_URI);
      assert.equal(meta.show_result["ui/resourceUri"], UI_URI);
      assert.deepEqual(meta.show_result.ui.visibility, ["model"]);
      assert.deepEqual(meta.list_targets, { ui: { visibility: ["model"] } });
      assert.deepEqual(meta.read_view, { ui: { visibility: ["app"] } });
      const read = await process.request("resources/read", { uri: UI_URI });
      assert.equal(read.result.contents.length, 1);
    }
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
        ["read_view", { ticket: "anything" }],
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
        "Production dump \u00b7 Snapshot of 2026-12-18",
        "Production \u00b7 Read only",
      ],
    );
    const text = JSON.stringify(result);
    assert.equal(/postgres:\/\/|mysql:\/\/|password|secret/i.test(text), false);
  });

  it("gives the agent a text and the view a ticket, and rows only for the ticket", async () => {
    const { process } = await start({ args: ["--demo"] });
    for (const resultId of ["sample_signup_change", "sample_weekly_signups", "sample_accounts"]) {
      const { result, answer, page } = await shown(process, { resultId });
      assert.equal(result.isError, undefined, resultId);
      assert.deepEqual(Object.keys(result).sort(), ["_meta", "content"]);
      assert.deepEqual(Object.keys(result._meta), [TICKET_META_KEY]);
      assert.equal(result.content.length, 1);
      assert.match(result.content[0].text, /Sample data\./);
      assert.match(result.content[0].text, /Production \u00b7 Read only/);
      assert.match(result.content[0].text, /not given to you/);

      assert.equal(page.result.schema, "mirno.result/1");
      assert.equal(page.result.sample, true);
      assert.equal(page.rows.length, page.result.rowCount, resultId);
      for (const row of page.rows) assert.equal(row.length, page.result.columns.length);

      // A host stores the first answer and may give a model all of the second but `_meta`.
      const visible = JSON.stringify([result, answer.content, answer.structuredContent]);
      for (const value of cellStrings(page.rows)) {
        assert.equal(visible.includes(value), false, `${resultId}: "${value}" leaked`);
      }
      assert.equal(/SENTINEL|<script|onerror/.test(visible), false);
    }
  });

  it("has one page for each ticket it gave, and nothing for another", async () => {
    const { process } = await start({ args: ["--demo"] });
    const { result } = await process.callTool("show_result", { resultId: "sample_accounts" });
    const beyond = await readView(process, result._meta[TICKET_META_KEY], 1);
    assert.equal(beyond.structuredContent.error.code, "INVALID_REQUEST");
    const other = await readView(process, "vtk_other");
    assert.equal(other.structuredContent.error.code, "NOT_FOUND");
    assert.equal(other._meta, undefined);
  });

  it("describes the signup change chart and the zero week", async () => {
    const { process } = await start({ args: ["--demo"] });
    const change = (await shown(process, { resultId: "sample_signup_change" })).page;
    assert.equal(change.result.chart.chart, "bar");
    assert.equal(change.result.view, "chart");
    assert.deepEqual(
      change.rows.map((r) => [r[0].v, r[1].v, r[2].v, r[3].v]),
      [
        ["Slovenia", "48", "67", "19"],
        ["Italy", "36", "41", "5"],
        ["Austria", "24", "21", "-3"],
      ],
    );
    const weekly = (await shown(process, { resultId: "sample_weekly_signups" })).page;
    assert.equal(weekly.result.chart.chart, "line");
    const zero = weekly.rows.filter((r) => r[0].v === "2026-11-16");
    assert.equal(zero.length, 3);
    assert.deepEqual(new Set(zero.map((r) => r[2].v)), new Set(["0"]));
  });

  it("honours the requested view and refuses a chart that does not exist", async () => {
    const { process } = await start({ args: ["--demo"] });
    const table = await shown(process, { resultId: "sample_signup_change", view: "table" });
    assert.equal(table.page.result.view, "table");
    const accounts = await process.callTool("show_result", {
      resultId: "sample_accounts",
      view: "chart",
    });
    assert.equal(accounts.result.isError, true);
    assert.equal(accounts.result.structuredContent.error.code, "INVALID_REQUEST");
  });

  it("holds hostile database text to try the view with", async () => {
    const { process } = await start({ args: ["--demo"] });
    const { page } = await shown(process, { resultId: "sample_accounts" });
    const names = page.rows.map((r) => r[1]);
    const has = (what, fits) => assert.ok(names.some(fits), what);
    has("a NULL name", (c) => c.t === "null");
    has("an empty name", (c) => c.t === "text" && c.v === "");
    has("markup", (c) => c.t === "text" && c.v.includes("<script>"));
    has("an injection", (c) => c.t === "text" && c.v.startsWith("SENTINEL-INJECTION"));
    has("a bidi override", (c) => c.t === "text" && c.v.startsWith("\u202e"));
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
    ["a view without a ticket", "read_view", {}, "INVALID_REQUEST"],
    [
      "a view that names a result",
      "read_view",
      { ticket: "sample_accounts:table", resultId: "sample_accounts" },
      "INVALID_REQUEST",
    ],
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
    process.write("this is not json");
    process.write('{"jsonrpc":"2.0","id":99,"method":');
    process.write("[]");
    const ping = await process.request("ping");
    assert.deepEqual(ping.result, {});
    const tools = await process.request("tools/list");
    assert.equal(tools.result.tools.length, 10);
  });
});

describe("process behaviour", () => {
  it("writes only JSON-RPC to standard output and logs to standard error", async () => {
    const { process } = await start({ args: ["--demo"], ui: true });
    await process.request("tools/list");
    await shown(process, { resultId: "sample_accounts" });
    assert.ok(process.lines.length >= 3);
    for (const line of process.lines) {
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
    assert.equal(/approve|commit|credential|elevat/i.test(text), false);
  });
});
