/** What connected coding agents may read, how to connect one, and what they asked. */
import { useCallback, useEffect, useRef, useState } from "react";
import { Copy } from "lucide-react";
import { AGENTS, AgentId, Scope, ServerCommand, connection } from "./agents";
import { errorText, call } from "./api";
import { ReadError, Segmented, SettingRow, Switch, Tile, useUi } from "./common";
import { tildePath, timeAgo } from "./format";
import { canCleanUp } from "./platform";
import { Tabs } from "./toolkit/parts";
import type { AgentAccess, AgentCall, Agents, Collection, Project } from "./types";

type Tab = "projects" | "connect" | "activity";

const PERMISSIONS: [Exclude<keyof AgentAccess, "enabled">, string, string][] = [
  ["status", "Running services", "Which of them are up."],
  ["checks", "Health and release checks", "What passes and what is missing."],
  ...(canCleanUp
    ? [["cleanup", "Cleanup preview", "What a cleanup would remove."] as ["cleanup", string, string]]
    : []),
  ["logs", "Service output", "Secret-looking values are hidden, as best it can."],
];

/** A request, named for what was asked for. */
const ASKED: Record<string, string> = {
  list_projects: "Shared projects",
  get_project: "Project details",
  get_project_health: "Health checks",
  list_profiles: "Saved services",
  get_service_status: "Service status",
  get_recent_logs: "Service output",
  get_release_readiness: "Release checks",
  get_cleanup_preview: "Cleanup preview",
};

export function AgentsPage({
  projects,
  collections,
  focus,
}: {
  projects: Project[];
  collections: Collection[];
  /** A project to bring into view, when arriving from its page. */
  focus: string | null;
}) {
  const { attempt } = useUi();
  const [state, setState] = useState<Agents | null>(null);
  const [tab, setTab] = useState<Tab>("projects");
  // Changes are saved one after another. A read that overlaps one would show
  // what was there before it, and the next click would save that back.
  const saves = useRef(Promise.resolve());
  const pending = useRef(0);
  const changes = useRef(0);

  const [unread, setUnread] = useState("");
  const load = useCallback(async () => {
    const before = changes.current;
    const next = await call<Agents>("get_agents");
    if (before === changes.current && pending.current === 0) setState(next);
    setUnread("");
  }, []);
  useEffect(() => {
    load().catch((e) => setUnread(errorText(e, "Try again")));
    // Agents ask from their own processes, so the page looks again.
    const timer = window.setInterval(() => void load().catch(() => undefined), 3000);
    return () => window.clearInterval(timer);
  }, [load]);

  const change = (next: Agents, command: string, args: Record<string, unknown>, problem: string) => {
    setState(next);
    pending.current++;
    changes.current++;
    const saved = saves.current.then(() => call(command, args));
    saves.current = saved.then(
      () => undefined,
      () => undefined,
    );
    void attempt(async () => {
      try {
        await saved;
      } finally {
        pending.current--;
        changes.current++;
        // Show what is really in effect.
        await load().catch(() => undefined);
      }
    }, problem);
  };

  if (!state) {
    return (
      <main className="page">
        {unread ? (
          <ReadError
            what="Could not load agent access"
            error={unread}
            retry={() => void load().catch((e) => setUnread(errorText(e, "Try again")))}
          />
        ) : (
          <p className="muted" role="status">
            Loading agent access
          </p>
        )}
      </main>
    );
  }

  const { access } = state;
  const setAccess = (next: Partial<AgentAccess>) => {
    const value = { ...access, ...next };
    change({ ...state, access: value }, "save_agent_access", { access: value }, "Could not save the access");
  };
  const share = (ids: string[], shared: boolean) => {
    const rest = state.shared.filter((id) => !ids.includes(id));
    change(
      { ...state, shared: shared ? [...rest, ...ids] : rest },
      "set_agent_projects",
      { ids, shared },
      "Could not change what is shared",
    );
  };
  const shared = projects.filter((p) => state.shared.includes(p.id));

  return (
    <main className="agents-page">
      <section className="agent-access" aria-label="Access">
        <SettingRow title="Agent access" help="Off refuses every request.">
          <Switch
            label="Let coding agents ask about your projects"
            checked={access.enabled}
            onChange={(on) => setAccess({ enabled: on })}
          />
        </SettingRow>

        <h2>What they can read</h2>
        <p className="muted">About the projects you share, and no others.</p>
        <SettingRow title="Project details" help="Name, folder, stack and saved services.">
          <span className="muted">Always</span>
        </SettingRow>
        {PERMISSIONS.map(([key, title, help]) => (
          <SettingRow key={key} title={title} help={help}>
            <Switch label={title} checked={access[key]} onChange={(on) => setAccess({ [key]: on })} />
          </SettingRow>
        ))}

        <p className="hint">
          Agents can only read. They cannot start, stop or change anything. This limits what Kazorbit hands
          out, not what an agent can open on your computer by itself.
        </p>
      </section>

      <section className="agents-body" aria-label="Agents">
        <Tabs
          label="Agents"
          tabs={[
            ["projects", "Shared projects"],
            ["connect", "Connect"],
            ["activity", "Activity"],
          ]}
          value={tab}
          onChange={(id) => setTab(id as Tab)}
        />
        {!access.enabled && (
          <p className="notice" role="status">
            Access is off, so every agent is refused until you turn it on.
          </p>
        )}
        {tab === "projects" && (
          <Sharing
            projects={projects}
            collections={collections}
            shared={state.shared}
            focus={focus}
            share={share}
          />
        )}
        {tab === "connect" && <Connect shared={shared} onChoose={() => setTab("projects")} />}
        {tab === "activity" && (
          <Activity
            calls={state.calls}
            projects={projects}
            clear={() =>
              change({ ...state, calls: [] }, "clear_agent_activity", {}, "Could not clear the activity")
            }
          />
        )}
      </section>
    </main>
  );
}

function Sharing({
  projects,
  collections,
  shared,
  focus,
  share,
}: {
  projects: Project[];
  collections: Collection[];
  shared: string[];
  focus: string | null;
  share: (ids: string[], shared: boolean) => void;
}) {
  const [query, setQuery] = useState("");
  const list = useRef<HTMLDivElement>(null);
  useEffect(() => {
    list.current?.querySelector(".share-row.focused")?.scrollIntoView({ block: "center" });
  }, [focus]);

  const isShared = (id: string) => shared.includes(id);
  // An archived project is listed only while it is shared, so it can be taken back.
  const listed = projects.filter((p) => p.lifecycle !== "archived" || isShared(p.id));
  const needle = query.trim().toLowerCase();
  const visible = listed.filter((p) =>
    [p.name, p.root, ...p.stacks, ...p.tags].join(" ").toLowerCase().includes(needle),
  );
  const grouped = new Set(collections.flatMap((c) => c.project_ids));
  const groups = [
    ...collections.map((c) => ({
      id: c.id,
      name: c.name,
      items: visible.filter((p) => c.project_ids.includes(p.id)),
      holds: (id: string) => c.project_ids.includes(id),
    })),
    {
      id: "loose",
      name: collections.length ? "Unsorted" : "All projects",
      items: visible.filter((p) => !grouped.has(p.id)),
      holds: (id: string) => !grouped.has(id),
    },
  ].filter((g) => g.items.length > 0);
  const count = listed.filter((p) => isShared(p.id)).length;
  const ids = visible.map((p) => p.id);

  if (!projects.length) return <p>Add a project to your library first.</p>;
  return (
    <>
      <div className="tool-intro">
        <p>
          {count === 0 ? "Nothing is shared yet." : `${count} of ${listed.length} shared.`} A project you add
          later stays private until you tick it.
        </p>
        <div className="actions">
          <button
            type="button"
            className="button small"
            disabled={ids.every(isShared)}
            onClick={() => share(ids, true)}
          >
            {needle ? "Share these" : "Share all"}
          </button>
          <button
            type="button"
            className="button small"
            disabled={!ids.some(isShared)}
            onClick={() => share(ids, false)}
          >
            {needle ? "Stop sharing these" : "Stop sharing all"}
          </button>
        </div>
      </div>
      <input
        className="share-filter"
        type="search"
        aria-label="Filter projects"
        placeholder="Filter by name, folder, stack or tag"
        value={query}
        spellCheck={false}
        onChange={(e) => setQuery(e.target.value)}
      />
      <div ref={list} className="share-groups">
        {!groups.length && <p className="muted">Nothing matches</p>}
        {groups.map((group) => {
          // The box acts on the rows shown; the count covers the whole group.
          const all = listed.filter((p) => group.holds(p.id));
          const on = group.items.filter((p) => isShared(p.id)).length;
          return (
            <section key={group.id} aria-label={group.name}>
              <label className="share-head">
                <input
                  type="checkbox"
                  aria-label={
                    needle
                      ? `Share the matching projects in ${group.name}`
                      : `Share every project in ${group.name}`
                  }
                  checked={on === group.items.length}
                  ref={(box) => {
                    if (box) box.indeterminate = on > 0 && on < group.items.length;
                  }}
                  onChange={(e) =>
                    share(
                      group.items.map((p) => p.id),
                      e.target.checked,
                    )
                  }
                />
                <strong>{group.name}</strong>
                <small>
                  {all.filter((p) => isShared(p.id)).length} of {all.length} shared
                </small>
              </label>
              <ul>
                {group.items.map((project) => (
                  <li key={project.id}>
                    <label className={project.id === focus ? "share-row focused" : "share-row"}>
                      <input
                        type="checkbox"
                        aria-label={`Share ${project.name}`}
                        checked={isShared(project.id)}
                        onChange={(e) => share([project.id], e.target.checked)}
                      />
                      <Tile name={project.name} />
                      <strong>{project.name}</strong>
                      <small>
                        {project.missing
                          ? "Folder not found"
                          : project.lifecycle === "archived"
                            ? "Archived"
                            : tildePath(project.root)}
                      </small>
                    </label>
                  </li>
                ))}
              </ul>
            </section>
          );
        })}
      </div>
    </>
  );
}

function Connect({ shared, onChoose }: { shared: Project[]; onChoose: () => void }) {
  const { attempt, fail } = useUi();
  const [agent, setAgent] = useState<AgentId>(
    () => (localStorage.getItem("kazorbit-agent") as AgentId) || "claude",
  );
  const [only, setOnly] = useState("");
  const [server, setServer] = useState<ServerCommand | null>(null);
  const project = shared.find((p) => p.id === only) ?? null;
  const chosen = AGENTS.some(([id]) => id === agent) ? agent : "claude";

  useEffect(() => {
    let gone = false;
    setServer(null);
    call<ServerCommand>("get_mcp_config", { projectId: project?.id ?? null })
      .then((command) => !gone && setServer(command))
      .catch((e) => !gone && fail(e, "Could not prepare the connection"));
    return () => {
      gone = true;
    };
  }, [project?.id, fail]);

  const scope: Scope = project ? { project: project.name } : "all";
  const setup = server ? connection(chosen, scope, server) : null;
  const question = project
    ? `Use Kazorbit to check what is running in ${project.name} and whether anything failed.`
    : "Use Kazorbit to list the projects I shared with you, then check what is running.";
  const copy = (text: string) =>
    void attempt(() => navigator.clipboard.writeText(text), "Could not copy it", "Copied");
  const block = (file: string, text: string, label: string) => (
    <div className="code-block">
      <div>
        <span>{file}</span>
        <button type="button" className="button small" aria-label={label} onClick={() => copy(text)}>
          <Copy size={14} /> Copy
        </button>
      </div>
      <pre className="snippet" tabIndex={0}>
        {text}
      </pre>
    </div>
  );

  return (
    <div className="agents-connect">
      <p className="muted">
        Claude Code, Codex and other agents that speak MCP can ask Kazorbit about your projects, instead of
        you pasting in logs and settings. You set each agent up once.
      </p>
      {!shared.length && (
        <div className="notice share-first" role="status">
          <span>Nothing is shared yet, so a connected agent has nothing to read.</span>
          <button type="button" className="button small" onClick={onChoose}>
            Choose projects
          </button>
        </div>
      )}
      <ol className="steps">
        <li>
          <strong>Choose your agent</strong>
          <Segmented
            label="Coding agent"
            value={chosen}
            options={AGENTS.map(([id, name]) => [id, name])}
            onChange={(next) => {
              setAgent(next);
              localStorage.setItem("kazorbit-agent", next);
            }}
          />
        </li>
        <li>
          <strong>Choose what it covers</strong>
          <select
            aria-label="What this connection covers"
            value={project?.id ?? ""}
            onChange={(e) => setOnly(e.target.value)}
          >
            <option value="">Every shared project</option>
            {shared.map((p) => (
              <option key={p.id} value={p.id}>
                Only {p.name}
              </option>
            ))}
          </select>
        </li>
        <li>
          <strong>Add Kazorbit to it</strong>
          {!setup && <p className="muted">Preparing</p>}
          {setup && (
            <>
              <p>{setup.where}</p>
              {block(setup.file, setup.text, "Copy the connection")}
            </>
          )}
          {server?.command.includes("/AppTranslocation/") && (
            <p className="hint">
              macOS is running Kazorbit from a temporary folder. Move it into Applications, open it again,
              then connect.
            </p>
          )}
          {server?.command.endsWith(".AppImage") && (
            <p className="hint">
              This points at the AppImage you are running now. If you move or replace it, connect again.
            </p>
          )}
        </li>
        <li>
          <strong>Try it</strong>
          <p>Start a new session and ask:</p>
          {block("Your agent", question, "Copy the question")}
        </li>
      </ol>
    </div>
  );
}

function Activity({
  calls,
  projects,
  clear,
}: {
  calls: AgentCall[];
  projects: Project[];
  clear: () => void;
}) {
  if (!calls.length) {
    return <p className="muted">No agent has asked for anything yet.</p>;
  }
  const about = (call: AgentCall) =>
    call.project_id ? (projects.find((p) => p.id === call.project_id)?.name ?? "A removed project") : "";
  return (
    <>
      <div className="tool-intro">
        <p>The latest requests, newest first. What was asked for is kept, never what was answered.</p>
        <div className="actions">
          <button type="button" className="button small" onClick={clear}>
            Clear
          </button>
        </div>
      </div>
      <table className="calls">
        <thead>
          <tr>
            <th>Agent</th>
            <th>Asked for</th>
            <th>Project</th>
            <th>Answer</th>
            <th>When</th>
          </tr>
        </thead>
        <tbody>
          {calls.map((call, index) => (
            <tr key={`${call.at}-${index}`}>
              <td>{call.client}</td>
              <td>{ASKED[call.tool] ?? call.tool}</td>
              <td>{about(call)}</td>
              <td className={call.outcome === "ok" ? "muted" : "tone-bad"}>
                {call.outcome === "ok" ? "Given" : call.outcome === "refused" ? "Refused" : "Failed"}
              </td>
              <td className="muted" title={new Date(call.at * 1000).toLocaleString()}>
                {timeAgo(call.at)}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </>
  );
}
