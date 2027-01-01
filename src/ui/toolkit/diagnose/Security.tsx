/** Secrets left in project files, found without ever showing them. */
import { useState } from "react";
import { Bot, RotateCw } from "lucide-react";
import { call } from "../../api";
import { rescanProject } from "../../attentionStore";
import { StateIcon, useUi } from "../../common";
import { TextDialog } from "../../TextDialog";
import type { Project } from "../../types";
import { useProjectActions } from "../actions";
import {
  Clear,
  Progress,
  Row,
  Rows,
  Toolbar,
  Unread,
  plural,
  useEach,
  workable,
  type ListProps,
} from "../parts";
import { show } from "../store";

type Finding = {
  kind: "private-key" | "token" | "url-password" | "env-tracked" | "env-exposed";
  path: string;
  line: number | null;
  detail: string;
  tracked: boolean;
};
type Scan = { findings: Finding[]; scanned: number; skipped: number; truncated: boolean };

const KINDS: Record<Finding["kind"], string> = {
  "private-key": "Private key",
  token: "Access token",
  "url-password": "Password in an address",
  "env-tracked": "Environment file in Git",
  "env-exposed": "Environment file not ignored",
};
/** Already in Git, so anyone with the repository has it. */
const serious = (f: Finding) => f.tracked || f.kind === "env-tracked" || f.kind === "private-key";
const where = (f: Finding) => (f.line ? `${f.path}:${f.line}` : f.path);

const forAgent = (project: Project, findings: Finding[]) =>
  [
    `Secrets may be exposed in my project ${project.name}. Help me remove them from the code and, where Git has them, from what gets shared.`,
    "Do not print any secret value. Tell me which ones I need to revoke and replace.",
    "",
    ...findings.map(
      (f) => `- ${KINDS[f.kind]}: ${where(f)}${f.tracked ? " (tracked by Git)" : ""}. ${f.detail}`,
    ),
  ].join("\n");

export function Security({ projects, onOpen }: ListProps) {
  const { ask, attempt } = useUi();
  const { open } = useProjectActions();
  const list = workable(projects);
  const [version, setVersion] = useState(0);
  const scans = useEach(
    "security",
    list,
    (p) => call<Scan>("security_scan", { projectId: p.id }),
    version,
    300,
  );
  const [brief, setBrief] = useState<string | null>(null);
  const checked = list.filter((p) => scans.found[p.id]);
  const all = checked.flatMap((p) => scans.found[p.id]!.findings);
  const hit = checked
    .filter((p) => scans.found[p.id]!.findings.length)
    .sort(
      (a, b) =>
        scans.found[b.id]!.findings.filter(serious).length -
        scans.found[a.id]!.findings.filter(serious).length,
    );
  const files = checked.reduce((sum, p) => sum + scans.found[p.id]!.scanned, 0);
  const cut = checked.filter((p) => scans.found[p.id]!.truncated);
  const skipped = checked.reduce((sum, p) => sum + scans.found[p.id]!.skipped, 0);

  const ignore = async (project: Project, finding: Finding) => {
    const folder = finding.path.includes("/") ? finding.path.slice(0, finding.path.lastIndexOf("/")) : "";
    const sure = await ask({
      title: `Change ${project.name}?`,
      body: `Add .env to ${folder ? `${folder}/` : ""}.gitignore.`,
      confirm: "Change file",
    });
    if (sure === null) return;
    await attempt(
      () => call("fix_environment", { projectId: project.id, folder, fix: "ignore" }),
      "The file could not be changed",
      "Done",
    );
    void rescanProject(project.id);
    setVersion((v) => v + 1);
  };

  return (
    <>
      <Toolbar
        figures={[
          {
            label: "Serious",
            value: all.filter(serious).length,
            tone: all.some(serious) ? "bad" : undefined,
          },
          { label: "To look at", value: all.filter((f) => !serious(f)).length },
          { label: "Files read", value: files.toLocaleString() },
        ]}
      >
        <button type="button" className="button" onClick={() => show("maintain", "dependencies")}>
          Audit dependencies
        </button>
        <button
          type="button"
          className="button primary"
          disabled={scans.reading}
          onClick={() => setVersion((v) => v + 1)}
        >
          <RotateCw size={15} /> Scan again
        </button>
      </Toolbar>
      {scans.reading && <Progress label="Scanned" {...scans.progress} />}
      <Unread count={scans.failed} />
      {skipped > 0 && (
        <p className="tone-warn">
          {plural(skipped, "file")} too large or not permitted to be read, so not scanned.
        </p>
      )}
      {cut.length > 0 && (
        <p className="tone-warn">
          Too large to read in full, so only part was scanned: {cut.map((p) => p.name).join(", ")}.
        </p>
      )}
      {!scans.reading && !scans.failed && hit.length === 0 && (
        <Clear title={cut.length || skipped ? "Nothing found in the part that was read" : "No secrets found"}>
          Read {plural(files, "file")} in {plural(checked.length, "project")} for private keys, access tokens,
          passwords in addresses and environment files Git would share. Files over 1 MB and downloaded or
          build folders are not read, and a scan like this can miss things.
        </Clear>
      )}
      <Rows>
        {hit.map((project) => {
          const { findings } = scans.found[project.id]!;
          return (
            <Row
              key={project.id}
              project={project}
              onOpen={onOpen}
              note={
                <span className="row-state">
                  <StateIcon tone={findings.some(serious) ? "bad" : "warn"} size={16} />
                  {plural(findings.length, "finding")}
                </span>
              }
              actions={
                <>
                  <button type="button" className="button small" onClick={() => open(project, "editor")}>
                    Open in editor
                  </button>
                  <button
                    type="button"
                    className="button small"
                    onClick={() => setBrief(forAgent(project, findings))}
                  >
                    <Bot size={14} /> Copy for agent
                  </button>
                </>
              }
            >
              <ul className="sub-list">
                {findings.map((finding) => (
                  <li key={`${finding.kind}:${where(finding)}`}>
                    <strong className={serious(finding) ? "tone-bad" : undefined}>
                      {KINDS[finding.kind]}
                    </strong>
                    <span>
                      <code>{where(finding)}</code> <span className="muted">{finding.detail}</span>
                    </span>
                    {finding.kind === "env-exposed" && /(^|\/)\.env$/.test(finding.path) && (
                      <button
                        type="button"
                        className="button small"
                        onClick={() => void ignore(project, finding)}
                      >
                        Ignore .env
                      </button>
                    )}
                  </li>
                ))}
              </ul>
            </Row>
          );
        })}
      </Rows>
      {brief !== null && (
        <TextDialog
          title="For your coding agent"
          intro="Where to look, without any secret value."
          load={async () => brief}
          onClose={() => setBrief(null)}
        />
      )}
    </>
  );
}
