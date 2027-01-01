/** Pieces the toolkit screens share, so each looks and behaves the same way. */
import { completeReads as complete } from "../freshReads";
import { ReactNode, useEffect, useRef, useState } from "react";
import { Tile } from "../common";
import type { Project } from "../types";
import { CircleCheck, CircleX, TriangleAlert } from "lucide-react";
import { dismissResult, stopBatch, useToolkit } from "./store";

export function Tabs({
  label,
  tabs,
  value,
  onChange,
}: {
  label: string;
  tabs: [string, string][];
  value: string;
  onChange: (id: string) => void;
}) {
  return (
    <div className="tabs tool-tabs" role="tablist" aria-label={label}>
      {tabs.map(([id, text]) => (
        <button
          key={id}
          type="button"
          role="tab"
          aria-selected={id === value}
          className={id === value ? "tab active" : "tab"}
          onClick={() => onChange(id)}
        >
          {text}
        </button>
      ))}
    </div>
  );
}

/** What a toolkit section is given. */
export type ListProps = { projects: Project[]; onOpen: (id: string) => void };

export type Figure = { label: string; value: ReactNode; tone?: "bad" | "warn" | "good" };

/** Where things stand on a page, and what can be done with all of it. */
export function Toolbar({ figures = [], children }: { figures?: Figure[]; children?: ReactNode }) {
  return (
    <div className="tool-bar">
      <dl className="figures">
        {figures.map(({ label, value, tone }) => (
          <div key={label}>
            <dt>{label}</dt>
            <dd className={tone && `tone-${tone}`}>{value}</dd>
          </div>
        ))}
      </dl>
      {children && <div className="actions">{children}</div>}
    </div>
  );
}

/** How far through the projects a page has read. */
export function Progress({ label, done, total }: { label: string; done: number; total: number }) {
  return (
    <div className="operation reading" role="status">
      <span>
        {label} {done} of {total}
      </span>
      <progress max={total || 1} value={done} aria-label={label} />
    </div>
  );
}

/** Nothing to act on, said with what was looked at so it does not read as broken. */
export function Clear({ title, children }: { title: string; children: ReactNode }) {
  return (
    <div className="tool-clear">
      <CircleCheck size={20} aria-hidden />
      <div>
        <h3>{title}</h3>
        <p>{children}</p>
      </div>
    </div>
  );
}

/** A batch started from this page: how far it has got, then how each project went. */
export function Results({ batches }: { batches: string[] }) {
  const { batches: running, results } = useToolkit();
  return (
    <>
      {batches.map((key) => {
        const now = running.find((b) => b.key === key);
        if (now)
          return (
            <section key={key} className="outcome" aria-label={now.title}>
              <header>
                <strong>{now.title}</strong>
                <span className="muted" role="status">
                  {now.stopping ? "Stopping" : `${now.current} · ${now.done + 1} of ${now.total}`}
                </span>
                <button type="button" className="button small" onClick={() => stopBatch(now.id)}>
                  Stop
                </button>
              </header>
              <div className="operation">
                <progress max={now.total} value={now.done} aria-label={now.title} />
              </div>
            </section>
          );
        const last = results[key];
        if (!last) return null;
        const failed = last.lines.filter((l) => !l.ok).length;
        return (
          <section key={key} className="outcome" aria-label={`${last.title} results`}>
            <header>
              <strong>{last.title}</strong>
              <span className="muted">
                {last.stopped ? "Stopped. " : ""}
                {[
                  last.lines.length > failed && `${plural(last.lines.length - failed, "project")} done`,
                  failed && `${failed} failed`,
                ]
                  .filter(Boolean)
                  .join(", ")}
              </span>
              <button type="button" className="text-button" onClick={() => dismissResult(key)}>
                Dismiss
              </button>
            </header>
            <ul>
              {last.lines.map((line) => (
                <li key={line.id}>
                  {line.warn ? (
                    <TriangleAlert size={14} className="tone-warn" aria-label="To look at" />
                  ) : line.ok ? (
                    <CircleCheck size={14} className="tone-good" aria-label="Done" />
                  ) : (
                    <CircleX size={14} className="tone-bad" aria-label="Failed" />
                  )}
                  <strong>{line.name}</strong>
                  <span>{line.note}</span>
                </li>
              ))}
            </ul>
          </section>
        );
      })}
    </>
  );
}

/** One project's line: who, where it stands, what can be done, and any detail below. */
export function Row({
  project,
  note,
  actions,
  children,
  checked,
  onCheck,
  onOpen,
}: {
  project: Project;
  note?: ReactNode;
  actions?: ReactNode;
  children?: ReactNode;
  checked?: boolean;
  onCheck?: (next: boolean) => void;
  onOpen: (id: string) => void;
}) {
  return (
    <li className="tool-row">
      <div className="row-line">
        {onCheck && (
          <input
            type="checkbox"
            aria-label={`Include ${project.name}`}
            checked={checked}
            onChange={(e) => onCheck(e.target.checked)}
          />
        )}
        <button type="button" className="row-name" onClick={() => onOpen(project.id)}>
          <Tile name={project.name} />
          <strong>{project.name}</strong>
        </button>
        <span className="row-note">{note}</span>
        {actions && <span className="row-actions">{actions}</span>}
      </div>
      {children}
    </li>
  );
}

export const Rows = ({ children }: { children: ReactNode }) => <ul className="tool-rows">{children}</ul>;

/** Projects worth working on: not archived, and still there. */
export const workable = (projects: Project[]) =>
  projects.filter((p) => p.lifecycle !== "archived" && !p.missing);

/** A new folder name for each project, no two alike, dated today. */
export function folderNames(projects: Project[], kind: string) {
  const day = new Date().toLocaleDateString("en-CA");
  const taken = new Set<string>();
  return new Map(
    projects.map((project) => {
      const slug = project.name.replace(/[^\w.-]+/g, "-");
      let name = `${slug}-${kind}-${day}`;
      for (let n = 2; taken.has(name.toLowerCase()); n++) name = `${slug}-${n}-${kind}-${day}`;
      taken.add(name.toLowerCase());
      return [project.id, name];
    }),
  );
}

export const plural = (count: number, word: string) => `${count} ${word}${count === 1 ? "" : "s"}`;

/** What each screen last read, so coming back to it is not a blank wait. */
const lastRead = new Map<string, Record<string, unknown>>();

/** Reads something for each project, a few at a time, filling in as they arrive. */
export function useEach<T>(
  name: string,
  projects: Project[],
  read: (project: Project) => Promise<T>,
  version: unknown = 0,
  /** Seconds a complete read stays good enough to show without reading again. */
  fresh = 0,
) {
  const [found, setFound] = useState(() => (lastRead.get(name) ?? {}) as Record<string, T>);
  useEffect(() => void lastRead.set(name, found), [name, found]);
  const [left, setLeft] = useState(projects.length);
  /** The projects whose last read failed. */
  const [failed, setFailed] = useState<ReadonlySet<string>>(new Set());
  /** Reads one project. One that fails is not listed, and counted, so it is never mistaken for a clean result. */
  const newest = useRef(new Map<string, number>());
  const readOne = async (project: Project, left = () => false) => {
    const { id } = project;
    const mine = (newest.current.get(id) ?? 0) + 1;
    newest.current.set(id, mine);
    // An answer that a later read has overtaken would put the old state back.
    const gone = () => left() || newest.current.get(id) !== mine;
    try {
      const value = await read(project);
      if (gone()) return true;
      setFound((all) => ({ ...all, [id]: value }));
      setFailed((all) => (all.has(id) ? new Set([...all].filter((other) => other !== id)) : all));
      return true;
    } catch {
      if (!gone()) {
        setFailed((all) => new Set([...all, id]));
        setFound(({ [id]: _, ...rest }) => rest as Record<string, T>);
      }
      return false;
    }
  };
  const key = projects.map((p) => `${p.id}:${p.root}`).join("|");
  useEffect(() => {
    let gone = false;
    const asked = `${key}|${String(version)}`;
    const before = complete.get(name);
    if (before?.asked === asked && Date.now() - before.at < fresh * 1000) return setLeft(0);
    complete.delete(name);
    const queue = [...projects];
    setLeft(queue.length);
    setFailed(new Set());
    let unread = 0;
    const worker = async () => {
      for (let next = queue.shift(); next && !gone; next = queue.shift()) {
        if (!(await readOne(next, () => gone))) unread++;
        if (!gone) setLeft((n) => n - 1);
      }
    };
    void Promise.all([worker(), worker(), worker()]).then(() => {
      if (!gone && !unread) complete.set(name, { asked, at: Date.now() });
    });
    return () => {
      gone = true;
    };
  }, [key, version]);
  return {
    found,
    failed: failed.size,
    reading: left > 0,
    /** For a progress bar. Counted by this read, as `found` still holds the last one's results. */
    progress: { done: Math.max(0, projects.length - left), total: projects.length },
    reread: readOne,
  };
}

export const Unread = ({ count }: { count: number }) =>
  count ? (
    <p className="tone-bad" role="alert">
      {plural(count, "project")} could not be read, so {count === 1 ? "it is" : "they are"} not shown.
    </p>
  ) : null;

/** The ticked projects. Everything starts ticked until the user chooses. */
export function useTicked(ids: string[], only: string | null = null) {
  const [chosen, setChosen] = useState<Record<string, boolean>>({});
  const ticked = (id: string) => chosen[id] ?? (only === null || only === id);
  return {
    ticked,
    tick: (id: string, next: boolean) => setChosen((all) => ({ ...all, [id]: next })),
    selected: ids.filter(ticked),
  };
}
