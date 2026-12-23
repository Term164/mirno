// A model on this computer for the real Codex. It speaks the part of the Responses API that Codex
// needs and takes the steps described in `scenarios.mjs`. No account and no network is used.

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

const textOf = (item) => item.content.map((part) => part.text).join("");

/** What the model says next: everything up to its next call, as the items of one answer. */
function nextItems(asked) {
  const { input } = asked;
  const question = input.findLast((item) => item.role === "user");
  const steps = JSON.parse(textOf(question).split("\n").at(-1));
  let done = input.filter((item) => item.type === "function_call_output").length;
  const items = [];
  for (const step of steps) {
    if (step.call && done > 0) {
      done -= 1;
      items.length = 0;
    } else if (step.call) {
      const id = `call_${input.length}`;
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

/** Starts the model. It writes what it was sent into `folder`. */
export async function startModel(folder) {
  const note = (name, value) => appendFileSync(join(folder, name), `${JSON.stringify(value)}\n`);
  let answers = 0;
  const server = createServer(async (request, response) => {
    let body = "";
    for await (const part of request) body += part;
    if (request.method !== "POST" || !request.url.endsWith("/responses")) {
      response.writeHead(404).end();
      return;
    }
    const asked = JSON.parse(body);
    const last = asked.input.at(-1);
    note("requests.ndjson", asked);
    if (last.type === "function_call_output") {
      // The model is not told that a call was refused. It can only see that there is no data.
      note("heard.ndjson", { text: last.output, refused: !last.output.includes("UNTRUSTED DATA") });
    } else {
      note("questions.ndjson", textOf(last));
      note(
        "tools.ndjson",
        offered(asked).map(({ tool }) => tool.name ?? tool.type),
      );
    }
    answers += 1;
    response.writeHead(200, { "content-type": "text/event-stream" });
    for (const event of events(nextItems(asked), `response_${answers}`)) {
      response.write(`event: ${event.type}\ndata: ${JSON.stringify(event)}\n\n`);
    }
    response.end();
  });
  await new Promise((done) => server.listen(0, "127.0.0.1", done));
  return {
    url: `http://127.0.0.1:${server.address().port}/v1`,
    stop: () => {
      server.closeAllConnections();
      server.close();
    },
  };
}
