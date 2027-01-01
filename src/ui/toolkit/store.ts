/** What the toolkit is doing and has done. Kept outside the pages, so work carries on. */
import { createStore } from "../createStore";
import { call, errorText } from "../api";
import { report } from "../common";
import type { Task, TaskKind } from "../types";

export type Section = "overview" | "maintain" | "diagnose" | "create" | "publish" | "automate";

/** The same action over several projects, one after another. */
export type Batch = {
  id: number;
  title: string;
  total: number;
  done: number;
  /** What tells two batches apart. */
  key: string;
  /** The project being worked on. */
  current: string;
  projectId: string;
  stopping: boolean;
  /** Its work is not tasks, so stopping it must leave tasks alone. */
  plain: boolean;
};
/** How the last run of a batch went, project by project, for the page that started it. */
export type Outcome = {
  title: string;
  at: number;
  stopped: boolean;
  lines: { id: string; name: string; ok: boolean; warn?: boolean; note: string }[];
};
export type Entry = { at: number; title: string; summary: string; ok: boolean };
/** Where the toolkit is, and what another screen asked it to show. */
export type Place = { section: Section; tabs: Partial<Record<Section, string>>; select: string | null };

type State = {
  tasks: Task[];
  batches: Batch[];
  history: Entry[];
  place: Place;
  /** What the tools act on: "all", a workspace as "w:id" or one project as "p:id". */
  scope: string;
  results: Record<string, Outcome>;
  /** Archived projects being brought back. */
  returning: string[];
};

const HISTORY = "kazorbit-history";
const KEPT = 200;

function loadHistory(): Entry[] {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(HISTORY) ?? "[]");
    return Array.isArray(saved) ? saved.filter((e) => typeof e?.title === "string") : [];
  } catch {
    return [];
  }
}

const store = createStore<State>({
  tasks: [],
  batches: [],
  history: loadHistory(),
  place: { section: "overview", tabs: {}, select: null },
  scope: "all",
  results: {},
  returning: [],
});
const publish = (changes: Partial<State>) => store.set({ ...store.get(), ...changes });

export const useToolkit = store.use;

/** Does `work` unless it is already being done for this project. */
export async function whileReturning(id: string, work: () => Promise<void>) {
  if (store.get().returning.includes(id)) return;
  publish({ returning: [...store.get().returning, id] });
  try {
    await work();
  } finally {
    publish({ returning: store.get().returning.filter((other) => other !== id) });
  }
}

// --- Where ------------------------------------------------------------------

export const OPEN_EVENT = "kazorbit:toolkit";

export function show(section: Section, tab?: string) {
  publish({
    place: {
      ...store.get().place,
      section,
      tabs: tab ? { ...store.get().place.tabs, [section]: tab } : store.get().place.tabs,
    },
  });
}

export const setScope = (scope: string) => publish({ scope });

export function dismissResult(key: string) {
  const { [key]: _, ...results } = store.get().results;
  publish({ results });
}

/** For other screens: switches to the toolkit at this place. */
export function openToolkit(section: Section, tab?: string, select: string | null = null) {
  show(section, tab);
  // What was linked to must not be hidden by an earlier choice.
  publish({ place: { ...store.get().place, select }, scope: "all" });
  window.dispatchEvent(new Event(OPEN_EVENT));
}

// --- History ----------------------------------------------------------------

export function record(title: string, summary: string, ok = true) {
  const history = [{ at: Math.floor(Date.now() / 1000), title, summary, ok }, ...store.get().history].slice(
    0,
    KEPT,
  );
  localStorage.setItem(HISTORY, JSON.stringify(history));
  publish({ history });
}

export function clearHistory() {
  localStorage.removeItem(HISTORY);
  publish({ history: [] });
}

// --- Tasks ------------------------------------------------------------------

const waiting = new Map<number, (task: Task) => void>();
/** The task as started, and how many reads in a row have not listed it. */
const unlisted = new Map<number, { task: Task; reads: number }>();
let timer: number | undefined;

/** One read at a time: a slow answer that came after a newer one would undo it. */
let reading: Promise<void> | undefined;
const poll = () => (reading ??= readTasks().finally(() => (reading = undefined)));

async function readTasks() {
  let tasks: Task[];
  try {
    tasks = await call<Task[]>("list_tasks");
  } catch {
    return;
  }
  const before = new Map(store.get().tasks.map((t) => [t.id, t.state]));
  if (JSON.stringify(tasks) !== JSON.stringify(store.get().tasks)) publish({ tasks });
  for (const task of tasks) {
    if (task.state === "running") continue;
    // Recorded once, when it is first seen to have finished.
    if (before.get(task.id) === "running" || waiting.has(task.id)) {
      // A batch sums up its own projects in one entry.
      if (!store.get().batches.some((b) => !b.plain && b.projectId === task.project_id))
        record(task.title, task.summary, task.state === "done");
      waiting.get(task.id)?.(task);
      waiting.delete(task.id);
    }
  }
  // The list is cut short when very long; what left it is not waited for again.
  for (const [id, missing] of unlisted) {
    if (!waiting.has(id) || tasks.some((t) => t.id === id)) missing.reads = 0;
    else if (++missing.reads >= 10) {
      const summary = "Finished, but its result is no longer kept";
      waiting.get(id)?.({ ...missing.task, state: "failed", summary });
      waiting.delete(id);
    }
    if (!waiting.has(id)) unlisted.delete(id);
  }
  // An answer asked for before a task began does not list it yet.
  if (!waiting.size && !tasks.some((t) => t.state === "running") && timer !== undefined) {
    window.clearInterval(timer);
    timer = undefined;
  }
}

function watch() {
  timer ??= window.setInterval(() => void poll(), 500);
}

/** Read the tasks there are, and keep reading while one runs. */
export async function refreshTasks() {
  await poll();
  if (store.get().tasks.some((t) => t.state === "running")) watch();
}

/** Starts a task and resolves when it has finished. */
function follow(task: Task): Promise<Task> {
  publish({ tasks: [...store.get().tasks.filter((t) => t.id !== task.id), { ...task, state: "running" }] });
  const done = new Promise<Task>((resolve) => waiting.set(task.id, resolve));
  unlisted.set(task.id, { task, reads: 0 });
  watch();
  return done;
}

export async function startTask(projectId: string, kind: TaskKind) {
  const stopped = () => store.get().batches.some((b) => b.stopping && !b.plain && b.projectId === projectId);
  if (stopped()) throw "A batch on this project is being stopped. Try again in a moment";
  const task = await call<Task>("start_task", { projectId, kind });
  const done = follow(task);
  // Stopped while it was starting.
  if (stopped()) cancelTask(task.id);
  return done;
}

export async function startCreate(generator: string, parent: string, name: string) {
  return follow(await call<Task>("start_create", { generator, parent, name }));
}

export const cancelTask = (id: number) => void call("cancel_task", { id }).catch(() => undefined);

/** The last thing of this kind that was run for a project. */
export const latestTask = (tasks: Task[], projectId: string, ...kinds: TaskKind[]) =>
  [...tasks].reverse().find((t) => t.project_id === projectId && kinds.includes(t.kind));

// --- Batches ----------------------------------------------------------------

let nextBatch = 0;
const change = (id: number, changes: Partial<Batch>) =>
  publish({ batches: store.get().batches.map((b) => (b.id === id ? { ...b, ...changes } : b)) });

export function stopBatch(id: number) {
  const batch = store.get().batches.find((b) => b.id === id);
  change(id, { stopping: true });
  if (!batch || batch.plain) return;
  // Only the task this batch is waiting for; others are not its to stop.
  for (const task of store.get().tasks)
    if (task.state === "running" && task.project_id === batch.projectId) cancelTask(task.id);
}

/** Whether a batch that records its own result is working on this project. */
export const runningBatchOn = (projectId: string) =>
  store.get().batches.some((b) => b.plain && b.projectId === projectId);

/** For a link that preselects one project, so it does so once. */
export const clearSelect = () => publish({ place: { ...store.get().place, select: null } });

/**
 * Runs `each` over the items, showing how far it has got. A returned line says
 * how one went; throwing counts it as failed without stopping the rest. Work with
 * several parts asks `stopped` before starting the next one.
 */
export async function runBatch<T extends { id: string; name: string }>(
  title: string,
  items: T[],
  each: (item: T, stopped: () => boolean) => Promise<string | { note: string; warn: boolean } | void>,
  key = title,
  plain = false,
) {
  if (!items.length) return;
  if (store.get().batches.some((b) => b.key === key)) {
    report(`${title} is already running`);
    return;
  }
  const id = ++nextBatch;
  const batch = {
    id,
    key,
    title,
    total: items.length,
    done: 0,
    current: "",
    projectId: "",
    stopping: false,
    plain,
  };
  publish({ batches: [...store.get().batches, batch] });
  const stopping = () => !!store.get().batches.find((b) => b.id === id)?.stopping;
  dismissResult(key);
  const notes: string[] = [];
  const lines: Outcome["lines"] = [];
  let failed = 0;
  let problem = "";
  for (const [index, item] of items.entries()) {
    if (stopping()) break;
    change(id, { done: index, current: item.name, projectId: item.id });
    try {
      const said = await each(item, stopping);
      const { note, warn } = typeof said === "object" ? said : { note: said || "", warn: false };
      if (note) notes.push(`${item.name}: ${note}`);
      lines.push({ id: item.id, name: item.name, ok: true, warn, note: note || "Done" });
    } catch (e) {
      failed++;
      lines.push({ id: item.id, name: item.name, ok: false, note: errorText(e, "failed") });
      problem = `${item.name}: ${errorText(e, "failed")}`;
      notes.push(problem);
    }
  }
  const stopped = stopping();
  publish({
    batches: store.get().batches.filter((b) => b.id !== id),
    results: { ...store.get().results, [key]: { title, at: Math.floor(Date.now() / 1000), stopped, lines } },
  });
  const counted = `${items.length} project${items.length === 1 ? "" : "s"}`;
  record(
    title,
    stopped ? "Stopped" : notes.length ? notes.join(". ") : `Done across ${counted}`,
    !failed && !stopped,
  );
  if (failed && !stopped) {
    report(
      failed === 1
        ? `${title} failed for ${problem}`
        : `${title}: ${failed} of ${counted} failed. See Toolkit, Overview, History`,
    );
  }
  return { failed, stopped };
}
