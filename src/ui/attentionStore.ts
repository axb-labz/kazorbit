/** What needs attention: the last thing each project was found to have, and what was dismissed. */
import { forgetFreshReads } from "./freshReads";
import { createStore } from "./createStore";
import { call, errorText } from "./api";
import { serviceName } from "./format";
import { serviceTone } from "./status";
import type { Attention, Project, Run } from "./types";

type State = {
  /** Which projects, in which folders, the last full scan answers for. */
  key: string;
  found: Record<string, Attention[]>;
  ports: Attention[];
  done: number;
  total: number;
  /** Unix seconds, once the full scan finished. */
  at: number | null;
  error: string;
  /** What could not be read, by project id, or "ports". */
  errors: Record<string, string>;
  dismissed: string[];
};

const STORED = "kazorbit-dismissed";

function loadDismissed(): string[] {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(STORED) ?? "[]");
    return Array.isArray(saved) ? saved.filter((key) => typeof key === "string") : [];
  } catch {
    return [];
  }
}

// Kept outside the pages, so a scan carries on while you look elsewhere.
const store = createStore<State>({
  key: "",
  found: {},
  ports: [],
  done: 0,
  total: 0,
  at: null,
  error: "",
  errors: {},
  dismissed: loadDismissed(),
});
let latest = 0;
const publish = (changes: Partial<State>) => store.set({ ...store.get(), ...changes });

export const useAttention = store.use;

/** Survives small changes in wording: how much disk could be cleared moves all the time. */
export const keyOf = (item: Attention) =>
  `${item.project_id}|${item.kind}|${item.kind === "disk" ? "" : item.title}`;

const keep = (dismissed: string[]) => {
  if (
    dismissed.length === store.get().dismissed.length &&
    dismissed.every((k, i) => k === store.get().dismissed[i])
  )
    return;
  localStorage.setItem(STORED, JSON.stringify(dismissed));
  publish({ dismissed });
};
export const dismiss = (item: Attention) => keep([...new Set([...store.get().dismissed, keyOf(item)])]);
export const restore = (item: Attention) => keep(store.get().dismissed.filter((key) => key !== keyOf(item)));

/** A dismissal lasts as long as what it was about, so the same thing coming back is shown again. */
function forget(matches: (projectId: string, kind: string) => boolean, stillThere: Attention[]) {
  const present = new Set(stillThere.map(keyOf));
  keep(
    store.get().dismissed.filter((key) => {
      const [projectId, kind] = key.split("|");
      return present.has(key) || !matches(projectId!, kind!);
    }),
  );
}

async function readPorts() {
  const ports = await call<Attention[]>("port_clashes");
  publish({ ports });
  forget((_, kind) => kind === "ports", ports);
}

async function readProject(projectId: string, current: () => boolean) {
  const items = await call<Attention[]>("attention", { projectId });
  if (!current()) return;
  publish({ found: { ...store.get().found, [projectId]: items } });
  forget((id, kind) => id === projectId && kind !== "ports" && kind !== "service", items);
}

/** Projects whose last read failed, so reading another does not make all look well. */
const failed = new Map<string, string>();
const problem = (key: string, e?: unknown) => {
  if (e === undefined) failed.delete(key);
  else failed.set(key, errorText(e, "Some projects could not be checked"));
  publish({ error: [...failed.values()][0] ?? "", errors: Object.fromEntries(failed) });
};
const readPortsSafely = () =>
  readPorts().then(
    () => problem("ports"),
    (e) => problem("ports", e),
  );
const readSafely = (projectId: string, current: () => boolean) =>
  readProject(projectId, current).then(
    () => problem(projectId),
    (e) => problem(projectId, e),
  );

export async function scanAll(projects: Project[], key: string) {
  const mine = ++latest;
  const current = () => mine === latest;
  failed.clear();
  publish({ key, found: {}, done: 0, total: projects.length, at: null, error: "", errors: {} });
  await readPortsSafely();
  const queue = [...projects];
  // A few at a time: each one reads a whole project.
  const worker = async () => {
    for (let next = queue.shift(); next && current(); next = queue.shift()) {
      await readSafely(next.id, current);
      if (current()) publish({ done: store.get().done + 1 });
    }
  };
  await Promise.all([worker(), worker(), worker()]);
  if (current()) publish({ at: Math.floor(Date.now() / 1000) });
}

const reading = new Map<string, Promise<void>>();

/** Opening a project and its tab ask at the same moment; one read answers both. */
export function scanProject(projectId: string) {
  let read = reading.get(projectId);
  if (!read) {
    read = Promise.all([readPortsSafely(), readSafely(projectId, () => true)])
      .then(() => {})
      .finally(() => reading.delete(projectId));
    reading.set(projectId, read);
  }
  return read;
}

/** After something changed: a read already under way may have begun before it. */
export async function rescanProject(projectId: string) {
  forgetFreshReads();
  await reading.get(projectId);
  await scanProject(projectId);
}

const nameOf = (run: Run, id: string) => (run.kind === "script" ? run.name : serviceName(id));

/** What is failing right now is known without scanning. */
export const failuresOf = (runs: Run[]): Attention[] =>
  runs.flatMap((run) =>
    run.services
      .filter((s) => serviceTone(s) === "bad" || s.health === "stop-failed")
      .map((s) => {
        const stuck = s.health === "stop-failed";
        return {
          project_id: run.project_id,
          kind: "service",
          level: stuck ? "warn" : "bad",
          title: `${nameOf(run, s.id)} ${stuck ? "did not stop" : "failed"}`,
          detail: s.message ?? "Open the project to see its output.",
          source: `${run.kind}:${s.id}`,
        };
      }),
  );

/** A service that is up again may fail again, and that should be heard. */
export function forgetRecovered(runs: Run[]) {
  const up = new Set(
    runs.flatMap((run) =>
      run.services
        .filter((s) => (s.state === "running" || s.state === "starting") && s.health !== "stop-failed")
        .flatMap((s) =>
          ["failed", "did not stop"].map((end) => `${run.project_id}|service|${nameOf(run, s.id)} ${end}`),
        ),
    ),
  );
  keep(store.get().dismissed.filter((key) => !up.has(key)));
}
