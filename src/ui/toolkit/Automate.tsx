/** Saved routines. */
import { useState } from "react";
import { Play, Plus, Trash2 } from "lucide-react";
import { Switch, useUi } from "../common";
import { timeAgo } from "../format";
import type { Project } from "../types";
import { Results, Toolbar } from "./parts";
import { Routine, STEPS, StepId, removeRoutine, runRoutine, saveRoutine, useRoutines } from "./routines";
import { useToolkit } from "./store";

export function Automate({ projects }: { projects: Project[] }) {
  const { ask } = useUi();
  const routines = useRoutines();
  const { batches } = useToolkit();
  const [editing, setEditing] = useState<string | null>(null);

  const create = async () => {
    const name = await ask({ title: "New routine", confirm: "Create", input: { label: "Name" } });
    if (!name?.trim()) return;
    const id = `routine-${Date.now()}`;
    saveRoutine({ id, name: name.trim(), steps: ["health"], daily: false, lastRun: 0 });
    setEditing(id);
  };
  const remove = async (routine: Routine) => {
    const sure = await ask({ title: `Delete ${routine.name}?`, confirm: "Delete routine", danger: true });
    if (sure !== null) removeRoutine(routine.id);
  };
  const toggle = (routine: Routine, id: StepId, on: boolean) =>
    saveRoutine({
      ...routine,
      // Kept in the order they are listed, whatever order they were ticked.
      steps: STEPS.map((s) => s.id).filter((s) => (s === id ? on : routine.steps.includes(s))),
    });

  return (
    <>
      <Toolbar
        figures={[
          { label: "Routines", value: routines.length },
          { label: "Run daily", value: routines.filter((r) => r.daily).length },
        ]}
      >
        <button type="button" className="button" onClick={() => void create()}>
          <Plus size={15} /> New routine
        </button>
      </Toolbar>
      <Results batches={routines.map((r) => `routine:${r.id}`)} />
      {routines.length === 0 && <p>No routines. Create one to run several checks at once.</p>}
      <ul className="tool-rows">
        {routines.map((routine) => {
          const running = batches.some((b) => b.key === `routine:${routine.id}`);
          const labels = STEPS.filter((s) => routine.steps.includes(s.id)).map((s) => s.label);
          return (
            <li className="tool-row" key={routine.id}>
              <div className="row-line">
                <div className="port-what">
                  <strong>{routine.name}</strong>
                  <span className="muted">
                    {labels.join(", ") || "No steps"}
                    {routine.lastRun ? ` · last run ${timeAgo(routine.lastRun)}` : " · never run"}
                  </span>
                </div>
                <span className="row-actions">
                  <button
                    type="button"
                    className="button small"
                    aria-expanded={editing === routine.id}
                    onClick={() => setEditing((id) => (id === routine.id ? null : routine.id))}
                  >
                    Edit
                  </button>
                  <button
                    type="button"
                    className="icon-button"
                    aria-label={`Delete routine ${routine.name}`}
                    title="Delete routine"
                    onClick={() => void remove(routine)}
                  >
                    <Trash2 size={15} />
                  </button>
                  <button
                    type="button"
                    className="button small primary"
                    disabled={running || !routine.steps.length || !projects.length}
                    onClick={() => void runRoutine(routine, projects)}
                  >
                    <Play size={13} /> {running ? "Running" : "Run now"}
                  </button>
                </span>
              </div>
              {editing === routine.id && (
                <div className="result routine-steps">
                  {STEPS.map((s) => (
                    <label className="check" key={s.id}>
                      <input
                        type="checkbox"
                        checked={routine.steps.includes(s.id)}
                        onChange={(e) => toggle(routine, s.id, e.target.checked)}
                      />
                      <span>
                        <strong>{s.label}</strong>
                        <small>{s.note}</small>
                      </span>
                    </label>
                  ))}
                  <div className="daily">
                    <Switch
                      label={`Run ${routine.name} once a day`}
                      checked={routine.daily}
                      onChange={(daily) => saveRoutine({ ...routine, daily })}
                    />
                    <span>Run by itself the first time Kazorbit is opened each day</span>
                  </div>
                </div>
              )}
            </li>
          );
        })}
      </ul>
    </>
  );
}
