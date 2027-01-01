/** Saved sets of checks, run with one click or once a day when Kazorbit is opened. */
import { createStore } from "../createStore";
import { call, errorText } from "../api";
import { bytes } from "../format";
import { rescanProject } from "../attentionStore";
import { canCleanUp } from "../platform";
import type { CleanupPlan, DoctorReport, Project, Step, SyncState } from "../types";
import { plural, workable } from "./parts";
import { runBatch, startTask } from "./store";

/** Only things that read: nothing here cleans, pulls or changes a file. */
const ALL_STEPS = [
  { id: "health", label: "Check health", note: "Tools, lockfiles, environment and Git" },
  { id: "fetch", label: "Fetch from remotes", note: "See what others have pushed" },
  { id: "audit", label: "Audit packages", note: "Known vulnerabilities, asked of the registry" },
  { id: "outdated", label: "Check for updates", note: "Newer package versions" },
  { id: "disk", label: "Measure disk use", note: "What could be cleared" },
] as const;
export type StepId = (typeof ALL_STEPS)[number]["id"];
export const STEPS = ALL_STEPS.filter((step) => canCleanUp || step.id !== "disk");

export type Routine = { id: string; name: string; steps: StepId[]; daily: boolean; lastRun: number };

const KEY = "kazorbit-routines";
const STARTER: Routine[] = [
  { id: "morning", name: "Morning check", steps: ["health", "fetch"], daily: false, lastRun: 0 },
];

function load(): Routine[] {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(KEY) ?? "null");
    if (!Array.isArray(saved)) return STARTER;
    return saved.filter((r) => typeof r?.name === "string" && Array.isArray(r.steps));
  } catch {
    return STARTER;
  }
}

const store = createStore(load());
const publish = (next: Routine[]) => {
  localStorage.setItem(KEY, JSON.stringify(next));
  store.set(next);
};
export const useRoutines = store.use;

export const saveRoutine = (routine: Routine) =>
  publish(
    store.get().some((r) => r.id === routine.id)
      ? store.get().map((r) => (r.id === routine.id ? routine : r))
      : [...store.get(), routine],
  );
export const removeRoutine = (id: string) => publish(store.get().filter((r) => r.id !== id));

/**
 * One package check of one project. A clean result must never stand for code that
 * was not looked at, so a project no tool can check says so.
 */
export async function checkPackages(project: Project, kind: "audit" | "outdated") {
  const plan = (of: "audit" | "outdated" | "install") =>
    call<Step[]>("task_plan", { projectId: project.id, kind: of });
  if (!(await plan(kind)).length) {
    if (!(await plan("install")).length) return;
    const what = kind === "audit" ? "vulnerabilities" : "updates";
    return { note: `${what} not checked`, worth: true };
  }
  const task = await startTask(project.id, kind);
  if (task.state !== "done") throw task.state === "stopped" ? "stopped" : task.summary;
  return { note: task.summary, worth: task.packages.length > 0 || task.skipped.length > 0 };
}

/** What one step found in one project, or nothing worth saying. */
async function step(id: StepId, project: Project): Promise<string | void> {
  if (id === "health") {
    const report = await call<DoctorReport>("project_doctor", { path: project.root });
    const failed = report.checks.filter((c) => c.state === "fail").length;
    if (failed) return plural(failed, "problem");
  } else if (id === "disk") {
    const plan = await call<CleanupPlan>("cleanup_preview", { projectId: project.id });
    const total = plan.items.reduce((sum, i) => sum + i.estimated_bytes, 0);
    if (total >= 500_000_000) return `${bytes(total)} can be cleared`;
  } else if (id === "fetch") {
    const state = () => call<SyncState>("git_overview", { projectId: project.id });
    if (!(await state()).remote) return;
    const task = await startTask(project.id, "fetch");
    if (task.state !== "done") throw task.state === "stopped" ? "stopped" : "could not fetch";
    void rescanProject(project.id);
    const behind = (await state()).behind;
    if (behind) return `${behind} to pull`;
  } else {
    const result = await checkPackages(project, id);
    if (result?.worth) return result.note;
  }
}

export async function runRoutine(routine: Routine, projects: Project[]) {
  // Marked where it still exists: saving the copy would bring a deleted one back.
  const lastRun = Math.floor(Date.now() / 1000);
  publish(store.get().map((r) => (r.id === routine.id ? { ...r, lastRun } : r)));
  await runBatch(
    routine.name,
    workable(projects),
    async (project, stopped) => {
      const notes: string[] = [];
      const problems: string[] = [];
      for (const id of routine.steps) {
        if (stopped()) break;
        try {
          const note = await step(id, project);
          if (note) notes.push(note);
        } catch (e) {
          problems.push(errorText(e, "a step failed"));
        }
      }
      // Still counted as failed, with what was found alongside.
      if (problems.length) throw [...problems, ...notes].join(", ");
      return { note: notes.join(", "), warn: notes.length > 0 };
    },
    `routine:${routine.id}`,
  );
}

/** Once per opening: daily routines that have not run today. */
export async function runDue(projects: Project[]) {
  const today = new Date().toDateString();
  const due = store.get().filter((r) => r.daily && new Date(r.lastRun * 1000).toDateString() !== today);
  // One after another: a project can only have one task at a time.
  for (const { id } of due) {
    // It may have been changed or deleted while an earlier one ran.
    const routine = store.get().find((r) => r.id === id);
    if (routine?.daily) await runRoutine(routine, projects);
  }
}
