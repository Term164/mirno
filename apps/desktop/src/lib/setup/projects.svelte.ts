import type { Project, ServiceError, SetupLimits } from "@mirno/contracts";
import { announcer } from "../announce.svelte";
import type { FocusSignal } from "../focus.svelte";
import type { FieldProblems } from "./fields.svelte";

/** The name the person is typing for a project they make or rename. */
export interface ProjectForm {
  mode: "create" | "rename";
  name: string;
  busy: boolean;
}

/** What the editor needs of the window around it. */
export interface ProjectEditorHost {
  readonly limits: SetupLimits;
  projects: Project[];
  /** The project in front of the form, or null. */
  readonly project: Project | null;
  readonly editing: boolean;
  readonly values: { projectId: string | null };
  readonly focusName: FocusSignal;
  chooseProject(id: string): void;
  send(
    request:
      | { kind: "createProject"; name: string }
      | { kind: "renameProject"; projectId: string; name: string },
  ): Promise<{ ok: true; response: { project: Project } } | { ok: false; error: ServiceError }>;
  readonly fields: Pick<FieldProblems, "tell" | "fail" | "clear">;
}

const FIELD = "projectName";

/** Makes and renames the projects a connection can belong to. */
export class ProjectEditor {
  readonly #host: ProjectEditorHost;
  form = $state<ProjectForm | null>(null);

  constructor(host: ProjectEditorHost) {
    this.#host = host;
  }

  begin(mode: ProjectForm["mode"]): void {
    this.form = {
      mode,
      name: mode === "rename" ? (this.#host.project?.name ?? "") : "",
      busy: false,
    };
    this.#host.fields.clear(FIELD);
  }

  cancel(): void {
    this.form = null;
    this.#host.fields.clear(FIELD);
  }

  async submit(): Promise<void> {
    const host = this.#host;
    const form = this.form;
    if (!form || form.busy) return;
    const name = form.name.trim();
    if (name === "") {
      host.fields.tell(FIELD, "Enter a name for the project.");
      return;
    }
    const most = host.limits.projectNameMaxChars;
    if ([...name].length > most) {
      host.fields.tell(FIELD, `Use at most ${most} characters for the name.`);
      return;
    }
    host.fields.clear(FIELD);
    form.busy = true;
    if (form.mode === "create") {
      const sent = await host.send({ kind: "createProject", name });
      if (!sent.ok) return this.#failed(form, sent.error);
      const { project } = sent.response;
      host.projects = [...host.projects, project];
      if (!host.editing) host.chooseProject(project.id);
      announcer.say(`Created the project ${project.name}.`);
    } else if (host.values.projectId) {
      const sent = await host.send({
        kind: "renameProject",
        projectId: host.values.projectId,
        name,
      });
      if (!sent.ok) return this.#failed(form, sent.error);
      const { project } = sent.response;
      host.projects = host.projects.map((p) => (p.id === project.id ? project : p));
      announcer.say(`Renamed the project to ${project.name}.`);
    }
    this.form = null;
    host.focusName.request();
  }

  #failed(form: ProjectForm, detail: ServiceError): void {
    this.#host.fields.fail(FIELD, detail);
    form.busy = false;
  }
}
