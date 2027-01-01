/** Findings and what can be done about each. */
import { useEffect, useState } from "react";
import { X } from "lucide-react";
import { dismiss, failuresOf, keyOf, restore, scanProject, useAttention } from "./attentionStore";
import { Dot, Tone } from "./common";
import { useFindingFix } from "./toolkit/actions";
import type { Attention, Project, Run } from "./types";

const TONE: Record<Attention["level"], Tone> = { bad: "bad", warn: "warn", note: "idle" };
export const WEIGHT: Record<Attention["level"], number> = { bad: 100, warn: 10, note: 1 };
const urgentFirst = (items: Attention[]) => [...items].sort((a, b) => WEIGHT[b.level] - WEIGHT[a.level]);

export function Findings({
  items,
  dismissed,
  fix,
}: {
  items: Attention[];
  dismissed: string[];
  /** The button that deals with a finding, if there is one. */
  fix?: (item: Attention) => [string, () => void] | null;
}) {
  return (
    <ul className="findings">
      {urgentFirst(items).map((item) => {
        const gone = dismissed.includes(keyOf(item));
        const action = !gone && fix?.(item);
        return (
          <li key={keyOf(item)} className={gone ? "dismissed" : undefined}>
            <Dot tone={gone ? "idle" : TONE[item.level]} />
            <div>
              <strong>{item.title}</strong>
              <span>{item.detail}</span>
            </div>
            {action && (
              <button type="button" className="button small" onClick={action[1]}>
                {action[0]}
              </button>
            )}
            {gone ? (
              <button type="button" className="text-button" onClick={() => restore(item)}>
                Restore
              </button>
            ) : (
              <button
                type="button"
                className="icon-button"
                aria-label={`Dismiss: ${item.title}`}
                title="Dismiss"
                onClick={() => dismiss(item)}
              >
                <X size={14} />
              </button>
            )}
          </li>
        );
      })}
    </ul>
  );
}

/** Switches itself off once nothing is dismissed, so the next dismissal hides again. */
export function useShowDismissed(count: number) {
  const [shown, setShown] = useState(false);
  useEffect(() => {
    if (!count) setShown(false);
  }, [count]);
  return [shown, () => setShown((s) => !s)] as const;
}

export function DismissedToggle({
  count,
  shown,
  onToggle,
}: {
  count: number;
  shown: boolean;
  onToggle: () => void;
}) {
  if (!count) return null;
  return (
    <button type="button" className="text-button" aria-pressed={shown} onClick={onToggle}>
      {shown ? "Hide dismissed" : `Show ${count} dismissed`}
    </button>
  );
}

/** Everything known about one project, dismissed or not. */
function useProjectFindings(projectId: string, runs: Run[]) {
  const state = useAttention();
  const all = [...failuresOf(runs), ...(state.found[projectId] ?? []), ...state.ports].filter(
    (item) => item.project_id === projectId,
  );
  const open = all.filter((item) => !state.dismissed.includes(keyOf(item)));
  return { state, all, open };
}

export const useOpenFindings = (projectId: string, runs: Run[]) =>
  useProjectFindings(projectId, runs).open.length;

export function AttentionTab({
  project,
  runs,
  onShowLog,
}: {
  project: Project;
  runs: Run[];
  onShowLog: (source: string) => void;
}) {
  // Already on the project, so there is nowhere to open.
  const fix = useFindingFix(() => undefined);
  const { state, all, open } = useProjectFindings(project.id, runs);
  const [busy, setBusy] = useState(true);
  const check = async () => {
    setBusy(true);
    await scanProject(project.id);
    setBusy(false);
  };
  useEffect(() => void check(), [project.id]);
  const checked = !!state.found[project.id];
  const hidden = all.length - open.length;
  const [showDismissed, toggleDismissed] = useShowDismissed(hidden);

  return (
    <>
      <div className="section-title">
        <h3>Needs attention</h3>
        <button type="button" className="button small" onClick={() => void check()} disabled={busy}>
          {busy ? "Checking" : "Check again"}
        </button>
      </div>
      {/* Only what concerns this project; another's failure is not its news. */}
      {(state.errors[project.id] ?? state.errors.ports) && (
        <p className="notice bad" role="alert">
          {state.errors[project.id] ?? state.errors.ports}
        </p>
      )}
      {!checked && busy && <p role="status">Looking at this project</p>}
      {checked && open.length === 0 && (
        <p className="muted" role="status">
          {hidden ? "Nothing left that you have not dismissed." : "Nothing needs you here."}
        </p>
      )}
      <Findings
        items={showDismissed ? all : open}
        dismissed={state.dismissed}
        fix={(item) => {
          if (item.source) return ["View log", () => onShowLog(item.source!)];
          return ["open", "checks", "folder"].includes(item.action ?? "") ? null : fix(item, project);
        }}
      />
      <div>
        <DismissedToggle count={hidden} shown={showDismissed} onToggle={toggleDismissed} />
      </div>
    </>
  );
}
