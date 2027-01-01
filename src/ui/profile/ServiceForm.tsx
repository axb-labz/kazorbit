/** The fields of one service. */
import { FolderOpen } from "lucide-react";
import { pickFolder } from "../api";
import { Segmented } from "../common";
import { serviceName } from "../format";
import type { Draft } from "./drafts";

/** The fields of one service. Mounted with its key, so nothing carries over to the next. */
export function ServiceForm({
  current,
  others,
  update,
  onRemove,
}: {
  current: Draft;
  /** The named services it could wait for. */
  others: Draft[];
  update: (change: Partial<Draft>) => void;
  /** Left out when it is the only one. */
  onRemove?: () => void;
}) {
  return (
    <div className="editor-form">
      <label className="field">
        Name
        <input value={current.id} placeholder="backend" onChange={(e) => update({ id: e.target.value })} />
      </label>
      <label className="field">
        Start command
        <input
          className="mono"
          value={current.command}
          placeholder="npm run dev"
          spellCheck={false}
          onChange={(e) => update({ command: e.target.value })}
        />
        <small>Runs exactly as written, without a shell, so pipes and && do not work.</small>
      </label>

      <div className="field">
        What the command does
        <Segmented
          label="What the command does"
          value={current.background ? "returns" : "stays"}
          options={[
            ["stays", "Keeps running"],
            ["returns", "Starts and returns"],
          ]}
          onChange={(v) => update({ background: v === "returns" })}
        />
        <small>
          {current.background
            ? "For tools that run things themselves, such as ddev start. A stop command is needed."
            : "For dev servers and workers that stay in the foreground."}
        </small>
      </div>

      {current.background && (
        <label className="field">
          Stop command
          <input
            className="mono"
            value={current.stop}
            placeholder="ddev stop"
            spellCheck={false}
            onChange={(e) => update({ stop: e.target.value })}
          />
        </label>
      )}

      <div className="row">
        {!current.background && (
          <label className="field port">
            Port
            <input
              inputMode="numeric"
              value={current.port}
              placeholder="none"
              onChange={(e) => update({ port: e.target.value })}
            />
          </label>
        )}
        <label className="field grow-1">
          Address to open
          <input
            className="mono"
            value={current.url}
            placeholder={
              !current.background && current.port ? `http://localhost:${current.port}` : "optional"
            }
            spellCheck={false}
            onChange={(e) => update({ url: e.target.value })}
          />
        </label>
      </div>
      {!current.background && (
        <p className="hint">With a port, the service counts as ready once it answers there.</p>
      )}

      <label className="field">
        Working folder
        <span className="with-button">
          <input
            className="mono"
            value={current.cwd}
            spellCheck={false}
            onChange={(e) => update({ cwd: e.target.value })}
          />
          <button
            type="button"
            className="icon-button"
            aria-label="Choose working folder"
            onClick={() => void pickFolder("Working folder").then((cwd) => cwd && update({ cwd }))}
          >
            <FolderOpen size={16} />
          </button>
        </span>
      </label>

      {others.length > 0 && (
        <div className="field">
          Start after
          <div className="checks">
            {others.map((other) => (
              <label key={other.key}>
                <input
                  type="checkbox"
                  checked={current.after.includes(other.key)}
                  onChange={(e) =>
                    update({
                      after: e.target.checked
                        ? [...current.after, other.key]
                        : current.after.filter((key) => key !== other.key),
                    })
                  }
                />
                {serviceName(other.id)}
              </label>
            ))}
          </div>
        </div>
      )}

      <details open={!!current.env || (!current.background && !!current.stop)}>
        <summary>Advanced</summary>
        {!current.background && !!current.port.trim() && (
          <label className="field">
            Seconds to wait for it to be ready
            <input
              type="number"
              min={1}
              max={600}
              value={current.timeout / 1000}
              onChange={(e) =>
                update({ timeout: Math.min(600, Math.max(1, Number(e.target.value) || 1)) * 1000 })
              }
            />
          </label>
        )}
        <label className="field">
          Environment variable names
          <input
            value={current.env}
            placeholder="APP_ENV, API_URL"
            onChange={(e) => update({ env: e.target.value })}
          />
          <small>Names only. Their values are read from your session when it starts.</small>
        </label>
        {!current.background && (
          <label className="field">
            Stop command
            <input
              className="mono"
              value={current.stop}
              placeholder="docker compose stop"
              spellCheck={false}
              onChange={(e) => update({ stop: e.target.value })}
            />
            <small>Runs before the process is ended.</small>
          </label>
        )}
      </details>

      {onRemove && (
        <button type="button" className="text-button danger-text" onClick={onRemove}>
          Remove this service
        </button>
      )}
    </div>
  );
}
