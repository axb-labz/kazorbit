/** The runtime and SDK versions projects ask for, against what this computer has. */
import { call } from "../../api";
import { StateIcon } from "../../common";
import { Clear, Progress, Row, Rows, Unread, plural, useEach, workable, type ListProps } from "../parts";

type Check = {
  tool: string;
  wanted: string;
  source: string;
  installed: string | null;
  state: "ok" | "mismatch" | "missing" | "unknown";
};
const TONE = { ok: "good", mismatch: "bad", missing: "bad", unknown: "warn" } as const;
const saying = (c: Check) =>
  c.state === "missing"
    ? "not installed"
    : c.state === "unknown"
      ? `${c.installed ?? "unknown version"}, could not be compared`
      : `${c.installed} installed`;

export function Runtimes({ projects, onOpen }: ListProps) {
  const list = workable(projects);
  const found = useEach("runtimes", list, (p) => call<Check[]>("runtime_checks", { projectId: p.id }), 0, 60);
  const shown = list.filter((p) => (found.found[p.id]?.length ?? 0) > 0);
  return (
    <>
      <div className="section-title">
        <h3>Runtimes and SDKs</h3>
      </div>
      <p className="muted">
        Compared with the versions this computer runs by default. A version manager may pick another one
        inside a project folder.
      </p>
      {found.reading && <Progress label="Read" {...found.progress} />}
      <Unread count={found.failed} />
      {!found.reading && !found.failed && shown.length === 0 && (
        <Clear title="No versions asked for">
          None of the {plural(list.length, "project")} here pins a runtime or SDK version in its files.
        </Clear>
      )}
      <Rows>
        {shown.map((project) => (
          <Row key={project.id} project={project} onOpen={onOpen}>
            <ul className="sub-list">
              {found.found[project.id]!.map((c) => (
                <li key={`${c.tool}:${c.source}`}>
                  <StateIcon tone={TONE[c.state]} size={14} />
                  <span>
                    <strong>
                      {c.tool} {c.wanted}
                    </strong>{" "}
                    <span className="muted">
                      from {c.source} · {saying(c)}
                    </span>
                  </span>
                </li>
              ))}
            </ul>
          </Row>
        ))}
      </Rows>
    </>
  );
}
