/** New projects, your own templates and project scripts. */
import { useEffect, useState } from "react";
import { FolderOpen, Trash2 } from "lucide-react";
import { call, pickFolder } from "../api";
import { radioKeys, useUi } from "../common";
import { bytes, timeAgo } from "../format";
import type { Generator, OwnTemplate, Project, Run } from "../types";
import { useProjectActions } from "./actions";
import { Scripts } from "./create/Scripts";
import { Toolbar, plural, workable } from "./parts";
import { cancelTask, startCreate, useToolkit } from "./store";

type Props = { projects: Project[]; onOpen: (id: string) => void; onChanged: () => void };

const WHERE = "kazorbit-create-in";

/** The name and place of a project about to be made. */
function useTarget() {
  const [name, setName] = useState("");
  const [parent, setParent] = useState(() => localStorage.getItem(WHERE) ?? "");
  const choose = async () => {
    const chosen = await pickFolder("Where should the new project go?");
    if (chosen) {
      setParent(chosen);
      localStorage.setItem(WHERE, chosen);
    }
  };
  const valid = /^[a-z0-9][a-z0-9_-]{0,59}$/.test(name) && parent.trim() !== "";
  return { name, setName, parent, setParent, choose, valid };
}

/** The folder a generator will actually make for `name`. */
const folderFor = (generator: Generator, name: string) =>
  generator.underscores ? name.replaceAll("-", "_") : name;
const commandFor = (generator: Generator, name: string) =>
  generator.command.replace(/\bname\b/, folderFor(generator, name));

function Target({ target }: { target: ReturnType<typeof useTarget> }) {
  return (
    <div className="fields">
      <label>
        Folder name
        <input
          value={target.name}
          placeholder="my-app"
          spellCheck={false}
          onChange={(e) => target.setName(e.target.value)}
        />
      </label>
      <label>
        Location
        <span className="with-button">
          <input
            value={target.parent}
            placeholder="Choose a folder"
            spellCheck={false}
            onChange={(e) => target.setParent(e.target.value)}
          />
          <button type="button" className="button" onClick={() => void target.choose()}>
            <FolderOpen size={15} /> Browse
          </button>
        </span>
      </label>
      {target.name && !/^[a-z0-9][a-z0-9_-]{0,59}$/.test(target.name) && (
        <p className="tone-bad">Use lower case letters, digits, hyphens and underscores.</p>
      )}
    </div>
  );
}

function NewProject({ onOpen, onChanged }: Props) {
  const { ask, fail, notify } = useUi();
  const { tasks } = useToolkit();
  const [generators, setGenerators] = useState<Generator[]>([]);
  const [chosen, setChosen] = useState("");
  const [made, setMade] = useState<Project | null>(null);
  const target = useTarget();
  useEffect(() => {
    call<Generator[]>("list_generators")
      .then((found) => {
        setGenerators(found);
        setChosen((id) => id || (found.find((g) => g.available)?.id ?? ""));
      })
      .catch((e) => fail(e, "Could not read the generators"));
  }, [fail]);

  const generator = generators.find((g) => g.id === chosen);
  const task = [...tasks].reverse().find((t) => t.kind === "create");
  const running = task?.state === "running";

  const create = async () => {
    if (!generator) return;
    const command = commandFor(generator, target.name);
    const sure = await ask({
      title: `Create ${folderFor(generator, target.name)}?`,
      body: `${command}\n\nRuns ${generator.title}'s official generator in ${target.parent}. ${
        generator.id === "rust" ? "Nothing is downloaded." : "It may download the generator and its packages."
      }`,
      confirm: "Create project",
    });
    if (sure === null) return;
    setMade(null);
    try {
      const done = await startCreate(generator.id, target.parent, target.name);
      if (done.state !== "done") return fail(done.summary, "The project was not created");
      const project = await call<Project>("adopt_project", { id: done.id });
      setMade(project);
      target.setName("");
      onChanged();
      notify(`${project.name} is in your library`);
    } catch (e) {
      fail(e, "The project could not be created");
    }
  };

  return (
    <>
      <div className="choices" role="radiogroup" aria-label="Kind of project" onKeyDown={radioKeys}>
        {generators.map((g) => (
          <button
            key={g.id}
            type="button"
            role="radio"
            aria-checked={g.id === chosen}
            disabled={!g.available}
            onClick={() => setChosen(g.id)}
          >
            <strong>{g.title}</strong>
            <span>{g.available ? g.note : `${g.tool} is not installed`}</span>
          </button>
        ))}
      </div>
      <Target target={target} />
      {generator && <pre className="command">{commandFor(generator, target.name || "my-app")}</pre>}
      <div className="actions">
        <button
          type="button"
          className="button primary"
          disabled={!generator || !target.valid || running}
          onClick={() => void create()}
        >
          {running ? "Creating" : "Create project"}
        </button>
        {!target.valid && !running && <span className="muted">Enter a name and choose where it goes</span>}
        {running && (
          <button type="button" className="button" onClick={() => cancelTask(task.id)}>
            Stop
          </button>
        )}
        {made && (
          <button type="button" className="button" onClick={() => onOpen(made.id)}>
            Open {made.name}
          </button>
        )}
      </div>
      {task && (
        <pre className="output" aria-label="Output" tabIndex={0}>
          {task.lines.slice(-40).join("\n")}
        </pre>
      )}
    </>
  );
}

function MyTemplates({ projects, onOpen, onChanged }: Props) {
  const { ask, attempt, fail, notify } = useUi();
  const { saveTemplate } = useProjectActions();
  const [templates, setTemplates] = useState<OwnTemplate[] | null>(null);
  const [from, setFrom] = useState("");
  const [using, setUsing] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const target = useTarget();
  const list = workable(projects);
  const load = () =>
    void call<OwnTemplate[]>("templates")
      .then(setTemplates)
      .catch((e) => {
        setTemplates([]);
        fail(e, "Could not read your templates");
      });
  useEffect(load, []);

  const save = async () => {
    const project = list.find((p) => p.id === from);
    if (project && (await saveTemplate(project))) load();
  };
  const remove = async (template: OwnTemplate) => {
    const sure = await ask({
      title: `Delete the template ${template.name}?`,
      body: "Projects made from it are not affected.",
      confirm: "Delete template",
      danger: true,
    });
    if (sure === null) return;
    await attempt(() => call("remove_template", { id: template.id }), "Could not delete it");
    load();
  };
  const use = async (template: OwnTemplate) => {
    setBusy(true);
    await attempt(async () => {
      const project = await call<Project>("use_template", {
        id: template.id,
        parent: target.parent,
        name: target.name,
      });
      onChanged();
      notify(`${project.name} is in your library`);
      setUsing(null);
      target.setName("");
      onOpen(project.id);
    }, "The project could not be created");
    setBusy(false);
  };

  return (
    <>
      <Toolbar figures={[{ label: "Saved templates", value: templates?.length ?? "…" }]}>
        <select
          aria-label="Project to save as a template"
          value={from}
          onChange={(e) => setFrom(e.target.value)}
        >
          <option value="">Choose a project</option>
          {list.map((p) => (
            <option key={p.id} value={p.id}>
              {p.name}
            </option>
          ))}
        </select>
        <button type="button" className="button primary" disabled={!from} onClick={() => void save()}>
          Save as template
        </button>
      </Toolbar>
      {templates === null && <p role="status">Reading templates</p>}
      {templates?.length === 0 && (
        <p className="muted">
          No templates yet. Choose a project above to keep one. Dependencies, history and secrets are left
          out.
        </p>
      )}
      <ul className="tool-rows">
        {templates?.map((template) => (
          <li className="tool-row" key={template.id}>
            <div className="row-line">
              <div className="port-what">
                <strong>{template.name}</strong>
                <span className="muted">
                  {plural(template.files, "file")} · {bytes(template.bytes)} · saved{" "}
                  {timeAgo(template.created_at)}
                </span>
              </div>
              <span className="row-actions">
                <button
                  type="button"
                  className="button small"
                  aria-expanded={using === template.id}
                  onClick={() => setUsing((id) => (id === template.id ? null : template.id))}
                >
                  Use
                </button>
                <button
                  type="button"
                  className="icon-button"
                  aria-label={`Delete template ${template.name}`}
                  title="Delete template"
                  onClick={() => void remove(template)}
                >
                  <Trash2 size={15} />
                </button>
              </span>
            </div>
            {using === template.id && (
              <div className="result">
                <Target target={target} />
                <button
                  type="button"
                  className="button primary"
                  disabled={!target.valid || busy}
                  onClick={() => void use(template)}
                >
                  Create project
                </button>
              </div>
            )}
          </li>
        ))}
      </ul>
    </>
  );
}

export function Create({
  tab,
  runs,
  refreshRuns,
  ...props
}: Props & { tab: string; runs: Run[]; refreshRuns: () => void }) {
  if (tab === "scripts")
    return <Scripts projects={props.projects} runs={runs} refreshRuns={refreshRuns} onOpen={props.onOpen} />;
  if (tab === "templates") return <MyTemplates {...props} />;
  return <NewProject {...props} />;
}
