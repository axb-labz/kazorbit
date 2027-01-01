/** The toolkit front page: today and history. */
import { useEffect } from "react";
import { RotateCw } from "lucide-react";
import { DismissedToggle, Findings, WEIGHT, useShowDismissed } from "../Attention";
import { failuresOf, keyOf, scanAll, useAttention } from "../attentionStore";
import { Logo, Tile, useUi } from "../common";
import { timeAgo } from "../format";
import { isActive } from "../status";
import type { Attention, Project, Run } from "../types";
import { useFindingFix } from "./actions";
import { Toolbar, plural } from "./parts";
import { clearHistory, show, useToolkit } from "./store";

export type OverviewProps = {
  projects: Project[];
  runs: Run[];
  onOpen: (id: string) => void;
  onView: (view: "library" | "running") => void;
};

function Today({ projects, all, runs, onOpen, onView }: OverviewProps & { all: Project[] }) {
  const state = useAttention();
  const fix = useFindingFix(onOpen);
  const watched = projects.filter((p) => p.lifecycle !== "archived");
  // The whole library is looked over, so narrowing the scope forgets nothing.
  const library = all.filter((p) => p.lifecycle !== "archived");
  const key = library.map((p) => `${p.id}:${p.root}`).join("|");
  useEffect(() => {
    if (state.key !== key) void scanAll(library, key);
  }, [key]);

  const everything = [...failuresOf(runs), ...Object.values(state.found).flat(), ...state.ports];
  const isOpen = (item: Attention) => !state.dismissed.includes(keyOf(item));
  const ids = new Set(watched.map((p) => p.id));
  const hidden = everything.filter((item) => ids.has(item.project_id) && !isOpen(item)).length;
  const [showDismissed, toggleDismissed] = useShowDismissed(hidden);
  const groups = watched
    .map((project) => {
      const mine = everything.filter((item) => item.project_id === project.id);
      const open = mine.filter(isOpen);
      return {
        project,
        items: showDismissed ? mine : open,
        open,
        weight: open.reduce((sum, item) => sum + WEIGHT[item.level], 0),
      };
    })
    .sort((a, b) => b.weight - a.weight || a.project.name.localeCompare(b.project.name));
  const shown = groups.filter((group) => group.items.length > 0);
  const busy = state.at === null;
  // A project that could not be read is in neither count.
  const troubled = (g: (typeof groups)[number]) => g.open.some((item) => item.level !== "note");
  const flagged = groups.filter(troubled).length;
  // Notes are listed too, so they are counted apart and not called clear.
  const noted = groups.filter((g) => g.open.length > 0 && !troubled(g)).length;
  const ready = groups.filter((g) => state.found[g.project.id] && g.open.length === 0).length;
  const running = new Set(runs.filter(isActive).map((r) => r.project_id)).size;

  return (
    <>
      <Toolbar
        figures={[
          { label: "Projects", value: watched.length },
          { label: "Running", value: running },
          { label: "Need attention", value: busy ? "…" : flagged, tone: flagged ? "warn" : undefined },
          { label: "Notes only", value: busy ? "…" : noted },
          { label: "All clear", value: busy ? "…" : ready },
        ]}
      >
        <button type="button" className="button" onClick={() => onView("running")} disabled={!running}>
          Show running
        </button>
        <button type="button" className="button" onClick={() => show("diagnose", "health")}>
          Check health
        </button>
      </Toolbar>
      <div className="section-title">
        <h3>Needs attention</h3>
        <span className="muted" role="status">
          {busy ? `Checking ${state.done} of ${state.total}` : `checked ${timeAgo(state.at!)}`}
        </span>
        <div className="actions push-right">
          <DismissedToggle count={hidden} shown={showDismissed} onToggle={toggleDismissed} />
          <button
            type="button"
            className="button small"
            disabled={busy}
            onClick={() => void scanAll(library, key)}
          >
            <RotateCw size={14} /> Check again
          </button>
        </div>
      </div>
      {state.error && (
        <p className="notice bad" role="alert">
          {state.error}
        </p>
      )}
      {!busy && !state.error && shown.length === 0 && (
        <div className="empty">
          <Logo size={64} />
          <h2>Nothing needs you</h2>
          <p>
            {hidden
              ? "Nothing is left that you have not dismissed."
              : "Everything is committed, pushed and able to run."}
          </p>
        </div>
      )}
      <ul className="attention-list">
        {shown.map(({ project, items }) => (
          <li key={project.id}>
            <button type="button" className="attention-project" onClick={() => onOpen(project.id)}>
              <Tile name={project.name} />
              <strong>{project.name}</strong>
              <span>Open</span>
            </button>
            <Findings items={items} dismissed={state.dismissed} fix={(item) => fix(item, project)} />
          </li>
        ))}
      </ul>
      {!busy && shown.length > 0 && watched.length > shown.length && (
        <p className="muted">
          {plural(watched.length - shown.length, "other project")} with nothing to report.
        </p>
      )}
    </>
  );
}

function History() {
  const { history } = useToolkit();
  const { ask } = useUi();
  const clear = async () => {
    const sure = await ask({
      title: "Clear the history?",
      body: "The list is removed from this computer. Nothing it describes is undone.",
      confirm: "Clear",
      danger: true,
    });
    if (sure !== null) clearHistory();
  };
  if (!history.length)
    return <p className="muted">What Kazorbit does for you is listed here, newest first.</p>;
  return (
    <>
      <div className="tool-intro">
        <span className="muted">{plural(history.length, "entry").replace("entrys", "entries")}</span>
        <button type="button" className="text-button" onClick={() => void clear()}>
          Clear history
        </button>
      </div>
      <ul className="history">
        {history.map((entry, index) => (
          <li key={`${entry.at}-${index}`}>
            <span className={`dot dot-${entry.ok ? "good" : "warn"}`} aria-hidden />
            <div>
              <strong>{entry.title}</strong>
              <span>{entry.summary}</span>
            </div>
            <time>{timeAgo(entry.at)}</time>
          </li>
        ))}
      </ul>
    </>
  );
}

export function Overview(props: OverviewProps & { tab: string; all: Project[] }) {
  return props.tab === "history" ? <History /> : <Today {...props} />;
}
