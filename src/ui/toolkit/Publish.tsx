/** Release readiness, documentation and export. */
import { rescanProject } from "../attentionStore";
import { useState } from "react";
import { FileText, RotateCw } from "lucide-react";
import { call } from "../api";
import { baseName } from "../format";
import { StateIcon, useUi } from "../common";
import { TextDialog } from "../TextDialog";
import type { Project, ReleaseReport } from "../types";
import { Progress, Row, Rows, Toolbar, Unread, plural, useEach, workable } from "./parts";
import { Export } from "./publish/Export";

type Props = { projects: Project[]; onOpen: (id: string) => void };

/** What stands between a project and review, including what could not be checked. */
const open = (report: ReleaseReport) =>
  report.findings.filter((f) =>
    f.id === "potential-secrets"
      ? f.state === "invalid"
      : f.state === "missing" || f.state === "invalid" || f.state === "not-checked",
  );

function useReports(projects: Project[]) {
  const [version, setVersion] = useState(0);
  const reports = useEach(
    "release",
    projects,
    (p) => call<ReleaseReport>("release_readiness", { path: p.root }),
    version,
  );
  return { ...reports, again: () => setVersion((v) => v + 1) };
}

/** Writes one of the starting files, after showing what goes in it. */
function useAddFile(after: () => void) {
  const { ask, attempt } = useUi();
  return async (project: Project, path: string, content: string) => {
    const preview = content.length > 900 ? `${content.slice(0, 900)}\n…` : content;
    const sure = await ask({
      title: `Add ${path} to ${project.name}?`,
      body: `A starting point for you to edit:\n\n${preview}`,
      confirm: "Add file",
    });
    if (sure === null) return;
    await attempt(
      () => call("add_starting_file", { projectId: project.id, path }),
      "The file could not be added",
      `Added ${path}`,
    );
    void rescanProject(project.id);
    after();
  };
}

function Readiness({ projects, onOpen }: Props) {
  const list = workable(projects);
  const reports = useReports(list);
  const add = useAddFile(reports.again);
  const checked = list.filter((p) => reports.found[p.id]);
  checked.sort((a, b) => open(reports.found[a.id]!).length - open(reports.found[b.id]!).length);

  return (
    <>
      <Toolbar
        figures={[
          {
            label: "Ready for review",
            value: checked.filter((p) => !open(reports.found[p.id]!).length).length,
            tone: "good",
          },
          {
            label: "With items to go",
            value: checked.filter((p) => open(reports.found[p.id]!).length).length,
          },
        ]}
      >
        <button type="button" className="button" disabled={reports.reading} onClick={reports.again}>
          <RotateCw size={15} /> Check again
        </button>
      </Toolbar>
      {reports.reading && <Progress label="Checked" {...reports.progress} />}
      <Unread count={reports.failed} />
      <Rows>
        {checked.map((project) => {
          const report = reports.found[project.id]!;
          const left = open(report);
          return (
            <Row
              key={project.id}
              project={project}
              onOpen={onOpen}
              note={
                <span className="row-state">
                  <StateIcon tone={left.length ? "warn" : "good"} size={16} />
                  {left.length ? `${plural(left.length, "item")} to go` : "Ready for review"}
                </span>
              }
              actions={report.templates.map((template) => (
                <button
                  key={template.path}
                  type="button"
                  className="button small"
                  onClick={() => void add(project, template.path, template.content)}
                >
                  Add {baseName(template.path)}
                </button>
              ))}
            >
              {left.length > 0 && (
                <details className="result">
                  <summary>What is left</summary>
                  <ul className="sub-list">
                    {left.map((finding) => (
                      <li key={finding.id}>
                        <strong>{finding.label}</strong>
                        <span className="muted">{finding.summary}</span>
                      </li>
                    ))}
                  </ul>
                </details>
              )}
            </Row>
          );
        })}
      </Rows>
    </>
  );
}

function Documents({ projects, onOpen }: Props) {
  const list = workable(projects);
  const reports = useReports(list);
  const add = useAddFile(reports.again);
  const [dialog, setDialog] = useState<{ project: Project; kind: "handover" | "docs" } | null>(null);

  const load = async () => {
    const facts = await call<string>("handover_report", { projectId: dialog!.project.id });
    if (dialog!.kind === "handover") return facts;
    return `Write or update the documentation for my project ${dialog!.project.name}: what it is, how to set it up, how to run it and what is left to do. Read the code to check each statement, and do not invent features.\n\nWhat Kazorbit knows about it:\n\n${facts}`;
  };

  return (
    <>
      <Toolbar
        figures={[
          {
            label: "With a README",
            value: list.filter(
              (p) =>
                reports.found[p.id] && !reports.found[p.id]!.templates.some((t) => t.path === "README.md"),
            ).length,
          },
          {
            label: "Without one",
            value: list.filter((p) => reports.found[p.id]?.templates.some((t) => t.path === "README.md"))
              .length,
          },
        ]}
      />
      <Unread count={reports.failed} />
      <Rows>
        {list.map((project) => {
          const readme = reports.found[project.id]?.templates.find((t) => t.path === "README.md");
          return (
            <Row
              key={project.id}
              project={project}
              onOpen={onOpen}
              note={reports.found[project.id] ? (readme ? "No README" : "Has a README") : ""}
              actions={
                <>
                  {readme && (
                    <button
                      type="button"
                      className="button small"
                      onClick={() => void add(project, readme.path, readme.content)}
                    >
                      Start a README
                    </button>
                  )}
                  <button
                    type="button"
                    className="button small"
                    onClick={() => setDialog({ project, kind: "docs" })}
                  >
                    Docs prompt
                  </button>
                  <button
                    type="button"
                    className="button small"
                    onClick={() => setDialog({ project, kind: "handover" })}
                  >
                    <FileText size={14} /> Handover
                  </button>
                </>
              }
            />
          );
        })}
      </Rows>
      {dialog && (
        <TextDialog
          title={dialog.kind === "handover" ? "Handover report" : "Documentation prompt"}
          intro="Read it before you share it."
          load={load}
          saveAs={dialog.kind === "handover" ? `${dialog.project.name}-handover.md` : undefined}
          onClose={() => setDialog(null)}
        />
      )}
    </>
  );
}

export function Publish({ tab, ...props }: Props & { tab: string }) {
  if (tab === "documents") return <Documents {...props} />;
  if (tab === "export") return <Export {...props} />;
  return <Readiness {...props} />;
}
