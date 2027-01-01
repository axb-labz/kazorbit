/** Health, ports and services, environment and security across projects. */
import { rescanProject } from "../attentionStore";
import { useCallback, useEffect, useState, useRef } from "react";
import { Bot, ExternalLink, RotateCw, Square } from "lucide-react";
import { call, errorText } from "../api";
import { ReadError, StateIcon, useUi } from "../common";
import { TextDialog } from "../TextDialog";
import type { DoctorReport, EnvFolder, ListeningPort, Project, Run } from "../types";
import { Clear, Progress, Row, Rows, Toolbar, Unread, plural, useEach, workable } from "./parts";
import { Runtimes } from "./diagnose/Runtimes";
import { Security } from "./diagnose/Security";
import { Services } from "./diagnose/Services";
import { isWindows } from "../platform";

type Props = { projects: Project[]; runs: Run[]; onOpen: (id: string) => void };

// --- Health -----------------------------------------------------------------

const troubles = (report: DoctorReport) =>
  report.checks.filter((c) => c.state === "fail" || c.state === "warn" || c.state === "unknown");

const forAgent = (project: Project, report: DoctorReport) =>
  [
    `Fix the setup problems in my project ${project.name}.`,
    "",
    ...troubles(report).map(
      (c) => `- ${c.label} (${c.state}): ${c.summary}${c.fix_preview ? ` Suggested: ${c.fix_preview}` : ""}`,
    ),
    "",
    "Explain each cause before changing anything.",
  ].join("\n");

function Health({ projects, onOpen }: Props) {
  const list = workable(projects);
  const [version, setVersion] = useState(0);
  const reports = useEach(
    "health",
    list,
    (p) => call<DoctorReport>("project_doctor", { path: p.root }),
    version,
    60,
  );
  const [report, setReport] = useState<string | null>(null);
  const checked = list.filter((p) => reports.found[p.id]);
  const unwell = checked.filter((p) => troubles(reports.found[p.id]!).length > 0);
  const ordered = [...unwell, ...checked.filter((p) => !unwell.includes(p))];
  const counted = (state: "fail" | "warn" | "unknown") =>
    checked.reduce((sum, p) => sum + reports.found[p.id]!.checks.filter((c) => c.state === state).length, 0);

  return (
    <>
      <Toolbar
        figures={[
          { label: "Problems", value: counted("fail"), tone: counted("fail") ? "bad" : undefined },
          { label: "Warnings", value: counted("warn"), tone: counted("warn") ? "warn" : undefined },
          { label: "Not checked", value: counted("unknown") },
          { label: "Healthy projects", value: checked.length - unwell.length, tone: "good" },
        ]}
      >
        <button
          type="button"
          className="button primary"
          disabled={reports.reading}
          onClick={() => setVersion((v) => v + 1)}
        >
          <RotateCw size={15} /> Check all again
        </button>
      </Toolbar>
      {reports.reading && <Progress label="Checked" {...reports.progress} />}
      <Unread count={reports.failed} />
      <Rows>
        {ordered.map((project) => {
          const result = reports.found[project.id]!;
          const bad = troubles(result);
          const failed = bad.filter((c) => c.state === "fail").length;
          const unknown = bad.filter((c) => c.state === "unknown").length;
          return (
            <Row
              key={project.id}
              project={project}
              onOpen={onOpen}
              note={
                <span className="row-state">
                  <StateIcon tone={failed ? "bad" : bad.length ? "warn" : "good"} size={16} />
                  {bad.length
                    ? [
                        failed && plural(failed, "problem"),
                        bad.length - failed - unknown && plural(bad.length - failed - unknown, "warning"),
                        unknown && `${unknown} not checked`,
                      ]
                        .filter(Boolean)
                        .join(", ")
                    : "Healthy"}
                </span>
              }
              actions={
                bad.length > 0 && (
                  <button
                    type="button"
                    className="button small"
                    onClick={() => setReport(forAgent(project, result))}
                  >
                    <Bot size={14} /> Copy for agent
                  </button>
                )
              }
            >
              {bad.length > 0 && (
                <ul className="sub-list">
                  {bad.map((check) => (
                    <li key={check.id}>
                      <strong>{check.label}</strong>
                      <span className="muted">
                        {check.summary}
                        {check.fix_preview ? ` ${check.fix_preview}` : ""}
                      </span>
                    </li>
                  ))}
                </ul>
              )}
            </Row>
          );
        })}
      </Rows>
      {report !== null && (
        <TextDialog
          title="For your coding agent"
          intro="The checks that did not pass, ready to paste."
          load={async () => report}
          onClose={() => setReport(null)}
        />
      )}
    </>
  );
}

// --- Ports ------------------------------------------------------------------

/** Windows gives its own services high ports too, and they are not development servers. */
const isSystem = (port: ListeningPort) =>
  isWindows && (!port.process || /^(svchost|lsass|services|wininit|spoolsv)\.exe$/i.test(port.process));

/** The project a listening process belongs to: one Kazorbit started, or by its folder. */
function ownerOf(port: ListeningPort, projects: Project[], runs: Run[]) {
  const run = runs.find((r) =>
    r.services.some((s) => s.pid !== null && (s.pid === port.pid || s.pid === port.group)),
  );
  if (run) return { project: projects.find((p) => p.id === run.project_id), managed: true };
  const inside = projects
    .filter((p) => port.cwd === p.root || port.cwd?.startsWith(p.root + (isWindows ? "\\" : "/")))
    .sort((a, b) => b.root.length - a.root.length);
  return { project: inside[0], managed: false };
}

function Ports({ projects, all: library, runs, onOpen }: Props & { all: Project[] }) {
  const { ask, attempt, fail } = useUi();
  const [ports, setPorts] = useState<ListeningPort[] | null>(null);
  const [system, setSystem] = useState(false);
  // Said once, not again every few seconds while it keeps failing.
  const failing = useRef(false);
  const [unread, setUnread] = useState("");
  const read = useCallback(
    () =>
      call<ListeningPort[]>("ports")
        .then((found) => {
          failing.current = false;
          setUnread("");
          setPorts(found);
        })
        .catch((e) => {
          if (!failing.current) fail(e, "Could not read the ports");
          setUnread(errorText(e, "Try again"));
          failing.current = true;
        }),
    [fail],
  );
  useEffect(() => {
    void read();
    const timer = window.setInterval(() => void read(), 4000);
    return () => window.clearInterval(timer);
  }, [read]);

  const stop = async (item: ListeningPort, project: Project | undefined) => {
    const sure = await ask({
      title: `Stop what is on port ${item.port}?`,
      body: `${item.command || item.process}${project ? `\nFrom ${project.name}` : ""}\n\n${isWindows ? "The process is ended at once" : "The process is asked to end"}. Unsaved work in it may be lost.`,
      confirm: "Stop process",
      danger: true,
    });
    if (sure === null) return;
    await attempt(() => call("stop_listener", { port: item.port, pid: item.pid }), "Could not stop it");
    window.setTimeout(() => void read(), 600);
  };

  // Owners are looked up in the whole library, so a narrower scope cannot misname one.
  const owned = (ports ?? []).map((item) => ({ item, ...ownerOf(item, library, runs) }));
  const narrowed = projects.length < library.length;
  const inScope = new Set(projects.map((p) => p.id));
  // Development servers: ones from a project, or ordinary high ports of your own.
  const shown = owned.filter(({ item, project }) => {
    if (narrowed) return !!project && inScope.has(project.id);
    return system || !!project || (item.pid !== null && !item.own && item.port >= 1024 && !isSystem(item));
  });
  shown.sort((a, b) => Number(!!b.project) - Number(!!a.project) || a.item.port - b.item.port);

  return (
    <>
      <Toolbar
        figures={[
          { label: "Listening", value: ports === null ? "…" : shown.length },
          { label: "Open to your network", value: shown.filter((s) => s.item.exposed).length },
        ]}
      >
        {!narrowed && (
          <label className="check">
            <input type="checkbox" checked={system} onChange={(e) => setSystem(e.target.checked)} /> Show
            system ports
          </label>
        )}
      </Toolbar>
      {unread && <ReadError what="Could not read the ports" error={unread} retry={() => void read()} />}
      {ports === null && !unread && <p role="status">Reading ports</p>}
      {ports !== null && shown.length === 0 && (
        <Clear title="Nothing is listening">
          {narrowed
            ? "No process from the projects in this scope is holding a port."
            : "No development server of yours is holding a port right now."}
        </Clear>
      )}
      <ul className="tool-rows ports">
        {shown.map(({ item, project, managed }) => (
          <li className="tool-row" key={item.port}>
            <div className="row-line">
              <strong className="figure mono">{item.port}</strong>
              <div className="port-what">
                <span>
                  {project ? (
                    <button type="button" className="text-button strong" onClick={() => onOpen(project.id)}>
                      {project.name}
                    </button>
                  ) : (
                    <strong>{item.own ? "Kazorbit" : item.process || "Another user's process"}</strong>
                  )}
                  {item.exposed && <em className="port-tag">open to your network</em>}
                </span>
                <code>
                  {item.command ||
                    (item.pid === null ? "Run by another user or the system" : `Process ${item.pid}`)}
                </code>
              </div>
              <span className="row-actions">
                <button
                  type="button"
                  className="icon-button"
                  aria-label={`Open port ${item.port} in the browser`}
                  title="Open in browser"
                  onClick={() =>
                    void attempt(
                      () => call("open_url", { url: `http://localhost:${item.port}` }),
                      "Could not open it",
                    )
                  }
                >
                  <ExternalLink size={15} />
                </button>
                {managed && project ? (
                  <button type="button" className="button small" onClick={() => onOpen(project.id)}>
                    Manage
                  </button>
                ) : (
                  <button
                    type="button"
                    className="button small"
                    disabled={item.pid === null || item.own}
                    onClick={() => void stop(item, project)}
                  >
                    <Square size={13} /> Stop
                  </button>
                )}
              </span>
            </div>
          </li>
        ))}
      </ul>
    </>
  );
}

// --- Environment files ------------------------------------------------------

const FIXES = {
  create: (where: string) => `Make ${where}.env as a copy of the example.`,
  "add-missing": (where: string) => `Add the missing names to ${where}.env, without values.`,
  document: (where: string) => `Add these names to ${where}'s example file, without their values.`,
  ignore: (where: string) => `Add .env to ${where}.gitignore.`,
} as const;

function Environment({ projects, onOpen }: Props) {
  const { ask, attempt } = useUi();
  const list = workable(projects);
  const [version, setVersion] = useState(0);
  const env = useEach(
    "environment",
    list,
    (p) => call<EnvFolder[]>("environment", { projectId: p.id }),
    version,
  );
  const shown = list.filter((p) => (env.found[p.id]?.length ?? 0) > 0);

  const fix = async (project: Project, folder: string, kind: keyof typeof FIXES) => {
    const sure = await ask({
      title: `Change ${project.name}?`,
      body: FIXES[kind](folder ? `${folder}/` : ""),
      confirm: "Change file",
    });
    if (sure === null) return;
    await attempt(
      () => call("fix_environment", { projectId: project.id, folder, fix: kind }),
      "The file could not be changed",
      "Done",
    );
    void rescanProject(project.id);
    setVersion((v) => v + 1);
  };

  return (
    <>
      <Runtimes projects={projects} onOpen={onOpen} />
      <div className="section-title">
        <h3>Environment files</h3>
      </div>
      {env.reading && <Progress label="Read" {...env.progress} />}
      <Unread count={env.failed} />
      {!env.reading && !env.failed && shown.length === 0 && (
        <Clear title="No environment files">
          None of the {plural(list.length, "project")} here has a .env or an example of one.
        </Clear>
      )}
      <Rows>
        {shown.map((project) => (
          <Row key={project.id} project={project} onOpen={onOpen}>
            <ul className="sub-list env">
              {env.found[project.id]!.map((entry) => {
                const fine =
                  entry.has_env &&
                  !entry.missing.length &&
                  !entry.undocumented.length &&
                  !entry.exposed &&
                  !entry.unreadable.length;
                return (
                  <li key={entry.folder}>
                    <code>{entry.folder || "Project folder"}</code>
                    <span className="muted">
                      {!entry.has_env && "No .env yet. "}
                      {entry.missing.length > 0 && `Missing: ${entry.missing.join(", ")}. `}
                      {entry.undocumented.length > 0 &&
                        `Not in the example: ${entry.undocumented.join(", ")}. `}
                      {entry.unreadable.length > 0 &&
                        `${entry.unreadable.join(" and ")} could not be read as text, so it is not compared. `}
                      {entry.tracked ? (
                        <b className="tone-bad">
                          Git tracks .env. Run git rm --cached .env, commit, and change any secrets it
                          held.{" "}
                        </b>
                      ) : (
                        entry.exposed && <b className="tone-bad">Git does not ignore .env. </b>
                      )}
                      {fine && "Matches its example."}
                    </span>
                    <span className="row-actions">
                      {!entry.has_env && entry.example && (
                        <button
                          type="button"
                          className="button small"
                          onClick={() => void fix(project, entry.folder, "create")}
                        >
                          Create .env
                        </button>
                      )}
                      {entry.missing.length > 0 && (
                        <button
                          type="button"
                          className="button small"
                          onClick={() => void fix(project, entry.folder, "add-missing")}
                        >
                          Add missing
                        </button>
                      )}
                      {entry.undocumented.length > 0 && (
                        <button
                          type="button"
                          className="button small"
                          onClick={() => void fix(project, entry.folder, "document")}
                        >
                          Add to example
                        </button>
                      )}
                      {entry.exposed && !entry.tracked && (
                        <button
                          type="button"
                          className="button small"
                          onClick={() => void fix(project, entry.folder, "ignore")}
                        >
                          Ignore .env
                        </button>
                      )}
                    </span>
                  </li>
                );
              })}
            </ul>
          </Row>
        ))}
      </Rows>
    </>
  );
}

export function Diagnose({ tab, all, ...props }: Props & { tab: string; all: Project[] }) {
  if (tab === "ports")
    return (
      <>
        <Ports {...props} all={all} />
        <Services projects={props.projects} onOpen={props.onOpen} />
      </>
    );
  if (tab === "environment") return <Environment {...props} />;
  if (tab === "security") return <Security projects={props.projects} onOpen={props.onOpen} />;
  return <Health {...props} />;
}
