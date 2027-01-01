/** What would stop a saved setup from starting: missing tools, folders and clashing ports. */
import { call } from "../../api";
import { StateIcon } from "../../common";
import { Clear, Progress, Row, Rows, Unread, plural, useEach, workable, type ListProps } from "../parts";

type Note = { profile: string; service: string; level: "bad" | "warn" | "good"; detail: string };

export function Services({ projects, onOpen }: ListProps) {
  const list = workable(projects);
  const found = useEach("services", list, (p) => call<Note[]>("service_diagnostics", { projectId: p.id }));
  const shown = list.filter((p) => (found.found[p.id]?.length ?? 0) > 0);
  return (
    <>
      <div className="section-title">
        <h3>Saved services</h3>
      </div>
      {found.reading && <Progress label="Read" {...found.progress} />}
      <Unread count={found.failed} />
      {!found.reading && !found.failed && shown.length === 0 && (
        <Clear title="No saved services">
          None of the {plural(list.length, "project")} here has a saved setup. Set one up from its project
          page and it is checked here.
        </Clear>
      )}
      <Rows>
        {shown.map((project) => (
          <Row key={project.id} project={project} onOpen={onOpen}>
            <ul className="sub-list">
              {found.found[project.id]!.map((note, index) => (
                <li key={index}>
                  <StateIcon tone={note.level} size={14} />
                  <span>
                    <strong>
                      {note.profile} · {note.service}
                    </strong>{" "}
                    <span className="muted">{note.detail}</span>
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
