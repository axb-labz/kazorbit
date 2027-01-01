/** A project's name, workspace and folder. */
import { Plus } from "lucide-react";
import { Tile } from "../common";
import { describe } from "../format";
import { StackIcon, headline, stackLabel } from "../stacks";
import type { Project } from "../types";

/** Where the project sits, what it is called and what it is built with. */
export function ProjectHeader({
  project,
  workspace,
  onSettings,
}: {
  project: Project;
  workspace: string;
  onSettings: () => void;
}) {
  const stacks = headline(project.stacks);
  return (
    <>
      <p className="crumbs">
        <span>{workspace}</span>
        <span aria-hidden>/</span>
        <span>{project.name}</span>
      </p>
      <div className="project-head">
        <Tile name={project.name} large />
        <div>
          <h1>{project.name}</h1>
          <p>
            {stacks.length > 1 && (
              <>
                {stacks.map(stackLabel).join(" + ")}
                <span aria-hidden> · </span>
              </>
            )}
            {describe(project)}
          </p>
        </div>
      </div>
      {project.missing && (
        <p className="notice bad" role="alert">
          This folder is no longer on disk. If you moved it,{" "}
          <button type="button" className="text-button" onClick={() => onSettings()}>
            point to its new place
          </button>
          . Otherwise restore it, or remove the project from your library.
        </p>
      )}
      {stacks.length > 0 && (
        <ul className="stack-row" aria-label="Detected stack">
          {stacks.map((stack, index) => (
            <li key={stack}>
              {index > 0 && <Plus size={15} className="stack-plus" aria-hidden />}
              <StackIcon stack={stack} size={30} />
              {stackLabel(stack)}
            </li>
          ))}
        </ul>
      )}
    </>
  );
}
