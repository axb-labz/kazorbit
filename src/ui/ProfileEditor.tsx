/** Creating and editing a launch profile. */
import { FormEvent, useState } from "react";
import { FileSearch, Plus, Trash2 } from "lucide-react";
import { call, errorText } from "./api";
import { Modal, useUi } from "./common";
import { serviceName } from "./format";
import { Menu } from "./Menu";
import { blank, DraftError, toDraft, toDrafts, toSpec, type Draft } from "./profile/drafts";
import { ServiceForm } from "./profile/ServiceForm";
import { SetupDialog, useSetups } from "./Setups";
import type { Project, Script, ServiceProfile, ServiceSpec } from "./types";

export function ProfileEditor({
  project,
  profile,
  initial,
  focus,
  onClose,
  onSaved,
  onDeleted,
}: {
  project: Project;
  profile: ServiceProfile | null;
  /** What a new profile starts from: a detected setup, or nothing. */
  initial?: { name: string; services: ServiceSpec[] };
  /** The id of the service to show first. */
  focus?: string;
  onClose: () => void;
  onSaved: (saved: ServiceProfile, start: boolean) => void;
  onDeleted: () => void;
}) {
  const { ask, attempt, fail, notify } = useUi();
  const [start] = useState(() => {
    const source = profile ?? initial;
    const drafts = source?.services.length ? toDrafts(source.services) : [blank(project.root)];
    return { name: source?.name ?? "Develop", drafts };
  });
  const [name, setName] = useState(start.name);
  const [drafts, setDrafts] = useState<Draft[]>(start.drafts);
  const [selected, setSelected] = useState(
    () => (start.drafts.find((d) => d.id === focus) ?? start.drafts[0]!).key,
  );
  const [error, setError] = useState("");
  const [detecting, setDetecting] = useState(false);
  const setups = useSetups(project.id);

  const current = drafts.find((d) => d.key === selected) ?? drafts[0]!;
  const others = drafts.filter((d) => d.key !== current.key && d.id.trim());
  // A detected setup that has not been saved counts as unsaved work too.
  const changed = !!initial || name !== start.name || drafts !== start.drafts;

  const update = (change: Partial<Draft>) =>
    setDrafts((all) => all.map((d) => (d.key === current.key ? { ...d, ...change } : d)));
  const add = (draft: Draft) => {
    // An untouched empty service makes way for the new one.
    setDrafts((all) => [...all.filter((d) => d.id.trim() || d.command.trim()), draft]);
    setSelected(draft.key);
  };
  const removeService = () => {
    const rest = drafts
      .filter((d) => d.key !== current.key)
      .map((d) => ({ ...d, after: d.after.filter((key) => key !== current.key) }));
    setDrafts(rest);
    setSelected(rest[0]!.key);
  };

  const close = async () => {
    if (changed) {
      const sure = await ask({ title: "Discard your changes?", confirm: "Discard", danger: true });
      if (sure === null) return;
    }
    onClose();
  };

  const addFromScript = async () => {
    let scripts: Script[] = [];
    await attempt(
      async () => (scripts = await call<Script[]>("list_scripts", { projectId: project.id })),
      "Could not read the project's scripts",
    );
    if (!scripts.length) return notify("This project declares no scripts");
    const names = scripts.map((s) => s.name);
    const chosen = await ask({
      title: "Add a project script",
      confirm: "Add",
      input: { label: "Script", value: names.includes("dev") ? "dev" : names[0], options: names },
    });
    const script = scripts.find((s) => s.name === chosen);
    if (!script) return;
    const taken = new Set(drafts.map((d) => d.id.trim()));
    let id = script.name;
    for (let n = 2; taken.has(id); n++) id = `${script.name}-${n}`;
    add(
      toDraft({
        id,
        executable: script.executable,
        args: script.args,
        cwd: script.cwd,
        env_refs: [],
        depends_on: [],
      }),
    );
  };

  const useDetected = async (services: ServiceSpec[]) => {
    setDetecting(false);
    const typed = drafts.some((d) => d.id.trim() || d.command.trim());
    if (typed) {
      const sure = await ask({
        title: "Replace these services?",
        body: "The services listed here are replaced by the detected ones. Nothing is saved until you choose Save.",
        confirm: "Replace",
      });
      if (sure === null) return;
    }
    const next = toDrafts(services);
    setDrafts(next);
    setSelected(next[0]!.key);
  };

  const save = async (andStart: boolean) => {
    setError("");
    try {
      const saved = await call<ServiceProfile>("save_service_profile", {
        projectId: project.id,
        profileId: profile?.id ?? null,
        name: name.trim(),
        services: drafts.map(toSpec),
      });
      onSaved(saved, andStart);
    } catch (e) {
      if (e instanceof DraftError) {
        setSelected(e.key);
        setError(e.message);
      } else setError(errorText(e, "The profile could not be saved"));
    }
  };

  const removeProfile = async () => {
    if (!profile) return;
    const sure = await ask({ title: `Delete ${profile.name}?`, confirm: "Delete profile", danger: true });
    if (sure === null) return;
    const done = await attempt(
      () => call("delete_service_profile", { profileId: profile.id }),
      "Could not delete the profile",
    );
    if (done) onDeleted();
  };

  return (
    <>
      <Modal
        title={profile ? `Edit ${profile.name}` : "Set up services"}
        onClose={() => void close()}
        wide
        flush
      >
        <form
          className="editor"
          onSubmit={(event: FormEvent) => {
            event.preventDefault();
            void save(false);
          }}
        >
          <label className="field editor-name">
            Profile name
            <input required value={name} onChange={(e) => setName(e.target.value)} />
          </label>

          <div className="editor-body">
            <aside>
              <ul>
                {drafts.map((d, index) => (
                  <li key={d.key}>
                    <button
                      type="button"
                      className={d.key === current.key ? "editor-item active" : "editor-item"}
                      aria-current={d.key === current.key}
                      onClick={() => setSelected(d.key)}
                    >
                      <strong>{d.id.trim() ? serviceName(d.id) : `Service ${index + 1}`}</strong>
                      <code>{d.command.trim() || "no command yet"}</code>
                    </button>
                  </li>
                ))}
              </ul>
              <Menu
                label="Add service"
                className="button small"
                items={[
                  { label: "Empty service", run: () => add(blank(project.root)) },
                  { label: "From a project script", run: () => void addFromScript() },
                ]}
              >
                <Plus size={15} /> Add service
              </Menu>
              <button type="button" className="button small" onClick={() => setDetecting(true)}>
                <FileSearch size={15} /> Auto-detect
              </button>
            </aside>

            <ServiceForm
              key={current.key}
              current={current}
              others={others}
              update={update}
              onRemove={drafts.length > 1 ? removeService : undefined}
            />
          </div>

          {error && (
            <p className="notice bad" role="alert">
              {error}
            </p>
          )}
          <footer className="actions end">
            {profile && (
              <button
                type="button"
                className="text-button danger-text push-left"
                onClick={() => void removeProfile()}
              >
                <Trash2 size={15} /> Delete profile
              </button>
            )}
            <button type="button" className="button" onClick={() => void close()}>
              Cancel
            </button>
            <button type="submit" className="button">
              Save
            </button>
            <button type="button" className="button primary" onClick={() => void save(true)}>
              Save and start
            </button>
          </footer>
        </form>
      </Modal>
      {detecting && (
        <SetupDialog
          root={project.root}
          state={setups}
          profiles={[]}
          use="Use these services"
          onUse={(setup) => void useDetected(setup.services).catch((e) => fail(e, "Could not use it"))}
          onClose={() => setDetecting(false)}
        />
      )}
    </>
  );
}
