/** A project's name, folder, workspaces and nested apps. */
import { useState } from "react";
import { Boxes, Layers, SlidersHorizontal, Trash2, TriangleAlert, X } from "lucide-react";
import { call, pickFolder } from "./api";
import { Modal, Panes, Segmented, SettingRow, useUi } from "./common";
import { tildePath } from "./format";
import { stackLabel } from "./stacks";
import type { Collection, Component, Lifecycle, Project } from "./types";

export function ProjectSettings({
  project,
  components,
  collections,
  onClose,
  onChanged,
  onRemove,
}: {
  project: Project;
  components: Component[];
  collections: Collection[];
  onClose: () => void;
  onChanged: () => void;
  onRemove: () => void;
}) {
  const { attempt } = useUi();
  const [name, setName] = useState(project.name);
  const [folder, setFolder] = useState(project.root);
  const [tags, setTags] = useState(project.tags.join(", "));
  const [stack, setStack] = useState("");
  const [componentName, setComponentName] = useState("");

  const change = async (command: string, args: Record<string, unknown>, success?: string) => {
    if (await attempt(() => call(command, args), "The change could not be saved", success)) onChanged();
  };

  // Saved as soon as a field is left, like every other setting here.
  const saveDetails = () => {
    // As the library keeps them, or leaving the field again would save again.
    const written = tags.split(",").map((t) => t.trim());
    const nextTags = [...new Set(written.filter(Boolean))].slice(0, 20);
    const unchanged = name.trim() === project.name && nextTags.join() === project.tags.join();
    if (unchanged || !name.trim()) return;
    void change("update_metadata", { id: project.id, name: name.trim(), tags: nextTags }, "Saved");
  };

  return (
    <Modal
      title="Project settings"
      // Escape and a click outside close without the field ever being left.
      onClose={() => {
        saveDetails();
        onClose();
      }}
      wide
      flush
    >
      <Panes
        label="Project settings categories"
        panes={[
          {
            id: "general",
            label: "General",
            icon: SlidersHorizontal,
            content: (
              <>
                <form
                  onSubmit={(event) => {
                    event.preventDefault();
                    saveDetails();
                  }}
                  onBlur={saveDetails}
                >
                  <label className="field">
                    Display name
                    <input value={name} maxLength={160} required onChange={(e) => setName(e.target.value)} />
                  </label>
                  <label className="field">
                    Tags
                    <input
                      value={tags}
                      placeholder="client, monorepo"
                      onChange={(e) => setTags(e.target.value)}
                    />
                    <small>Separated by commas. Search finds projects by tag.</small>
                  </label>
                  <button type="submit" hidden />
                  {collections.length > 0 && (
                    <fieldset className="checks">
                      <legend>Workspaces</legend>
                      {collections.map((c) => (
                        <label key={c.id}>
                          <input
                            type="checkbox"
                            checked={c.project_ids.includes(project.id)}
                            onChange={(e) =>
                              void change(
                                e.target.checked
                                  ? "add_project_to_collection"
                                  : "remove_project_from_collection",
                                { collectionId: c.id, projectId: project.id },
                              )
                            }
                          />
                          {c.name}
                        </label>
                      ))}
                    </fieldset>
                  )}
                  <div className="field">
                    Status
                    <Segmented<Lifecycle>
                      label="Status"
                      value={project.lifecycle}
                      options={[
                        ["active", "Active"],
                        ["paused", "Paused"],
                        ["archived", "Archived"],
                      ]}
                      onChange={(lifecycle) => void change("set_lifecycle", { id: project.id, lifecycle })}
                    />
                  </div>
                </form>
                <form
                  className="field"
                  onSubmit={(event) => {
                    event.preventDefault();
                    if (!folder.trim() || folder === project.root) return;
                    void change("move_project", { id: project.id, path: folder }, "Folder changed");
                  }}
                >
                  <label htmlFor="project-folder">Folder</label>
                  <div className="row">
                    <input
                      id="project-folder"
                      className="grow-1 mono"
                      value={folder}
                      spellCheck={false}
                      onChange={(e) => setFolder(e.target.value)}
                    />
                    <button
                      type="button"
                      className="button"
                      onClick={() =>
                        void pickFolder("Choose the project's folder").then((path) => {
                          if (path) setFolder(path);
                        })
                      }
                    >
                      Browse
                    </button>
                    <button
                      type="submit"
                      className="button"
                      disabled={!folder.trim() || folder === project.root}
                    >
                      Change
                    </button>
                  </div>
                  <small>
                    Moved or renamed it? Point to where it is now. Saved services follow, and nothing on disk
                    is touched.
                  </small>
                </form>
              </>
            ),
          },
          {
            id: "stack",
            label: "Stack",
            icon: Layers,
            content: (
              <>
                <p className="muted">What the scan found. Remove what is wrong, add what it missed.</p>
                <div className="chips">
                  {project.stacks.map((s) => (
                    <button
                      key={s}
                      type="button"
                      className="chip"
                      aria-label={`Remove ${stackLabel(s)}`}
                      onClick={() =>
                        void change("correct_stack", { id: project.id, stack: s, enabled: false })
                      }
                    >
                      {stackLabel(s)} <X size={13} />
                    </button>
                  ))}
                </div>
                <form
                  className="row"
                  onSubmit={(event) => {
                    event.preventDefault();
                    if (!stack.trim()) return;
                    void change("correct_stack", { id: project.id, stack: stack.trim(), enabled: true }).then(
                      () => setStack(""),
                    );
                  }}
                >
                  <input
                    className="grow-1"
                    aria-label="Stack to add"
                    placeholder="Add a stack"
                    value={stack}
                    onChange={(e) => setStack(e.target.value)}
                  />
                  <button type="submit" className="button">
                    Add
                  </button>
                </form>
              </>
            ),
          },
          {
            id: "components",
            label: "Components",
            icon: Boxes,
            content: (
              <>
                <p className="muted">Nested apps inside this project. Nothing is moved on disk.</p>
                {components.length === 0 && <p>None recorded.</p>}
                <ul className="plain-list">
                  {components.map((c) => (
                    <li key={c.id}>
                      <span>
                        <strong>{c.name}</strong>
                        <small className="mono">{tildePath(c.root)}</small>
                      </span>
                      <button
                        type="button"
                        className="button small"
                        aria-label={`Change the folder of ${c.name}`}
                        onClick={() =>
                          void pickFolder(`Choose the folder for ${c.name}`).then((path) => {
                            if (path) void change("move_component", { id: c.id, path }, "Folder changed");
                          })
                        }
                      >
                        Change folder
                      </button>
                      <button
                        type="button"
                        className="button small"
                        onClick={() => void change("merge_component", { id: c.id })}
                      >
                        Merge
                      </button>
                    </li>
                  ))}
                </ul>
                <form
                  className="row"
                  onSubmit={(event) => {
                    event.preventDefault();
                    if (!componentName.trim()) return;
                    void pickFolder("Choose the component folder").then(async (root) => {
                      if (!root) return;
                      await change("add_component", {
                        projectId: project.id,
                        name: componentName.trim(),
                        root,
                      });
                      setComponentName("");
                    });
                  }}
                >
                  <input
                    className="grow-1"
                    aria-label="Component name"
                    placeholder="Component name"
                    value={componentName}
                    onChange={(e) => setComponentName(e.target.value)}
                  />
                  <button type="submit" className="button">
                    Choose folder
                  </button>
                </form>
              </>
            ),
          },
          {
            id: "remove",
            label: "Remove",
            icon: TriangleAlert,
            content: (
              <SettingRow
                title="Remove from library"
                help="Kazorbit forgets this project and its launch profiles. Files on disk are not changed."
              >
                <button type="button" className="button danger" onClick={onRemove}>
                  <Trash2 size={15} /> Remove
                </button>
              </SettingRow>
            ),
          },
        ]}
      />
    </Modal>
  );
}
