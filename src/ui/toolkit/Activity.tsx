/** What is running now and what has run. */
import { useCallback, useEffect, useState } from "react";
import { RotateCw, Square } from "lucide-react";
import { call } from "../api";
import { Dot, Modal } from "../common";
import { bytes } from "../format";
import type { SystemInfo, Task } from "../types";
import { cancelTask, stopBatch, useToolkit } from "./store";

function Operations() {
  const { tasks, batches } = useToolkit();
  const [output, setOutput] = useState<number | null>(null);
  const running = tasks.filter((t) => t.state === "running");
  const recent = tasks
    .filter((t) => t.state !== "running")
    .slice(-3)
    .reverse();
  const shown = tasks.find((t) => t.id === output);
  const outputButton = (task: Task) => (
    <button type="button" className="text-button" onClick={() => setOutput(task.id)}>
      Output
    </button>
  );

  return (
    <section className="side-card">
      <h3>Operations</h3>
      {!running.length && !batches.length && !recent.length && <p className="muted">Nothing running.</p>}
      {batches.map((batch) => (
        <div className="operation" key={batch.id}>
          <div>
            <strong>{batch.title}</strong>
            <span className="muted">
              {batch.done}/{batch.total}
            </span>
          </div>
          <progress max={batch.total} value={batch.done} aria-label={batch.title} />
          <div>
            <span className="muted">{batch.stopping ? "Stopping" : batch.current}</span>
            <button
              type="button"
              className="text-button"
              disabled={batch.stopping}
              onClick={() => stopBatch(batch.id)}
            >
              Stop
            </button>
          </div>
        </div>
      ))}
      {running.map((task) => (
        <div className="operation" key={task.id}>
          <div>
            <strong>{task.title}</strong>
            <button
              type="button"
              className="icon-button"
              aria-label={`Stop ${task.title}`}
              title="Stop"
              onClick={() => cancelTask(task.id)}
            >
              <Square size={13} />
            </button>
          </div>
          <progress
            aria-label={task.title}
            {...(task.steps > 1 ? { max: task.steps, value: task.step } : {})}
          />
          <div>
            <code>{task.lines.at(-1) ?? task.command}</code>
            {outputButton(task)}
          </div>
        </div>
      ))}
      {recent.map((task) => (
        <div className="operation done" key={task.id}>
          <div>
            <span>
              <Dot tone={task.state === "done" ? "good" : task.state === "failed" ? "bad" : "idle"} />
              <strong>{task.title}</strong>
            </span>
          </div>
          <div>
            <span className="muted">{task.summary}</span>
            {outputButton(task)}
          </div>
        </div>
      ))}
      {shown && (
        <Modal title={shown.title} onClose={() => setOutput(null)} wide>
          <pre className="report" tabIndex={0}>
            {shown.lines.join("\n") || "No output yet."}
          </pre>
        </Modal>
      )}
    </section>
  );
}

// Asked once and kept; versions rarely change while the app is open.
let known: SystemInfo | null = null;

function Computer() {
  const [info, setInfo] = useState(known);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const read = useCallback(async () => {
    setBusy(true);
    try {
      known = await call<SystemInfo>("system_info");
      setInfo(known);
      setFailed(false);
    } catch {
      setFailed(true);
    }
    setBusy(false);
  }, []);
  useEffect(() => {
    if (!known) void read();
  }, [read]);

  return (
    <section className="side-card">
      <div className="side-title">
        <h3>This computer</h3>
        <button
          type="button"
          className="icon-button"
          aria-label="Check the tools again"
          title="Check again"
          disabled={busy}
          onClick={() => void read()}
        >
          <RotateCw size={14} />
        </button>
      </div>
      {!info && <p className="muted">{failed ? "The tools could not be checked." : "Asking each tool."}</p>}
      {info && (
        <>
          <ul className="tools">
            {info.tools.map((tool) => (
              <li key={tool.name} className={tool.state === "missing" ? "absent" : undefined}>
                <Dot tone={tool.state === "ok" ? "good" : tool.state === "off" ? "warn" : "idle"} />
                <span>{tool.name}</span>
                <span>
                  {tool.state === "missing"
                    ? "Not found"
                    : tool.state === "off"
                      ? "Not running"
                      : tool.version}
                </span>
              </li>
            ))}
          </ul>
          {info.disk_total > 0 && (
            <p className="muted">
              {bytes(info.disk_free)} free of {bytes(info.disk_total)}
            </p>
          )}
        </>
      )}
    </section>
  );
}

export function Activity() {
  return (
    <aside className="tool-side" aria-label="Activity">
      <Operations />
      <Computer />
    </aside>
  );
}
