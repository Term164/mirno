// A model on this computer for the real Codex and the real Claude Code. It speaks the part of the
// Responses API and of the Messages API that they need, and takes the steps described in
// `scenarios.mjs`. A step with `input` calls a tool that takes a text, such as the script tool of
// Codex. No account and no network is used.

import { appendFileSync } from "node:fs";
import { createServer } from "node:http";
import { join } from "node:path";

/** The tools a request offers. Newer models get them as an item of the input, in a group. */
const offered = ({ tools = [], input }) => [
  ...tools.map((tool) => ({ tool })),
  ...input
    .filter((item) => item.type === "additional_tools")
    .flatMap((item) => item.tools)
    .flatMap((group) => (group.tools ?? [group]).map((tool) => ({ tool, namespace: group.name }))),
];

const stepsOf = (question) => JSON.parse(question.split("\n").at(-1));

const textOf = (item) => item.content.map((part) => part.text).join("");

/** What the model says next: everything up to its next call, as the items of one answer. */
function nextItems(asked) {
  const { input } = asked;
  const question = input.findLast((item) => item.role === "user");
  const steps = stepsOf(textOf(question));
  let done = input.filter((item) => item.type.endsWith("_call_output")).length;
  const items = [];
  for (const step of steps) {
    if (step.call && done > 0) {
      done -= 1;
      items.length = 0;
    } else if (step.call) {
      const id = `call_${input.length}`;
      if (step.input !== undefined) {
        const call = { type: "custom_tool_call", id, call_id: id, name: step.call };
        items.push({ ...call, input: step.input, namespace: "functions" });
        break;
      }
      const args = JSON.stringify(step.arguments);
      const namespace = offered(asked).find(({ tool }) => tool.name === step.call)?.namespace;
      const call = { type: "function_call", id, call_id: id, name: step.call, arguments: args };
      items.push(namespace ? { ...call, namespace } : call);
      break;
    } else {
      const content = [{ type: "output_text", text: step.say }];
      const id = `message_${input.length}_${items.length}`;
      items.push({ type: "message", id, role: "assistant", status: "completed", content });
    }
  }
  return items;
}

function events(items, id) {
  const usage = { input_tokens: 1, output_tokens: 1, total_tokens: 2 };
  const said = items.flatMap((item, output_index) => {
    const end = { type: "response.output_item.done", output_index, item };
    if (item.type !== "message") return [end];
    const place = { item_id: item.id, output_index, content_index: 0 };
    return [
      {
        type: "response.output_item.added",
        output_index,
        item: { ...item, status: "in_progress", content: [] },
      },
      { type: "response.output_text.delta", ...place, delta: textOf(item) },
      end,
    ];
  });
  return [
    { type: "response.created", response: { id } },
    ...said,
    { type: "response.completed", response: { id, usage } },
  ];
}

/** Answers each `POST` to `path` with events. `answer` gets what was asked and how often. */
async function serve(path, answer) {
  let answers = 0;
  const server = createServer(async (request, response) => {
    let body = "";
    for await (const part of request) body += part;
    if (
      request.method !== "POST" ||
      !new URL(request.url, "http://local").pathname.endsWith(path)
    ) {
      response.writeHead(404).end();
      return;
    }
    answers += 1;
    response.writeHead(200, { "content-type": "text/event-stream" });
    for (const event of answer(JSON.parse(body), answers)) {
      response.write(`event: ${event.type}\ndata: ${JSON.stringify(event)}\n\n`);
    }
    response.end();
  });
  await new Promise((done) => server.listen(0, "127.0.0.1", done));
  return {
    url: `http://127.0.0.1:${server.address().port}`,
    stop: () => {
      server.closeAllConnections();
      server.close();
    },
  };
}

const notesIn = (folder) => (name, value) =>
  appendFileSync(join(folder, name), `${JSON.stringify(value)}\n`);

/** Starts the model for Codex. It writes what it was sent into `folder`. */
export async function startModel(folder) {
  const note = notesIn(folder);
  const model = await serve("/responses", (asked, count) => {
    const last = asked.input.at(-1);
    note("requests.ndjson", asked);
    if (last.type.endsWith("_call_output")) {
      // The model is not told that a call was refused. It can only see that there is no data.
      const refused = !JSON.stringify(last.output).includes("UNTRUSTED DATA");
      note("heard.ndjson", { text: last.output, refused });
    } else {
      note("questions.ndjson", textOf(last));
      note("chosen.ndjson", { model: asked.model, effort: asked.reasoning?.effort ?? null });
      note(
        "tools.ndjson",
        offered(asked).map(({ tool }) => tool.name ?? tool.type),
      );
    }
    return events(nextItems(asked), `response_${count}`);
  });
  return { ...model, url: `${model.url}/v1` };
}

/** Starts the model for Claude Code. It writes what it was sent into `folder`. */
export function startMessagesModel(folder) {
  const note = notesIn(folder);
  return serve("/v1/messages", (asked, count) => {
    note("requests.ndjson", asked);
    const parts = asked.messages.map(({ role, content }) => ({
      role,
      content: typeof content === "string" ? [{ type: "text", text: content }] : content,
    }));
    const isAnswer = (part) => part.type === "tool_result";
    const done = parts.flatMap(({ content }) => content.filter(isAnswer)).length;
    const asking = parts.findLast(
      ({ role, content }) => role === "user" && !content.some(isAnswer),
    );
    // The program also asks for things of its own, such as a title. Those hold no steps.
    const question = asking.content.findLast(({ text }) =>
      text?.trimStart().startsWith("[{"),
    )?.text;
    const calls = question === undefined ? [] : stepsOf(question).filter((step) => step.call);
    const call = calls[done];
    const [content_block, delta] = call
      ? [
          { type: "tool_use", id: `toolu_${count}`, name: call.call, input: {} },
          { type: "input_json_delta", partial_json: JSON.stringify(call.arguments) },
        ]
      : [
          { type: "text", text: "" },
          { type: "text_delta", text: "Done." },
        ];
    const usage = { input_tokens: 1, output_tokens: 1 };
    const message = { id: `message_${count}`, type: "message", role: "assistant", content: [] };
    const stop = { stop_reason: call ? "tool_use" : "end_turn", stop_sequence: null };
    return [
      {
        type: "message_start",
        message: { ...message, model: asked.model, stop_reason: null, stop_sequence: null, usage },
      },
      { type: "content_block_start", index: 0, content_block },
      { type: "content_block_delta", index: 0, delta },
      { type: "content_block_stop", index: 0 },
      { type: "message_delta", delta: stop, usage },
      { type: "message_stop" },
    ];
  });
}
