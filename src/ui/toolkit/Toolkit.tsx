/** The developer toolkit: its sections, their tabs, the scope they act on and the page in view. */
import { useEffect, useRef } from "react";
import type { Collection, Project, Run } from "../types";
import { Activity } from "./Activity";
import { Automate } from "./Automate";
import { Create } from "./Create";
import { Diagnose } from "./Diagnose";
import { Maintain } from "./Maintain";
import { Overview } from "./Overview";
import { Publish } from "./Publish";
import { Tabs, workable } from "./parts";
import { refreshTasks, setScope, show, useToolkit } from "./store";
import { GROUPS } from "./tools";

/** The projects a scope covers, and the scope itself, which falls back to all. */
function inScope(scope: string, projects: Project[], collections: Collection[]) {
  const id = scope.slice(2);
  if (scope.startsWith("p:") && projects.some((p) => p.id === id))
    return { scope, projects: projects.filter((p) => p.id === id) };
  const workspace = scope.startsWith("w:") && collections.find((c) => c.id === id);
  if (workspace) return { scope, projects: projects.filter((p) => workspace.project_ids.includes(p.id)) };
  return { scope: "all", projects };
}

export function Toolkit({
  projects,
  collections,
  runs,
  refreshRuns,
  onOpen,
  onView,
  onChanged,
  onAdd,
  onScan,
}: {
  projects: Project[];
  collections: Collection[];
  runs: Run[];
  refreshRuns: () => void;
  onOpen: (id: string) => void;
  onView: (view: "library" | "running") => void;
  onChanged: () => void;
  onAdd: () => void;
  onScan: () => void;
}) {
  const { place, scope } = useToolkit();
  useEffect(() => void refreshTasks(), []);
  const group = GROUPS.find((g) => g.id === place.section) ?? GROUPS[0]!;
  const tool = group.tools.find((t) => t.id === place.tabs[group.id]) ?? group.tools[0]!;
  // Only the archive has a use for a project that is put away or missing.
  const offered = tool.id === "archive" ? projects : workable(projects);
  const picked = scope.startsWith("p:") && !offered.some((p) => `p:${p.id}` === scope) ? "all" : scope;
  const chosen = inScope(tool.scoped ? picked : "all", projects, collections);
  const body = useRef<HTMLElement>(null);
  useEffect(() => void body.current?.scrollTo(0, 0), [tool.id]);
  // Starting a project works with nothing in the library; archiving works with everything archived.
  const creating = tool.id === "new" || tool.id === "templates" || tool.id === "history";
  const nothing = !creating && !(tool.id === "archive" ? projects.length : workable(projects).length);
  const props = { tab: tool.id, projects: chosen.projects, onOpen };

  return (
    <main className="toolkit">
      <nav className="tool-nav" aria-label="Toolkit">
        {GROUPS.map(({ id, label, icon: Icon }) => (
          <button
            key={id}
            type="button"
            className={id === group.id ? "pane-link active" : "pane-link"}
            aria-current={id === group.id ? "page" : undefined}
            onClick={() => show(id)}
          >
            <Icon size={16} aria-hidden />
            <span>{label}</span>
          </button>
        ))}
      </nav>
      <section className="tool-body" aria-label={group.label} ref={body}>
        <Tabs
          label={group.label}
          tabs={group.tools.map((t) => [t.id, t.label])}
          value={tool.id}
          onChange={(next) => show(group.id, next)}
        />
        <header className="tool-head">
          <p>{tool.about}</p>
          {tool.scoped && projects.length > 0 && (
            <label>
              <span>Scope</span>
              <select value={chosen.scope} onChange={(e) => setScope(e.target.value)}>
                <option value="all">All projects</option>
                {collections.length > 0 && (
                  <optgroup label="Workspaces">
                    {collections.map((c) => (
                      <option key={c.id} value={`w:${c.id}`}>
                        {c.name}
                      </option>
                    ))}
                  </optgroup>
                )}
                <optgroup label="Projects">
                  {offered.map((p) => (
                    <option key={p.id} value={`p:${p.id}`}>
                      {p.name}
                    </option>
                  ))}
                </optgroup>
              </select>
            </label>
          )}
        </header>
        <div className="tool-page" key={`${tool.id}:${chosen.scope}`}>
          {nothing ? (
            <div className="empty">
              <h2>{projects.length ? "No project to work on" : "Add a project to use the toolkit"}</h2>
              <p>
                {projects.length
                  ? "Every project in your library is archived or its folder is missing."
                  : "It works across the projects in your library."}
              </p>
              <div className="actions">
                <button type="button" className="button primary" onClick={onAdd}>
                  Add project folder
                </button>
                <button type="button" className="button" onClick={onScan}>
                  Scan a folder
                </button>
              </div>
            </div>
          ) : group.id === "overview" ? (
            <Overview {...props} all={projects} runs={runs} onView={onView} />
          ) : group.id === "maintain" ? (
            <Maintain {...props} onChanged={onChanged} />
          ) : group.id === "diagnose" ? (
            <Diagnose {...props} all={projects} runs={runs} />
          ) : group.id === "create" ? (
            <Create {...props} runs={runs} refreshRuns={refreshRuns} onChanged={onChanged} />
          ) : group.id === "publish" ? (
            <Publish {...props} />
          ) : (
            <Automate projects={projects} />
          )}
        </div>
      </section>
      <Activity />
    </main>
  );
}
