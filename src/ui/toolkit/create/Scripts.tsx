/** The scripts projects declare: one at a time, or the same one across several. */
import { useState } from "react";
import { Play, Square } from "lucide-react";
import { call } from "../../api";
import { useUi } from "../../common";
import { joinCommand } from "../../format";
import { isActive } from "../../status";
import type { Project, Run, Script } from "../../types";
import { Clear, Progress, Results, Row, Rows, Toolbar, Unread, plural, useEach, workable } from "../parts";
import { runBatch, useToolkit } from "../store";

const BATCH = "Run scripts";
const scriptRun = (runs: Run[], projectId: string) =>
  runs.find((r) => r.project_id === projectId && r.kind === "script");

/** Dev servers and watchers run until stopped, so nothing can wait for them to end. */
const endless = (name: string) =>
  /^(dev|start|serve|preview|watch|runserver|run|up)( |:|$)|watch|:work( |$)/i.test(name);

/** Starts a script and waits for it to end; stopping the batch stops it. */
async function runToEnd(projectId: string, script: Script, stopped: () => boolean) {
  await call("run_script", { projectId, scriptId: script.id });
  for (;;) {
    await new Promise((done) => setTimeout(done, 700));
    const run = scriptRun(await call<Run[]>("list_runs"), projectId);
    // Another script started here since is not this one's to follow or stop.
    if (run && run.name !== script.name) return "replaced by another script";
    if (!run || !isActive(run)) {
      if (run?.state === "failed") throw run.services[0]?.message ?? run.message ?? "the script failed";
      return run?.state === "stopped" ? "stopped" : "finished";
    }
    if (stopped()) {
      await call("stop_script", { projectId });
      return "stopped";
    }
  }
}

export function Scripts({
  projects,
  runs,
  refreshRuns,
  onOpen,
}: {
  projects: Project[];
  runs: Run[];
  refreshRuns: () => void;
  onOpen: (id: string) => void;
}) {
  const { ask, attempt } = useUi();
  const busy = useToolkit().batches.some((b) => b.key === BATCH);
  const list = workable(projects);
  const scripts = useEach("scripts", list, (p) => call<Script[]>("list_scripts", { projectId: p.id }));
  const [search, setSearch] = useState("");
  const [shared, setShared] = useState("");

  const having = list.filter((p) => (scripts.found[p.id]?.length ?? 0) > 0);
  const total = having.reduce((sum, p) => sum + scripts.found[p.id]!.length, 0);
  const names = new Map<string, number>();
  for (const p of having)
    for (const name of new Set(scripts.found[p.id]!.map((s) => s.name)))
      names.set(name, (names.get(name) ?? 0) + 1);
  const common = [...names]
    .filter(([name, count]) => count > 1 && !endless(name))
    .sort((a, b) => b[1] - a[1]);
  const wanted = search.trim().toLowerCase();
  const shown = having
    .map((project) => ({
      project,
      scripts: scripts.found[project.id]!.filter((s) => s.name.toLowerCase().includes(wanted)),
    }))
    .filter((entry) => entry.scripts.length);

  const [asking, setAsking] = useState("");
  const toggle = async (project: Project, script: Script, stop: boolean) => {
    setAsking(project.id);
    await attempt(
      () =>
        stop
          ? call("stop_script", { projectId: project.id })
          : call("run_script", { projectId: project.id, scriptId: script.id }),
      stop ? "The script could not be stopped" : "The script could not start",
    );
    setAsking("");
    refreshRuns();
  };

  const runShared = async () => {
    const targets = having.filter(
      (p) =>
        scripts.found[p.id]!.some((s) => s.name === shared) && !isActive(scriptRun(runs, p.id) ?? undefined),
    );
    const chosen = (p: Project) => scripts.found[p.id]!.find((s) => s.name === shared)!;
    const sure = await ask({
      title: `Run "${shared}" in ${plural(targets.length, "project")}?`,
      body: `One after another, each waiting for the one before:\n\n${targets
        .map((p) => `${p.name}: ${joinCommand(chosen(p).executable, chosen(p).args)}`)
        .join(
          "\n",
        )}\n\nThese commands come from the projects' own files. One that does not end holds up the rest until you stop it.`,
      confirm: "Run",
    });
    if (sure === null) return;
    await runBatch(BATCH, targets, (p, stopped) => runToEnd(p.id, chosen(p), stopped), BATCH, true);
  };

  return (
    <>
      <Toolbar
        figures={[
          { label: "Scripts", value: total },
          { label: "Projects with scripts", value: having.length },
          { label: "Running", value: runs.filter((r) => r.kind === "script" && isActive(r)).length },
        ]}
      >
        <input
          type="search"
          aria-label="Find a script"
          placeholder="Find a script"
          value={search}
          onChange={(e) => setSearch(e.target.value)}
        />
        {common.length > 0 && (
          <>
            <select
              aria-label="Script to run across projects"
              value={shared}
              onChange={(e) => setShared(e.target.value)}
            >
              <option value="">Same script in several</option>
              {common.map(([name, count]) => (
                <option key={name} value={name}>
                  {name} ({count} projects)
                </option>
              ))}
            </select>
            <button
              type="button"
              className="button primary"
              disabled={!names.get(shared) || busy}
              onClick={() => void runShared()}
            >
              Run across
            </button>
          </>
        )}
      </Toolbar>
      {scripts.reading && <Progress label="Read" {...scripts.progress} />}
      <Unread count={scripts.failed} />
      <Results batches={[BATCH]} />
      {!scripts.reading && !scripts.failed && having.length === 0 && (
        <Clear title="No scripts found">
          None of the {plural(list.length, "project")} here declares scripts in its manifests.
        </Clear>
      )}
      {having.length > 0 && shown.length === 0 && <p className="muted">No script has that in its name.</p>}
      <Rows>
        {shown.map(({ project, scripts: mine }) => {
          const run = scriptRun(runs, project.id);
          const running = !!run && isActive(run);
          return (
            <Row
              key={project.id}
              project={project}
              onOpen={onOpen}
              note={run ? `${run.name}: ${run.state === "exited" ? "finished" : run.state}` : ""}
            >
              <ul className="sub-list scripts">
                {mine.map((script) => {
                  const this_one = running && run.name === script.name;
                  return (
                    <li key={script.id}>
                      <strong>{script.name}</strong>
                      <code className="muted">{joinCommand(script.executable, script.args)}</code>
                      <button
                        type="button"
                        className="button small"
                        disabled={asking === project.id || (running && !this_one)}
                        aria-label={`${this_one ? "Stop" : "Run"} ${script.name} in ${project.name}`}
                        onClick={() => void toggle(project, script, this_one)}
                      >
                        {this_one ? <Square size={13} /> : <Play size={13} />} {this_one ? "Stop" : "Run"}
                      </button>
                    </li>
                  );
                })}
              </ul>
            </Row>
          );
        })}
      </Rows>
    </>
  );
}
