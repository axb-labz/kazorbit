/** Everything running, project by project. */
import { useEffect, useState } from "react";
import { ExternalLink, FolderOpen, RotateCw, Search, Square, Unlink } from "lucide-react";
import { call } from "./api";
import { Dot, Logo, Tile, Tone, useUi } from "./common";
import { CopyForAgent } from "./CopyForAgent";
import { serviceName } from "./format";
import { usePrefs } from "./prefs";
import { addressOf, isUp } from "./services";
import { isActive, serviceTone, statusWord, stopFailureText } from "./status";
import { CopyLog, LogView } from "./tabs/Logs";
import type { Project, Run, ServiceProfile, ServiceSpec, ServiceState } from "./types";

type Group = { project: Project; runs: Run[] };
type Row = { key: string; run: Run; service: ServiceState };

const rowsOf = (runs: Run[]): Row[] =>
  runs.flatMap((run) => run.services.map((service) => ({ key: `${run.kind}:${service.id}`, run, service })));
const nameOf = ({ run, service }: Row) => (run.kind === "script" ? run.name : serviceName(service.id));
const count = (n: number, word: string) => `${n} ${word}${n === 1 ? "" : "s"}`;

/** The one thing to know about a project's runs. */
function headline(runs: Run[]): { tone: Tone; text: string } {
  const tones = rowsOf(runs).map((r) => serviceTone(r.service));
  const up = rowsOf(runs).filter((r) => isUp(r.service)).length;
  if (tones.includes("bad")) return { tone: "bad", text: up ? `Failed, ${up} still running` : "Failed" };
  if (tones.includes("warn")) return { tone: "warn", text: "A stop command failed" };
  if (tones.includes("busy")) return { tone: "busy", text: "Working" };
  if (up) return { tone: "good", text: `${count(up, "service")} running` };
  return { tone: "idle", text: "Stopped" };
}

export function Running({
  projects,
  runs,
  onOpen,
  onLibrary,
  refreshRuns,
}: {
  projects: Project[];
  runs: Run[];
  onOpen: (id: string) => void;
  onLibrary: () => void;
  refreshRuns: () => void;
}) {
  const { ask, attempt, fail } = useUi();
  const { confirmStop } = usePrefs();
  const [chosenProject, setChosenProject] = useState("");
  const [chosenRow, setChosenRow] = useState("");
  const [filter, setFilter] = useState("");
  const [busy, setBusy] = useState(false);

  const groups: Group[] = projects
    .map((project) => ({ project, runs: runs.filter((r) => r.project_id === project.id) }))
    .filter((g) => g.runs.length > 0);
  const live = groups.filter((g) => g.runs.some(isActive));
  const ended = groups.filter((g) => !g.runs.some(isActive));
  const current = groups.find((g) => g.project.id === chosenProject) ?? live[0] ?? ended[0];

  // A run names its ports; only the saved profile knows the rest.
  const [specs, setSpecs] = useState<Record<string, ServiceSpec[]>>({});
  // A restart can pick up an edited profile without ever looking stopped.
  const [restarts, setRestarts] = useState(0);
  // Read again when another profile starts, not only when a project appears.
  const ids = groups
    .map((g) => {
      const run = g.runs.find((r) => r.kind === "profile");
      return `${g.project.id}:${run?.profile_id}:${run && isActive(run)}`;
    })
    .join();
  useEffect(() => {
    for (const { project, runs } of groups) {
      const run = runs.find((r) => r.kind === "profile");
      if (!run) continue;
      call<ServiceProfile[]>("list_service_profiles", { projectId: project.id })
        .then((profiles) => {
          const services = profiles.find((p) => p.id === run.profile_id)?.services ?? [];
          setSpecs((all) => ({ ...all, [project.id]: services }));
        })
        .catch(() => undefined);
    }
  }, [ids, restarts]);

  const act = async (command: string, args: Record<string, unknown>) => {
    setBusy(true);
    await attempt(async () => {
      const failure = stopFailureText(await call<Run | null>(command, args));
      if (failure && !command.startsWith("restart")) fail(failure, "A stop command failed");
    }, "That did not work");
    setBusy(false);
    if (command.startsWith("restart")) setRestarts((n) => n + 1);
    refreshRuns();
  };
  const stopRun = (run: Run) =>
    act(run.kind === "script" ? "stop_script" : "stop_service_profile", { projectId: run.project_id });
  const stopProject = async ({ project, runs }: Group) => {
    if (confirmStop) {
      const sure = await ask({ title: `Stop ${project.name}?`, confirm: "Stop" });
      if (sure === null) return;
    }
    for (const run of runs.filter(isActive)) await stopRun(run);
  };
  const stopEverything = async () => {
    const sure = await ask({
      title: "Stop everything?",
      body: `This stops what Kazorbit is running in ${count(live.length, "project")}.`,
      confirm: "Stop everything",
      danger: true,
    });
    if (sure === null) return;
    await Promise.all(live.flatMap((g) => g.runs.filter(isActive)).map(stopRun));
  };

  if (!current) {
    return (
      <main className="empty">
        <Logo size={88} />
        <h2>Nothing is running</h2>
        <p>Start a project and it shows up here, with its services and output.</p>
        <button type="button" className="button primary" onClick={onLibrary}>
          Go to Library
        </button>
      </main>
    );
  }

  const rows = rowsOf(current.runs);
  const row =
    rows.find((r) => r.key === chosenRow) ?? rows.find((r) => serviceTone(r.service) === "bad") ?? rows[0];
  const services = specs[current.project.id] ?? [];
  const profileRun = current.runs.find((r) => r.kind === "profile");
  const urls = [
    ...new Set(
      rows.flatMap(({ run, service }) => {
        const spec = run.kind === "profile" ? services.find((s) => s.id === service.id) : undefined;
        const url = spec && service.state === "running" ? addressOf(spec) : null;
        return url ? [url] : [];
      }),
    ),
  ];
  const summary = headline(current.runs);
  const active = current.runs.some(isActive);
  const liveServices = live.flatMap((g) => rowsOf(g.runs)).filter((r) => isUp(r.service)).length;

  const list = (title: string, items: Group[]) =>
    items.length > 0 && (
      <section>
        <h3>{title}</h3>
        <ul>
          {items.map((group) => {
            const state = headline(group.runs);
            const selected = group.project.id === current.project.id;
            return (
              <li key={group.project.id}>
                <button
                  type="button"
                  className={selected ? "run-item selected" : "run-item"}
                  aria-current={selected}
                  onClick={() => {
                    setChosenProject(group.project.id);
                    setChosenRow("");
                  }}
                >
                  <Tile name={group.project.name} />
                  <span>
                    <strong>{group.project.name}</strong>
                    <small>{state.text}</small>
                  </span>
                  <Dot tone={state.tone} />
                </button>
              </li>
            );
          })}
        </ul>
      </section>
    );

  return (
    <main className="running">
      <aside aria-label="Running projects">
        <div className="run-total">
          <span>
            {live.length ? (
              <>
                <b>{count(live.length, "project")}</b> · <b>{count(liveServices, "service")}</b>
              </>
            ) : (
              "Nothing is running"
            )}
          </span>
          {live.length > 1 && (
            <button type="button" className="button small" onClick={() => void stopEverything()}>
              Stop all
            </button>
          )}
        </div>
        <div className="run-list">
          {list("Running", live)}
          {list("Stopped", ended)}
        </div>
      </aside>

      <section className="run-detail" aria-label={current.project.name}>
        <header>
          <div>
            <h2>{current.project.name}</h2>
            <p className={`tone-${summary.tone}`}>{summary.text}</p>
          </div>
          <div className="actions">
            {urls.map((url) => (
              <button
                key={url}
                type="button"
                className="button small"
                onClick={() => void attempt(() => call("open_url", { url }), "Could not open the address")}
              >
                {url.replace(/^https?:\/\//, "")} <ExternalLink size={13} />
              </button>
            ))}
            <button type="button" className="button small" onClick={() => onOpen(current.project.id)}>
              <FolderOpen size={14} /> Open project
            </button>
            {profileRun?.profile_id && isActive(profileRun) && (
              <button
                type="button"
                className="button small"
                disabled={busy}
                onClick={() => void act("restart_service_profile", { profileId: profileRun.profile_id })}
              >
                <RotateCw size={14} /> Restart
              </button>
            )}
            <button
              type="button"
              className="button small"
              disabled={!active}
              onClick={() => void stopProject(current)}
            >
              <Square size={13} /> Stop
            </button>
          </div>
        </header>

        <ul className="run-services" aria-label="Services">
          {rows.map((r) => {
            const { run, service, key } = r;
            const spec = run.kind === "profile" ? services.find((s) => s.id === service.id) : undefined;
            const up = isUp(service);
            const canStop = up || (!!spec?.background && service.state === "failed");
            const stuck = service.health === "stop-failed" && service.state === "running";
            const args = { projectId: run.project_id, serviceId: service.id };
            const name = nameOf(r);
            return (
              <li key={key} className={key === row?.key ? "selected" : undefined}>
                <button
                  type="button"
                  className="run-service-name"
                  aria-pressed={key === row?.key}
                  onClick={() => setChosenRow(key)}
                >
                  <Dot tone={serviceTone(service)} />
                  <strong>{name}</strong>
                  <span>{run.kind === "script" ? "Script" : service.port ? `:${service.port}` : ""}</span>
                  <em className={`tone-${serviceTone(service)}`}>{statusWord(service)}</em>
                </button>
                {run.kind === "profile" && (
                  <button
                    type="button"
                    className="icon-button"
                    aria-label={`Restart ${service.id}`}
                    title="Restart"
                    disabled={busy || service.health === "stopping"}
                    onClick={() => void act("restart_run_service", args)}
                  >
                    <RotateCw size={14} />
                  </button>
                )}
                {stuck && (
                  <button
                    type="button"
                    className="icon-button"
                    aria-label={`Forget ${service.id}`}
                    title="Stop tracking it and leave it running"
                    onClick={() => void act("release_service", args)}
                  >
                    <Unlink size={14} />
                  </button>
                )}
                <button
                  type="button"
                  className="icon-button"
                  aria-label={`Stop ${service.id}`}
                  title="Stop"
                  disabled={!canStop || service.health === "stopping"}
                  onClick={() => void (run.kind === "script" ? stopRun(run) : act("stop_run_service", args))}
                >
                  <Square size={13} />
                </button>
              </li>
            );
          })}
        </ul>

        {row && (
          <div className="run-output">
            <div className="run-output-head">
              <h3>{nameOf(row)} output</h3>
              <label className="run-filter">
                <Search size={14} aria-hidden />
                <input
                  aria-label="Filter output"
                  placeholder="Filter lines"
                  value={filter}
                  spellCheck={false}
                  onChange={(e) => setFilter(e.target.value)}
                />
              </label>
              <CopyLog lines={row.service.logs} />
              {(serviceTone(row.service) === "bad" || row.service.health === "stop-failed") && (
                <CopyForAgent
                  key={`${current.project.id}:${row.key}`}
                  projectId={current.project.id}
                  serviceId={row.service.id}
                  kind={row.run.kind}
                />
              )}
            </div>
            {row.service.message && serviceTone(row.service) !== "good" && (
              <p className={`run-message tone-${serviceTone(row.service)}`}>
                {row.service.message.replace(/^./, (c) => c.toUpperCase())}
              </p>
            )}
            <LogView
              key={`${current.project.id}:${row.key}`}
              label={nameOf(row)}
              lines={row.service.logs}
              filter={filter}
            />
          </div>
        )}
      </section>
    </main>
  );
}
