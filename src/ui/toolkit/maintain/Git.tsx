/** Fetch, pull and push across projects. */
import { useEffect, useRef, useState } from "react";
import { call } from "../../api";
import { rescanProject } from "../../attentionStore";
import { useUi } from "../../common";
import { useProjectActions } from "../actions";
import { Clear, Progress, Results, Row, Rows, Toolbar, Unread, plural, useEach, workable } from "../parts";
import { latestTask, runBatch, startTask, useToolkit } from "../store";
import type { Project, SyncState } from "../../types";
import type { ListProps } from "../parts";

export function Git({ projects, onOpen }: ListProps) {
  const { run, open } = useProjectActions();
  const { tasks } = useToolkit();
  const list = workable(projects);
  const [version, setVersion] = useState(0);
  const states = useEach("git", list, (p) => call<SyncState>("git_overview", { projectId: p.id }), version);
  const readAt = useRef(0);
  useEffect(() => void (readAt.current = Date.now()), [version]);
  // Commits made elsewhere show up without asking. Glances away in quick succession share one read.
  useEffect(() => {
    let timer = 0;
    const again = () => {
      window.clearTimeout(timer);
      timer = window.setTimeout(() => setVersion((v) => v + 1), readAt.current + 5000 - Date.now());
    };
    window.addEventListener("focus", again);
    return () => {
      window.clearTimeout(timer);
      window.removeEventListener("focus", again);
    };
  }, []);
  // Only the project a task finished for has changed.
  const finished = tasks.filter(
    (t) => ["fetch", "pull", "push", "tidy"].includes(t.kind) && t.state !== "running",
  );
  const seen = useRef(new Set(finished.map((t) => t.id)));
  useEffect(() => {
    for (const task of finished) {
      if (seen.current.has(task.id)) continue;
      seen.current.add(task.id);
      const project = list.find((p) => p.id === task.project_id);
      if (project) void states.reread(project);
    }
  }, [tasks]);

  const repositories = list.filter((p) => states.found[p.id]?.repository);
  const remote = repositories.filter((p) => states.found[p.id]!.remote);
  const behind = remote.filter((p) => states.found[p.id]!.behind > 0 && states.found[p.id]!.changed === 0);

  const { ask } = useUi();
  const all = async (kind: "fetch" | "pull" | "tidy", items: Project[]) => {
    if (kind === "tidy") {
      const sure = await ask({
        title: `Tidy ${plural(items.length, "repository").replace("repositorys", "repositories")}?`,
        body: "Runs git gc in each one: it repacks the history so it takes less space. Branches, commits and your files are left as they are. Old entries that nothing points to any more, past Git's usual expiry, are removed.",
        confirm: "Tidy",
      });
      if (sure === null) return;
    }
    await runBatch(
      { fetch: "Fetch all", pull: "Pull all", tidy: "Tidy all" }[kind],
      items,
      async (project) => {
        const task = await startTask(project.id, kind);
        if (task.state === "stopped") throw "stopped";
        if (task.state === "failed") throw task.lines.at(-1) ?? task.summary;
        void rescanProject(project.id);
      },
    );
  };

  const count = (test: (s: SyncState) => boolean) =>
    repositories.filter((p) => test(states.found[p.id]!)).length;

  const describe = (s: SyncState) =>
    [
      s.branch ?? "detached",
      s.changed ? plural(s.changed, "changed file") : "clean",
      s.changed && s.filtered ? "some may only differ by a filter Kazorbit does not run" : "",
      !s.remote ? "no remote" : !s.upstream ? "branch not published" : "",
      s.ahead ? `${s.ahead} to push` : "",
      s.behind ? `${s.behind} to pull` : "",
    ]
      .filter(Boolean)
      .join(" · ");

  return (
    <>
      <Toolbar
        figures={[
          { label: "Repositories", value: repositories.length },
          { label: "With uncommitted work", value: count((s) => s.changed > 0) },
          { label: "To push", value: count((s) => s.ahead > 0) },
          { label: "To pull", value: count((s) => s.behind > 0) },
        ]}
      >
        <button
          type="button"
          className="button"
          disabled={!repositories.length}
          onClick={() => void all("tidy", repositories)}
        >
          Tidy all
        </button>
        <button
          type="button"
          className="button"
          disabled={!behind.length}
          onClick={() => void all("pull", behind)}
        >
          Pull all clean
        </button>
        <button
          type="button"
          className="button primary"
          disabled={!remote.length}
          onClick={() => void all("fetch", remote)}
        >
          Fetch all
        </button>
      </Toolbar>
      {states.reading && <Progress label="Read" {...states.progress} />}
      <Results batches={["Fetch all", "Pull all", "Tidy all"]} />
      <Unread count={states.failed} />
      {!states.reading && !states.failed && repositories.length === 0 && (
        <Clear title="No Git repositories here">
          None of the {plural(list.length, "project")} in this scope is under Git.
        </Clear>
      )}
      <Rows>
        {repositories.map((project) => {
          const s = states.found[project.id]!;
          const last = latestTask(tasks, project.id, "fetch", "pull", "push");
          const busy = last?.state === "running";
          return (
            <Row
              key={project.id}
              project={project}
              onOpen={onOpen}
              note={describe(s)}
              actions={
                <>
                  {s.changed > 0 && (
                    <button type="button" className="button small" onClick={() => open(project, "editor")}>
                      Open in editor
                    </button>
                  )}
                  {!s.remote && (
                    <button type="button" className="button small" onClick={() => open(project, "terminal")}>
                      Terminal
                    </button>
                  )}
                  {s.remote && (
                    <button
                      type="button"
                      className="button small"
                      disabled={busy}
                      onClick={() => void run(project, "fetch")}
                    >
                      Fetch
                    </button>
                  )}
                  {s.behind > 0 && (
                    <button
                      type="button"
                      className="button small"
                      disabled={busy}
                      onClick={() => void run(project, "pull")}
                    >
                      Pull
                    </button>
                  )}
                  {s.ahead > 0 && (
                    <button
                      type="button"
                      className="button small"
                      disabled={busy}
                      onClick={() => void run(project, "push")}
                    >
                      Push
                    </button>
                  )}
                </>
              }
            >
              {last?.state === "failed" && (
                <div className="result">
                  <p className="tone-bad">{last.lines.slice(-3).join("\n") || last.summary}</p>
                </div>
              )}
            </Row>
          );
        })}
      </Rows>
    </>
  );
}
