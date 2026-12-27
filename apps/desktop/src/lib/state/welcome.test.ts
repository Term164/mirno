import { defaults, type Connection, type Project } from "@mirno/contracts";
import { beforeEach, describe, expect, it } from "vitest";
import { prefs } from "../prefs.svelte";
import { gate, lost, open } from "../testing/harness";

const project: Project = {
  id: "prj_own",
  name: "Billing",
  defaultConnectionId: null,
  sampleData: false,
};

const own = (from: Connection): Connection => ({
  ...from,
  id: "con_own",
  projectId: project.id,
  name: "Billing",
});

/** A connection as the service describes one. */
async function someConnection(): Promise<Connection> {
  const { app } = await open("fresh");
  return app.projectConnections.find((c) => c.environment === "local")!;
}

beforeEach(() => prefs.setWelcomed(false));

describe("the welcome", () => {
  it("opens when there is no connection yet, and only until it was seen", async () => {
    const first = await open("first-start");
    expect(first.app.welcome.step).toBe("hello");
    first.app.welcome.finish();
    expect(first.app.welcome.step).toBeNull();
    expect((await open("first-start")).app.welcome.step).toBeNull();
  });

  it("never opens for a person who has connections", async () => {
    expect((await open("fresh")).app.welcome.step).toBeNull();
  });

  it("can be seen again, from the start", async () => {
    prefs.setWelcomed(true);
    const { app } = await open("fresh");
    app.welcome.show();
    expect(app.welcome.step).toBe("hello");
    expect(app.welcome.previous).toBeNull();
    app.welcome.next();
    app.welcome.next();
    app.welcome.next();
    // The question goes to the connection that is there.
    expect(app.welcome.step).toBe("question");
    app.welcome.back();
    expect(app.welcome.step).toBe("database");
  });

  it("adds the sample and goes on to the first question about it", async () => {
    const { app, transport } = await open("first-start");
    app.welcome.show();
    app.welcome.next();
    app.welcome.next();
    await app.welcome.addSample();
    expect(app.welcome.step).toBe("question");
    expect(app.project?.name).toBe(defaults.sample.projectName);
    expect(app.promptConnection?.name).toBe(defaults.sample.name);
    // Once more finds the same one.
    app.welcome.back();
    await app.welcome.addSample();
    expect(app.projectConnections).toHaveLength(1);
    expect(transport.service.connections).toHaveLength(1);
  });

  it("asks for the sample once, however often the button is pressed", async () => {
    const { app, transport } = await open("first-start");
    const sample = gate(transport, "addSample");
    await Promise.all([app.welcome.addSample(), app.welcome.addSample()]);
    expect(sample.seen).toHaveLength(1);
  });

  it("stays and says why when the sample cannot be added", async () => {
    const { app, transport } = await open("first-start");
    app.welcome.next();
    app.welcome.next();
    const sample = gate(transport, "addSample");
    sample.fail(lost);
    await app.welcome.addSample();
    expect(app.welcome.step).toBe("database");
    expect(app.welcome.problem?.message).toBe(lost.message);
    sample.fail(null);
    await app.welcome.addSample();
    expect(app.welcome.problem).toBeNull();
    expect(app.welcome.step).toBe("question");
  });

  it("goes on when the person connected a database in the setup window", async () => {
    const connection = own(await someConnection());
    const { app, transport } = await open("first-start");
    app.welcome.next();
    app.welcome.next();
    transport.service.emit({ kind: "project", project });
    transport.service.emit({ kind: "connection", connection });
    transport.service.emit({
      kind: "project",
      project: { ...project, defaultConnectionId: connection.id },
    });
    expect(app.welcome.step).toBe("question");
    expect(app.promptConnection?.id).toBe(connection.id);
  });

  it("shows the project of a database that was connected in another one", async () => {
    const { app, transport } = await open("fresh");
    const connection = own(app.projectConnections[0]!);
    app.welcome.show();
    app.welcome.next();
    app.welcome.next();
    transport.service.emit({
      kind: "project",
      project: { ...project, defaultConnectionId: connection.id },
    });
    transport.service.emit({ kind: "connection", connection });
    expect(app.welcome.step).toBe("question");
    expect(app.promptConnection?.id).toBe(connection.id);
  });

  it("does not move for a connection that only changed its state", async () => {
    const { app, transport } = await open("fresh");
    app.welcome.show();
    app.welcome.next();
    app.welcome.next();
    transport.service.emit({ kind: "connection", connection: app.projectConnections[0]! });
    expect(app.welcome.step).toBe("database");
  });
});

describe("a window without a project", () => {
  it("shows the first one that is made", async () => {
    prefs.setWelcomed(true);
    const { app, transport } = await open("first-start");
    expect(app.project).toBeNull();
    transport.service.emit({ kind: "project", project });
    expect(app.project?.id).toBe(project.id);
    transport.service.emit({ kind: "project", project: { ...project, id: "prj_later" } });
    expect(app.project?.id).toBe(project.id);
  });
});
