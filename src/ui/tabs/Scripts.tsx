/** The scripts a project declares. */
import { useCallback, useEffect, useState } from "react";
import { Play, Square } from "lucide-react";
import { errorText, call } from "../api";
import { ReadError, useUi } from "../common";
import { joinCommand } from "../format";
import { isActive } from "../status";
import type { Project, Run, Script } from "../types";

export function ScriptsTab({
  project,
  script,
  refreshRuns,
}: {
  project: Project;
  script: Run | undefined;
  refreshRuns: () => void;
}) {
  const { attempt } = useUi();
  const [scripts, setScripts] = useState<Script[] | null>(null);
  const [unread, setUnread] = useState("");
  const read = useCallback(() => {
    call<Script[]>("list_scripts", { projectId: project.id })
      .then((found) => {
        setScripts(found);
        setUnread("");
      })
      .catch((e) => setUnread(errorText(e, "Try again")));
  }, [project.id]);
  useEffect(read, [read]);

  const start = async (item: Script) => {
    await attempt(
      () => call("run_script", { projectId: project.id, scriptId: item.id }),
      "The script could not start",
    );
    refreshRuns();
  };
  const stop = async () => {
    await attempt(() => call("stop_script", { projectId: project.id }), "The script could not be stopped");
    refreshRuns();
  };

  if (unread) return <ReadError what="Could not read the project scripts" error={unread} retry={read} />;
  if (!scripts) return <p className="muted">Reading scripts.</p>;
  if (!scripts.length) return <p className="muted">No scripts found in this project's manifests.</p>;
  return (
    <>
      {script && (
        <p className="notice" role="status">
          {script.name}: {script.state === "exited" ? "finished" : script.state}
          {script.message ? `. ${script.message}` : ""}
        </p>
      )}
      <ul className="script-list">
        {scripts.map((item) => {
          const running = script?.name === item.name && isActive(script);
          return (
            <li key={item.id}>
              <div>
                <strong>{item.name}</strong>
                <code>{joinCommand(item.executable, item.args)}</code>
              </div>
              <small>{item.source}</small>
              <button
                type="button"
                className="button small"
                aria-label={running ? `Stop ${item.name}` : `Run ${item.name}`}
                disabled={!running && isActive(script)}
                onClick={() => void (running ? stop() : start(item))}
              >
                {running ? <Square size={13} /> : <Play size={13} />} {running ? "Stop" : "Run"}
              </button>
            </li>
          );
        })}
      </ul>
    </>
  );
}
