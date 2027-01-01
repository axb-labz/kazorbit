/** A project's backups and disk cleanup. */
import { rescanProject } from "../attentionStore";
import { useCallback, useEffect, useState } from "react";
import { call, pickFolder } from "../api";
import {
  quarantine,
  listQuarantine,
  planSize,
  previewCleanup,
  purgeQuarantine,
  restoreQuarantined,
} from "../cleanup";
import { createStore } from "../createStore";
import { useUi } from "../common";
import { bytes, timeAgo } from "../format";
import type { CleanupPlan, Project, Quarantined } from "../types";

export function StorageTab({ project, running }: { project: Project; running: boolean }) {
  return (
    <>
      <Cleanup project={project} />
      <Backup project={project} running={running} />
    </>
  );
}

function Cleanup({ project }: { project: Project }) {
  const { ask, attempt, fail, notify } = useUi();
  const [plan, setPlan] = useState<CleanupPlan | null>(null);
  const [kept, setKept] = useState<Quarantined[]>([]);
  const [busy, setBusy] = useState(false);
  const projectId = project.id;

  const loadKept = useCallback(() => {
    listQuarantine(projectId)
      .then(setKept)
      .catch((e) => fail(e, "Could not read the quarantine folder"));
  }, [projectId, fail]);
  useEffect(loadKept, [loadKept]);

  const preview = async () => {
    setBusy(true);
    try {
      setPlan(await previewCleanup(projectId));
    } catch (e) {
      fail(e, "Could not measure this project");
    }
    setBusy(false);
  };

  const clean = async () => {
    if (!plan) return;
    const size = bytes(planSize(plan));
    const sure = await ask({
      title: `Move ${size} to quarantine?`,
      body: `${plan.items.map((i) => i.relative_path).join(", ")}\n\nThis does not free space yet. The folders stay in .kazorbit-trash inside the project until you delete them for good.`,
      confirm: "Quarantine",
    });
    if (sure === null) return;
    setBusy(true);
    try {
      notify((await quarantine(projectId, plan)).message);
    } catch (e) {
      fail(e, "The cleanup did not finish. Measure again and retry");
    }
    // Even a failed one may have moved some folders.
    setPlan(null);
    void rescanProject(projectId);
    setBusy(false);
    loadKept();
  };

  const restore = async (item: Quarantined) => {
    await attempt(() => restoreQuarantined(projectId, item.id), "Could not restore it", "Restored");
    void rescanProject(projectId);
    loadKept();
    setPlan(null);
  };
  const purge = async () => {
    // Read again: another screen may have added to it since this list was shown.
    const now = await listQuarantine(projectId).catch(() => kept);
    setKept(now);
    const sure = await ask({
      title: "Delete quarantined folders for good?",
      body: `${now.map((k) => k.relative_path).join(", ")}. This cannot be undone. They can only be recreated by installing or building again.`,
      confirm: "Delete for good",
      danger: true,
    });
    if (sure === null) return;
    setBusy(true);
    try {
      const freed = await purgeQuarantine(projectId);
      notify(`Freed ${bytes(freed)}`);
      void rescanProject(projectId);
    } catch (e) {
      fail(e, "Could not delete the quarantined folders");
    }
    setBusy(false);
    loadKept();
  };

  const total = plan ? planSize(plan) : 0;
  const skipped = plan ? [...plan.protected, ...plan.uncertain] : [];

  return (
    <section>
      <div className="section-title">
        <h3>Disk cleanup</h3>
        <button type="button" className="button small" onClick={() => void preview()} disabled={busy}>
          {busy ? "Working" : plan ? "Measure again" : "Measure"}
        </button>
      </div>
      <p className="muted">
        Only build output and installed dependencies that can be recreated. Nothing is removed until you
        confirm.
      </p>
      {plan && (
        <>
          {plan.items.length === 0 && <p>Nothing here is safe to clean.</p>}
          <ul className="plain-list">
            {plan.items.map((item) => (
              <li key={item.relative_path}>
                <span>
                  <strong className="mono">{item.relative_path}</strong>
                  <small>{item.regeneration_note}</small>
                </span>
                <em>{bytes(item.estimated_bytes)}</em>
              </li>
            ))}
          </ul>
          {plan.items.length > 0 && (
            <button type="button" className="button primary" onClick={() => void clean()} disabled={busy}>
              Quarantine {bytes(total)}
            </button>
          )}
          {skipped.length > 0 && (
            <details>
              <summary>Left alone ({skipped.length})</summary>
              <ul className="plain-list">
                {skipped.map((item) => (
                  <li key={item.relative_path}>
                    <span>
                      <strong className="mono">{item.relative_path}</strong>
                      <small>{item.reason}</small>
                    </span>
                  </li>
                ))}
              </ul>
            </details>
          )}
        </>
      )}
      {kept.length > 0 && (
        <>
          <div className="section-title">
            <h3>In quarantine</h3>
            <button
              type="button"
              className="text-button danger-text"
              disabled={busy}
              onClick={() => void purge()}
            >
              Delete all for good
            </button>
          </div>
          <ul className="plain-list">
            {kept.map((item) => (
              <li key={item.id}>
                <span>
                  <strong className="mono">{item.relative_path}</strong>
                  <small>
                    {bytes(item.bytes)} · {timeAgo(item.created_at)}
                    {item.partial && " · partly deleted"}
                  </small>
                </span>
                {!item.partial && (
                  <button
                    type="button"
                    className="button small"
                    disabled={busy}
                    onClick={() => void restore(item)}
                  >
                    Restore
                  </button>
                )}
              </li>
            ))}
          </ul>
        </>
      )}
    </section>
  );
}

type ArchiveReceipt = { verified: boolean; file_count: number };

type Operation = { id: string; projectId: string; verify: boolean };

/** Backups under way, so leaving the tab or reloading the window does not lose sight of one. */
const KEY = "kazorbit-backups";
const working = createStore<ReadonlyMap<string, Operation>>(loadWorking());
function loadWorking(): ReadonlyMap<string, Operation> {
  try {
    const saved = JSON.parse(sessionStorage.getItem(KEY) ?? "[]") as [string, Operation][];
    return new Map(saved.map(([, operation]) => [operation.id, operation]));
  } catch {
    return new Map();
  }
}
/** Kept by operation, so two on one project do not forget each other. */
function setWorking(operationId: string, operation: Operation | null) {
  const next = new Map(working.get());
  if (operation) next.set(operationId, operation);
  else next.delete(operationId);
  sessionStorage.setItem(KEY, JSON.stringify([...next]));
  working.set(next);
}
const begin = (projectId: string, verify: boolean) => {
  const id = crypto.randomUUID();
  started.add(id);
  setWorking(id, { id, projectId, verify });
  return id;
};
export const useArchiveBusy = () => working.use().size > 0;

/** Started since the window loaded, so their replies will reach us. */
const started = new Set<string>();

/** Runs a backup or restore so that quitting and reloading know about it. */
export async function trackBackup<T>(projectId: string, run: (operationId: string) => Promise<T>) {
  const operationId = begin(projectId, false);
  try {
    return await run(operationId);
  } finally {
    setWorking(operationId, null);
  }
}

/** A backup under way across a reload has nobody waiting for it: watch for its end. */
export function useArchiveWatch() {
  const { notify } = useUi();
  useEffect(() => {
    const check = async () => {
      for (const operation of working.get().values()) {
        if (started.has(operation.id)) continue;
        const now = await call("archive_progress", { operationId: operation.id }).catch(() => undefined);
        if (now !== null || !working.get().has(operation.id)) continue;
        setWorking(operation.id, null);
        notify(
          "A backup operation ended while the window was reloading. Verify the copy before relying on it",
        );
      }
    };
    void check();
    const timer = window.setInterval(() => void check(), 2000);
    return () => window.clearInterval(timer);
  }, [notify]);
}

/** A folder that must not exist yet: the user picks the parent and names it. */
function Backup({ project, running }: { project: Project; running: boolean }) {
  const { ask, fail, notify } = useUi();
  const operation = [...working.use().values()].find((o) => o.projectId === project.id) ?? null;
  const [progress, setProgress] = useState<{ done: number; total: number } | null>(null);
  const [partial, setPartial] = useState<{ parent: string; names: string[] } | null>(null);

  const id = operation?.id;
  useEffect(() => {
    setProgress(null);
    if (!id) return;
    let gone = false;
    const timer = window.setInterval(async () => {
      const now = await call<{ done: number; total: number } | null>("archive_progress", {
        operationId: id,
      }).catch(() => null);
      if (!gone && now) setProgress(now);
    }, 500);
    return () => {
      gone = true;
      window.clearInterval(timer);
    };
  }, [id]);

  const newFolder = async (pickTitle: string, suggested: string) => {
    const parent = await pickFolder(pickTitle);
    if (!parent) return null;
    const name = await ask({
      title: "Name the new folder",
      body: `It is created inside ${parent}.`,
      confirm: "Continue",
      input: { label: "Folder name", value: suggested },
    });
    return name ? `${parent.replace(/\/$/, "")}/${name}` : null;
  };

  const work = async (
    command: string,
    args: Record<string, unknown>,
    done: (r: ArchiveReceipt) => string,
  ) => {
    const operationId = begin(project.id, false);
    try {
      notify(done(await call<ArchiveReceipt>(command, { ...args, operationId })));
    } catch (e) {
      fail(e, "The backup operation failed");
    }
    setWorking(operationId, null);
  };

  const verify = async () => {
    const path = await pickFolder("Choose a Kazorbit backup folder");
    if (!path) return;
    const operationId = begin(project.id, true);
    try {
      const manifest = await call<{ files: unknown[] }>("verify_project_archive", { path, operationId });
      notify(`Backup is intact: ${manifest.files.length} files`);
    } catch (e) {
      fail(e, "The backup was not verified");
    }
    setWorking(operationId, null);
  };
  const unfinished = async () => {
    const parent = await pickFolder("Folder where the backup was going");
    if (!parent) return;
    try {
      const found = await call<string[]>("find_interrupted_archives", { parent });
      if (!found.length) return notify("No unfinished copies there");
      setPartial({ parent, names: found });
    } catch (e) {
      fail(e, "Could not look for unfinished copies");
    }
  };
  const discard = async (parent: string, name: string) => {
    const sure = await ask({
      title: "Delete this unfinished copy?",
      body: `${parent}/${name}. It is not a usable backup, and this cannot be undone.`,
      confirm: "Delete",
      danger: true,
    });
    if (sure === null) return;
    try {
      await call("discard_interrupted_archive", { parent, name });
      notify("Deleted");
      setPartial((now) => now && { ...now, names: now.names.filter((n) => n !== name) });
    } catch (e) {
      fail(e, "Could not delete it");
    }
  };

  // The date where the user is, written year first.
  const stamp = new Date().toLocaleDateString("en-CA");
  const backup = async () => {
    const slug = project.name.replace(/[^\w.-]+/g, "-");
    const destination = await newFolder("Where should the backup go?", `${slug}-backup-${stamp}`);
    if (destination) {
      await work(
        "create_project_archive",
        { id: project.id, destination },
        (r) => `Backup verified: ${r.file_count} files`,
      );
    }
  };
  const restore = async () => {
    const archive = await pickFolder("Choose a Kazorbit backup folder");
    if (!archive) return;
    const destination = await newFolder("Where should the project be restored?", `${project.name}-restored`);
    if (destination) {
      await work(
        "restore_project_archive",
        { archive, destination },
        (r) => `Restore verified: ${r.file_count} files`,
      );
    }
  };

  return (
    <section>
      <div className="section-title">
        <h3>Backup</h3>
      </div>
      <p className="muted">
        Copies the whole folder, including uncommitted work, and checks every file. The original is never
        changed. A backup is not encrypted and holds everything, <code>.env</code> files included, so keep it
        somewhere private.
      </p>
      {running && (
        <p className="notice">
          This project is running. A file that changes during the copy stops the backup, so stop it first.
        </p>
      )}
      <div className="actions">
        <button type="button" className="button" disabled={operation !== null} onClick={() => void backup()}>
          Back up project
        </button>
        <button type="button" className="button" disabled={operation !== null} onClick={() => void restore()}>
          Restore a backup
        </button>
        <button type="button" className="button" disabled={operation !== null} onClick={() => void verify()}>
          Verify a backup
        </button>
        {operation && (
          <button
            type="button"
            className="button"
            onClick={() =>
              void call("cancel_archive_operation", { operationId: operation.id }).catch((e) =>
                fail(e, "Could not cancel"),
              )
            }
          >
            Cancel
          </button>
        )}
      </div>
      {operation && (
        <p role="status">
          {operation.verify ? "Checking" : "Copying and verifying"} files.
          {progress && progress.total > 0
            ? ` ${Math.min(99, Math.floor((progress.done / progress.total) * 100))}%`
            : progress && progress.done > 0 && ` ${bytes(progress.done)} read`}
        </p>
      )}
      <button type="button" className="text-button" onClick={() => void unfinished()}>
        Find unfinished copies
      </button>
      {partial && partial.names.length > 0 && (
        <ul className="plain-list">
          {partial.names.map((name) => (
            <li key={name}>
              <span>
                <strong className="mono">{name}</strong>
                <small>{partial.parent}</small>
              </span>
              <button
                type="button"
                className="button small"
                disabled={operation !== null}
                onClick={() => void discard(partial.parent, name)}
              >
                Delete
              </button>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
