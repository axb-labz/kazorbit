/** Install, audit and update checks across projects. */
import { useState } from "react";
import { Bot } from "lucide-react";
import { call } from "../../api";
import { useUi } from "../../common";
import { TextDialog } from "../../TextDialog";
import { useProjectActions } from "../actions";
import { checkPackages } from "../routines";
import { Clear, Progress, Results, Row, Rows, Toolbar, Unread, plural, useEach, workable } from "../parts";
import { latestTask, runBatch, useToolkit } from "../store";
import type { Project, Step, Task } from "../../types";
import type { ListProps } from "../parts";

function Packages({ task }: { task: Task }) {
  return (
    <div className="result">
      <p className={task.state === "failed" ? "tone-bad" : undefined}>
        {task.state === "running" ? `Running ${task.command}` : task.summary}
      </p>
      {task.packages.length > 0 && (
        <details>
          <summary>Show {plural(task.packages.length, "package")}</summary>
          <ul className="sub-list">
            {task.packages.map((p, index) => (
              <li key={index}>
                <code>
                  {p.folder ? `${p.folder}/` : ""}
                  {p.name}
                </code>
                <span className="muted">
                  {[p.severity, p.current && p.latest ? `${p.current} → ${p.latest}` : p.current, p.note]
                    .filter(Boolean)
                    .join(" · ")}
                </span>
              </li>
            ))}
          </ul>
        </details>
      )}
    </div>
  );
}

const forAgent = (project: Project, tasks: Task[]) =>
  [
    `Update the dependencies of my project ${project.name}.`,
    ...tasks.map((task) =>
      [
        `\n## ${task.kind === "audit" ? "Known vulnerabilities" : "Newer versions"}`,
        ...task.packages.map((p) =>
          `- ${p.folder ? `${p.folder}: ` : ""}${p.name} ${[
            p.severity,
            p.current,
            p.latest && `-> ${p.latest}`,
            p.note,
          ]
            .filter(Boolean)
            .join(" ")}`.trim(),
        ),
      ].join("\n"),
    ),
    "\nUpgrade carefully: note breaking changes, run the tests, and tell me what you changed.",
  ].join("\n");

export function Dependencies({ projects, onOpen }: ListProps) {
  const { ask } = useUi();
  const { run } = useProjectActions();
  const { tasks } = useToolkit();
  const [report, setReport] = useState<string | null>(null);
  const list = workable(projects);
  // Which tools each project uses, from what installing would run.
  const uses = useEach("install-plans", list, (p) =>
    call<Step[]>("task_plan", { projectId: p.id, kind: "install" }),
  );
  const shown = list.filter((p) => (uses.found[p.id]?.length ?? 0) > 0);

  // Only what has been asked this session; a dash until then, never a false zero.
  const counted = (kind: "audit" | "outdated") => {
    const done = shown.map((p) => latestTask(tasks, p.id, kind)).filter((t) => t?.state === "done");
    if (!done.length) return "–";
    const total = done.reduce((sum, t) => sum + t!.packages.length, 0);
    return done.length < shown.length ? `${total} in ${done.length} of ${shown.length}` : total;
  };

  const all = async (kind: "audit" | "outdated") => {
    const sure = await ask({
      title:
        kind === "audit" ? "Check every project for vulnerabilities?" : "Check every project for updates?",
      body: "The package manager sends your package names and versions to its registry (npm, Packagist, crates.io). Kazorbit sends nothing itself.",
      confirm: "Check",
    });
    if (sure === null) return;
    await runBatch(kind === "audit" ? "Vulnerability check" : "Update check", shown, async (project) => {
      const found = await checkPackages(project, kind);
      return found && { note: found.note, warn: found.worth };
    });
  };

  return (
    <>
      <Toolbar
        figures={[
          { label: "With dependencies", value: shown.length },
          {
            label: "Vulnerable packages",
            value: counted("audit"),
            tone: Number.parseInt(String(counted("audit"))) > 0 ? "bad" : undefined,
          },
          { label: "Updates available", value: counted("outdated") },
        ]}
      >
        <button
          type="button"
          className="button"
          disabled={!shown.length}
          onClick={() => void all("outdated")}
        >
          Check all for updates
        </button>
        <button
          type="button"
          className="button primary"
          disabled={!shown.length}
          onClick={() => void all("audit")}
        >
          Audit all
        </button>
      </Toolbar>
      {uses.reading && <Progress label="Read" {...uses.progress} />}
      <Results batches={["Vulnerability check", "Update check"]} />
      <Unread count={uses.failed} />
      {!uses.reading && !uses.failed && shown.length === 0 && (
        <Clear title="No dependencies to work with">
          None of the {plural(list.length, "project")} here has a manifest with a package manager Kazorbit can
          run.
        </Clear>
      )}
      <Rows>
        {shown.map((project) => {
          const results = (["audit", "outdated", "install"] as const)
            .map((kind) => latestTask(tasks, project.id, kind))
            .filter((t): t is Task => !!t);
          const busy = results.some((t) => t.state === "running");
          const useful = results.filter((t) => t.kind !== "install" && t.packages.length > 0);
          return (
            <Row
              key={project.id}
              project={project}
              onOpen={onOpen}
              note={[...new Set(uses.found[project.id]!.map((s) => s.command.split(" ")[0]))].join(", ")}
              actions={
                <>
                  {useful.length > 0 && (
                    <button
                      type="button"
                      className="button small"
                      onClick={() => setReport(forAgent(project, useful))}
                    >
                      <Bot size={14} /> Copy for agent
                    </button>
                  )}
                  {(["install", "audit", "outdated"] as const).map((kind) => (
                    <button
                      key={kind}
                      type="button"
                      className="button small"
                      disabled={busy}
                      onClick={() => void run(project, kind)}
                    >
                      {{ install: "Install", audit: "Audit", outdated: "Check updates" }[kind]}
                    </button>
                  ))}
                </>
              }
            >
              {results.map((task) => (
                <Packages key={task.id} task={task} />
              ))}
            </Row>
          );
        })}
      </Rows>
      {report !== null && (
        <TextDialog
          title="For your coding agent"
          intro="The packages found, ready to paste."
          load={async () => report}
          onClose={() => setReport(null)}
        />
      )}
    </>
  );
}
