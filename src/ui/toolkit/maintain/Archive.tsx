/** Putting finished projects away, with a copy and the space back, and bringing them out again. */
import { useState } from "react";
import { call, pickFolder } from "../../api";
import { rescanProject } from "../../attentionStore";
import { listQuarantine, previewCleanup, quarantine, restoreQuarantined, planSize } from "../../cleanup";
import { useUi } from "../../common";
import { bytes, timeAgo } from "../../format";
import { canCleanUp } from "../../platform";
import { trackBackup } from "../../tabs/Storage";
import { isActive } from "../../status";
import type { Project, Quarantined, Run } from "../../types";
import { Clear, Results, Row, Rows, Toolbar, plural, useTicked, folderNames, type ListProps } from "../parts";
import { runBatch, useToolkit, whileReturning } from "../store";

const MONTH = 30 * 24 * 3600;
/** When the project was last worked on, as far as Kazorbit can tell. */
const touched = (p: Project) => Math.max(p.last_opened ?? 0, p.git.last_commit?.time ?? 0);
const quiet = (p: Project) => Date.now() / 1000 - touched(p) > 3 * MONTH;

/** Copies the project somewhere else, stopping the copy if the batch is stopped. */
async function backUp(project: Project, destination: string, stopped: () => boolean) {
  return trackBackup(project.id, async (operationId) => {
    const watch = window.setInterval(() => {
      if (stopped()) void call("cancel_archive_operation", { operationId }).catch(() => undefined);
    }, 500);
    try {
      return await call<{ file_count: number }>("create_project_archive", {
        id: project.id,
        destination,
        operationId,
      });
    } finally {
      window.clearInterval(watch);
    }
  });
}

export function Archive({ projects, onOpen, onChanged }: ListProps & { onChanged: () => void }) {
  const { ask, attempt, fail, notify } = useUi();
  const [restoring, setRestoring] = useState<string | null>(null);
  const { batches, returning } = useToolkit();
  const busy = batches.some((b) => b.key === "Archive");
  const [copy, setCopy] = useState(canCleanUp);
  const [reclaim, setReclaim] = useState(canCleanUp);
  const active = projects
    .filter((p) => p.lifecycle !== "archived" && !p.missing)
    .sort((a, b) => touched(a) - touched(b));
  const archived = projects.filter((p) => p.lifecycle === "archived");
  // Nothing is ticked until it is chosen: archiving is never the default.
  const { ticked, tick } = useTicked(
    active.map((p) => p.id),
    "",
  );
  const selected = active.filter((p) => ticked(p.id));

  const archive = async () => {
    let parent: string | null = null;
    if (copy) {
      parent = await pickFolder("Where should the backups go?");
      if (!parent) return;
    }
    const sure = await ask({
      title: `Archive ${selected.length === 1 ? selected[0]!.name : `${selected.length} projects`}?`,
      body: [
        selected.map((p) => p.name).join(", "),
        "",
        parent
          ? `1. A checked copy of each whole folder is made in ${parent}. It includes .env files and is not encrypted.`
          : "1. No backup copy is made.",
        reclaim
          ? "2. Build output and installed dependencies move to quarantine inside the project."
          : "2. The folder is left exactly as it is.",
        "3. The project is marked archived and leaves the other tools.",
        "",
        "Bring it back from this page at any time.",
      ].join("\n"),
      confirm: "Archive",
    });
    if (sure === null) return;
    const names = folderNames(selected, "backup");
    const each = async (project: Project, stopped: () => boolean) => {
      const done: string[] = [];
      const mustBeStopped = async () => {
        const runs = await call<Run[]>("list_runs");
        if (runs.some((r) => r.project_id === project.id && isActive(r)))
          throw "it is running, so stop it first";
      };
      await mustBeStopped();
      // The copy comes first: if it fails, nothing else happens to the project.
      if (parent) {
        const destination = `${parent.replace(/\/$/, "")}/${names.get(project.id)}`;
        done.push(`${(await backUp(project, destination, stopped)).file_count} files copied`);
      }
      if (stopped()) throw "stopped before it was archived";
      if (reclaim) {
        const plan = await previewCleanup(project.id);
        if (plan.items.length) {
          await quarantine(project.id, plan);
          done.push(`${bytes(planSize(plan))} quarantined`);
        }
      }
      await mustBeStopped();
      await call("set_lifecycle", { id: project.id, lifecycle: "archived" });
      void rescanProject(project.id);
      return [...done, "archived"].join(", ");
    };
    await runBatch("Archive", selected, each, "Archive", true);
    onChanged();
  };

  const putBack = async (project: Project) => {
    let held: Quarantined[] = [];
    try {
      if (canCleanUp) held = await listQuarantine(project.id);
    } catch (e) {
      return fail(e, "Could not read what is in quarantine, so nothing was changed");
    }
    if (held.length) {
      const sure = await ask({
        title: `Bring back ${project.name}?`,
        body: `${held.map((q) => q.relative_path).join(", ")} will be put back from quarantine where possible, and the project marked active.`,
        confirm: "Bring back",
      });
      if (sure === null) return;
    }
    // One folder that cannot go back, such as one since rebuilt, must not hold up the rest.
    // Newest first, so a folder quarantined twice comes back as it last was.
    const left: string[] = [];
    const back = new Set<string>();
    for (const item of [...held].sort((a, b) => b.created_at - a.created_at)) {
      if (back.has(item.relative_path)) left.push(`${item.relative_path} (an older copy)`);
      else if (item.partial) left.push(item.relative_path);
      else
        await restoreQuarantined(project.id, item.id).then(
          () => back.add(item.relative_path),
          () => left.push(item.relative_path),
        );
    }
    const done = await attempt(
      () => call("set_lifecycle", { id: project.id, lifecycle: "active" }),
      "It could not be brought back",
    );
    if (done) {
      notify(
        left.length
          ? `${project.name} is active. Still in quarantine: ${left.join(", ")}`
          : `${project.name} is active again`,
      );
      void rescanProject(project.id);
    }
    onChanged();
  };

  const fromBackup = async () => {
    const source = await pickFolder("Choose a Kazorbit backup folder");
    if (!source) return;
    const parent = await pickFolder("Restore into which folder?");
    if (!parent) return;
    const name = await ask({
      title: "Name the restored folder",
      body: `It is created inside ${parent}.`,
      confirm: "Restore",
      input: { label: "Folder name", value: "restored-project" },
    });
    if (!name) return;
    const destination = `${parent.replace(/\/$/, "")}/${name}`;
    const done = await attempt(
      () =>
        trackBackup("restore", async (operationId) => {
          setRestoring(operationId);
          await call("restore_project_archive", { archive: source, destination, operationId });
        }),
      "The backup could not be restored",
    );
    setRestoring(null);
    if (done) notify(`Restored and verified in ${destination}. Add that folder to the library to work on it`);
  };

  return (
    <>
      <Toolbar
        figures={[
          { label: "Active", value: active.length },
          { label: "Quiet for 3 months", value: active.filter(quiet).length },
          { label: "Archived", value: archived.length },
        ]}
      >
        {canCleanUp && (
          <button
            type="button"
            className="button"
            disabled={restoring !== null}
            onClick={() => void fromBackup()}
          >
            Restore a backup
          </button>
        )}
        <button
          type="button"
          className="button primary"
          disabled={!selected.length || busy}
          onClick={() => void archive()}
        >
          {selected.length ? `Archive ${plural(selected.length, "project")}` : "Archive"}
        </button>
      </Toolbar>
      {canCleanUp && (
        <div className="tool-options">
          <label className="check">
            <input type="checkbox" checked={copy} onChange={(e) => setCopy(e.target.checked)} />
            Copy each one to a backup folder first
          </label>
          <label className="check">
            <input type="checkbox" checked={reclaim} onChange={(e) => setReclaim(e.target.checked)} />
            Quarantine what can be rebuilt
          </label>
        </div>
      )}
      {restoring && (
        <p role="status">
          Restoring and checking files.{" "}
          <button
            type="button"
            className="text-button"
            onClick={() =>
              void call("cancel_archive_operation", { operationId: restoring }).catch(() => undefined)
            }
          >
            Cancel
          </button>
        </p>
      )}
      <Results batches={["Archive"]} />
      {active.length > 0 && (
        <>
          <div className="section-title">
            <h3>Active, longest quiet first</h3>
          </div>
          <Rows>
            {active.map((project) => (
              <Row
                key={project.id}
                project={project}
                onOpen={onOpen}
                checked={ticked(project.id)}
                onCheck={(next) => tick(project.id, next)}
                note={[
                  touched(project) ? `last worked on ${timeAgo(touched(project))}` : "not opened yet",
                  project.git.dirty ? "uncommitted changes" : "",
                ]
                  .filter(Boolean)
                  .join(" · ")}
              />
            ))}
          </Rows>
        </>
      )}
      <div className="section-title">
        <h3>Archived</h3>
      </div>
      {archived.length === 0 ? (
        <Clear title="Nothing is archived">
          Tick a finished project above. It keeps its place in the library and can be brought back.
        </Clear>
      ) : (
        <Rows>
          {archived.map((project) => (
            <Row
              key={project.id}
              project={project}
              onOpen={onOpen}
              note={project.missing ? "folder not found" : project.root}
              actions={
                <button
                  type="button"
                  className="button small"
                  disabled={!!project.missing || busy || returning.includes(project.id)}
                  onClick={() => void whileReturning(project.id, () => putBack(project))}
                >
                  Bring back
                </button>
              }
            />
          ))}
        </Rows>
      )}
    </>
  );
}
