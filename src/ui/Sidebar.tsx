/** The project browser: workspaces and the projects in them. */
import { useState } from "react";
import {
  ChevronDown,
  ChevronRight,
  Ellipsis,
  Folder,
  FolderPlus,
  FolderSearch,
  Layers,
  Pencil,
  Plus,
  Trash2,
} from "lucide-react";
import { call } from "./api";
import { Dot, Tile, useUi } from "./common";
import { Drag, useRowDrag } from "./drag";
import { Menu, MenuAt, MenuItem, PointMenu } from "./Menu";
import { usePrefs } from "./prefs";
import type { Collection, Project } from "./types";

type Props = {
  projects: Project[];
  collections: Collection[];
  selectedId: string | null;
  runningIds: Set<string>;
  failedIds: Set<string>;
  /** What a right click on a project offers. */
  menuFor: (project: Project) => MenuItem[];
  onSelect: (id: string) => void;
  onAdd: () => void;
  onScan: () => void;
  onChanged: () => void;
};

export function Sidebar(props: Props) {
  const { projects, collections, onChanged } = props;
  const { ask, attempt, notify } = useUi();
  const { showArchived } = usePrefs();
  const [closed, setClosed] = useState<string[]>(() => {
    try {
      const saved: unknown = JSON.parse(localStorage.getItem("kazorbit-closed-groups") ?? "[]");
      return Array.isArray(saved) ? saved : [];
    } catch {
      return [];
    }
  });
  const toggle = (id: string) => {
    const next = closed.includes(id) ? closed.filter((c) => c !== id) : [...closed, id];
    setClosed(next);
    localStorage.setItem("kazorbit-closed-groups", JSON.stringify(next));
  };

  const named = (id: string) => collections.find((c) => c.id === id);
  /** What letting go here would do, or null when it would do nothing. */
  const effect = ({ projectId, from, copy }: Drag, to: string): string | null => {
    const source = named(from);
    if (to === from) return null;
    if (to === "loose") return source ? `Remove from ${source.name}` : null;
    if (to === "new") return source && !copy ? "Move to a new workspace" : "Add to a new workspace";
    const target = named(to);
    if (!target) return null;
    const there = target.project_ids.includes(projectId);
    if (source && !copy) return there ? `Remove from ${source.name}` : `Move to ${target.name}`;
    return there ? null : `Add to ${target.name}`;
  };

  const place = async (dropped: Drag, to: string) => {
    const { projectId, name, from, copy } = dropped;
    if (!effect(dropped, to)) return;
    const source = named(from);
    let target = named(to);
    if (to === "new") {
      const title = await ask({ title: "New workspace", confirm: "Create", input: { label: "Name" } });
      if (!title) return;
      const made = await attempt(async () => {
        target = await call<Collection>("create_collection", { name: title });
      }, "Could not create the workspace");
      if (!made) return;
    }
    const leave = source && (to === "loose" || !copy) ? source : null;
    const moved = await attempt(async () => {
      // Added before it is removed, so a failure never leaves it in neither.
      if (target) await call("add_project_to_collection", { collectionId: target.id, projectId });
      if (leave) await call("remove_project_from_collection", { collectionId: leave.id, projectId });
    }, "Could not move the project");
    onChanged();
    if (!moved) return;
    if (!target) notify(`Removed ${name} from ${leave?.name}`);
    else notify(leave ? `Moved ${name} to ${target.name}` : `Added ${name} to ${target.name}`);
  };
  const { drag, grab, swallowsClick } = useRowDrag((dropped, to) => void place(dropped, to));
  const action = drag?.over ? effect(drag, drag.over) : null;
  const [menu, setMenu] = useState<MenuAt | null>(null);

  const visible = projects.filter((p) => p.lifecycle !== "archived");
  const grouped = new Set(collections.flatMap((c) => c.project_ids));
  const groups = [
    ...collections.map((c) => ({
      id: c.id,
      name: c.name,
      items: visible.filter((p) => c.project_ids.includes(p.id)),
      collection: c,
    })),
    {
      id: "loose",
      name: collections.length ? "Unsorted" : "All projects",
      items: visible.filter((p) => !grouped.has(p.id)),
      collection: null,
    },
    {
      id: "archived",
      name: "Archived",
      items: showArchived ? projects.filter((p) => p.lifecycle === "archived") : [],
      collection: null,
    },
  ].filter(
    (g) => g.collection || g.items.length > 0 || (g.id === "loose" && !!drag && drag.from !== "loose"),
  );

  const newWorkspace = async () => {
    const name = await ask({ title: "New workspace", confirm: "Create", input: { label: "Name" } });
    if (
      name &&
      (await attempt(() => call("create_collection", { name }), "Could not create the workspace"))
    ) {
      onChanged();
    }
  };
  const rename = async (collection: Collection) => {
    const name = await ask({
      title: "Rename workspace",
      confirm: "Rename",
      input: { label: "Name", value: collection.name },
    });
    if (
      name &&
      (await attempt(() => call("rename_collection", { id: collection.id, name }), "Could not rename"))
    ) {
      onChanged();
    }
  };
  const remove = async (collection: Collection) => {
    const sure = await ask({
      title: `Delete ${collection.name}?`,
      body: "Its projects stay in your library.",
      confirm: "Delete workspace",
      danger: true,
    });
    if (
      sure !== null &&
      (await attempt(() => call("delete_collection", { id: collection.id }), "Could not delete"))
    ) {
      onChanged();
    }
  };

  return (
    <aside className="sidebar" aria-label="Projects">
      <div className="sidebar-head">
        <span>
          <ChevronDown size={16} aria-hidden />
          Workspaces
        </span>
        <Menu
          label="Add project or workspace"
          items={[
            { label: "Add project folder", icon: FolderPlus, run: props.onAdd },
            { label: "Scan a folder for projects", icon: FolderSearch, run: props.onScan },
            { label: "New workspace", icon: Layers, run: () => void newWorkspace() },
          ]}
        >
          <Plus size={19} />
        </Menu>
      </div>
      <div className="tree">
        {groups.map((group) => {
          const isOpen = !closed.includes(group.id);
          return (
            <section
              key={group.id}
              data-drop={group.collection || group.id === "loose" ? group.id : undefined}
              className={action && drag?.over === group.id ? "drop-target" : undefined}
            >
              <div className="group">
                <button
                  type="button"
                  className="group-toggle"
                  aria-expanded={isOpen}
                  onClick={() => toggle(group.id)}
                >
                  {isOpen ? <ChevronDown size={16} /> : <ChevronRight size={16} />}
                  <Folder size={18} />
                  <span>{group.name}</span>
                  <small>({group.items.length})</small>
                </button>
                {group.collection && (
                  <Menu
                    label={`${group.name} workspace options`}
                    items={[
                      { label: "Rename", icon: Pencil, run: () => void rename(group.collection!) },
                      {
                        label: "Delete",
                        icon: Trash2,
                        danger: true,
                        run: () => void remove(group.collection!),
                      },
                    ]}
                  >
                    <Ellipsis size={15} />
                  </Menu>
                )}
              </div>
              {isOpen && (
                <ul>
                  {group.items.map((project) => (
                    <li key={project.id}>
                      <button
                        type="button"
                        className={[
                          "tree-item",
                          props.selectedId === project.id ? "selected" : "",
                          drag?.projectId === project.id && drag.from === group.id ? "lifted" : "",
                        ]
                          .filter(Boolean)
                          .join(" ")}
                        aria-current={props.selectedId === project.id}
                        onClick={() => {
                          if (!swallowsClick()) props.onSelect(project.id);
                        }}
                        {...(group.collection || group.id === "loose"
                          ? grab({ projectId: project.id, name: project.name, from: group.id })
                          : {})}
                        title={project.missing ? "Folder not found on disk" : project.root}
                        onContextMenu={(event) => {
                          event.preventDefault();
                          setMenu({ x: event.clientX, y: event.clientY, items: props.menuFor(project) });
                        }}
                      >
                        <Tile name={project.name} />
                        <span className={project.missing ? "missing" : undefined}>{project.name}</span>
                        {props.failedIds.has(project.id) ? (
                          <Dot tone="bad" />
                        ) : (
                          props.runningIds.has(project.id) && <Dot tone="good" />
                        )}
                      </button>
                    </li>
                  ))}
                </ul>
              )}
            </section>
          );
        })}
        {drag && (
          <div data-drop="new" className={drag.over === "new" ? "drop-new drop-target" : "drop-new"}>
            <Plus size={16} aria-hidden /> New workspace
          </div>
        )}
      </div>
      {menu && <PointMenu at={menu} onClose={() => setMenu(null)} />}
      {drag && (
        <div className="drag-ghost" style={{ left: drag.x + 12, top: drag.y + 8 }} aria-hidden>
          <Tile name={drag.name} />
          <span>
            <strong>{drag.name}</strong>
            <small>{action ?? "Drop on a workspace"}</small>
          </span>
        </div>
      )}
    </aside>
  );
}
