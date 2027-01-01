/** Changing the keyboard shortcuts. */
import { useEffect, useState } from "react";
import { RotateCcw, Search, X } from "lucide-react";
import { useUi } from "./common";
import {
  SHORTCUTS,
  ShortcutId,
  isDefault,
  keysOf,
  refusal,
  resetShortcuts,
  setRecording,
  setShortcut,
  showKeys,
  useKeymap,
} from "./shortcuts";

const GROUPS = [...new Set(SHORTCUTS.map((s) => s.group))];

/** Each key on its own cap, with real spaces so it still reads as "Ctrl K". */
const Caps = ({ keys }: { keys: string }) => (
  <>
    {showKeys(keys)
      .split(" ")
      .flatMap((key, index) => [index > 0 ? " " : "", <kbd key={index}>{key}</kbd>])}
  </>
);

export function KeyboardPane() {
  const keymap = useKeymap();
  const { notify } = useUi();
  const [waiting, setWaiting] = useState<ShortcutId | null>(null);
  const [problem, setProblem] = useState("");
  const [filter, setFilter] = useState("");

  const stop = () => {
    setWaiting(null);
    setProblem("");
  };

  useEffect(() => {
    if (!waiting) return;
    setRecording(true);
    const onKey = (event: KeyboardEvent) => {
      event.preventDefault();
      event.stopPropagation();
      if (event.key === "Escape") return stop();
      const keys = keysOf(event);
      if (!keys) return;
      const why = refusal(keys);
      if (why) return setProblem(why);
      const from = setShortcut(waiting, keys);
      if (from) notify(`${showKeys(keys)} moved here from “${from.label}”`);
      stop();
    };
    window.addEventListener("keydown", onKey, true);
    return () => {
      setRecording(false);
      window.removeEventListener("keydown", onKey, true);
    };
  }, [waiting, notify]);

  const needle = filter.trim().toLowerCase();
  const matches = SHORTCUTS.filter((s) =>
    `${s.label} ${showKeys(keymap[s.id])}`.toLowerCase().includes(needle),
  );
  const changed = SHORTCUTS.filter((s) => !isDefault(s.id, keymap[s.id])).length;

  return (
    <>
      <p className="muted">Click the keys beside an action, then press the new ones. Esc cancels.</p>
      <div className="shortcut-tools">
        <label className="run-filter">
          <Search size={14} aria-hidden />
          <input
            aria-label="Find a shortcut"
            placeholder="Find an action or key"
            value={filter}
            onChange={(e) => setFilter(e.target.value)}
          />
        </label>
        <span className="muted">{changed ? `${changed} changed` : "All as they started"}</span>
        <button type="button" className="button small" disabled={!changed} onClick={resetShortcuts}>
          Restore all defaults
        </button>
      </div>
      {!matches.length && <p className="muted">No shortcut matches that.</p>}
      <div className="shortcut-groups">
        {GROUPS.map((group) => {
          const items = matches.filter((s) => s.group === group);
          return (
            items.length > 0 && (
              <section key={group} className="shortcut-group">
                <h3>{group === "Open project" ? "With a project open" : group}</h3>
                <ul>
                  {items.map(({ id, label, keys: standard }) => (
                    <li key={id} className={waiting === id ? "recording" : undefined}>
                      <span>
                        {label}
                        {waiting === id && (
                          <small role="status" className={problem ? "tone-warn" : "muted"}>
                            {problem || "Press the new keys"}
                          </small>
                        )}
                      </span>
                      {!isDefault(id, keymap[id]) && (
                        <button
                          type="button"
                          className="icon-button"
                          aria-label={`Restore the usual shortcut for ${label}`}
                          title={standard ? `Restore ${showKeys(standard)}` : "Restore: none"}
                          onClick={() => setShortcut(id, standard)}
                        >
                          <RotateCcw size={13} />
                        </button>
                      )}
                      {keymap[id] && (
                        <button
                          type="button"
                          className="icon-button clear"
                          aria-label={`Remove the shortcut for ${label}`}
                          title="Remove this shortcut"
                          onClick={() => setShortcut(id, "")}
                        >
                          <X size={13} />
                        </button>
                      )}
                      <button
                        type="button"
                        className={keymap[id] ? "key" : "key unset"}
                        aria-label={`Shortcut for ${label}`}
                        onClick={(event) => {
                          event.currentTarget.focus();
                          setProblem("");
                          setWaiting(id);
                        }}
                        onBlur={() => waiting === id && stop()}
                      >
                        {waiting === id ? "…" : keymap[id] ? <Caps keys={keymap[id]} /> : "Set"}
                      </button>
                    </li>
                  ))}
                </ul>
              </section>
            )
          );
        })}
      </div>
    </>
  );
}
