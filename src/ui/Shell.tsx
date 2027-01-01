/** The window frame: title bar, search and the icon rail. */
import { useEffect, useMemo, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  Bot,
  Layers,
  LucideIcon,
  Minus,
  Search,
  Settings,
  Square,
  SquareTerminal,
  X,
  Box,
} from "lucide-react";
import { isDesktop } from "./api";
import { Logo, Tile } from "./common";
import { tildePath } from "./format";
import { isMac } from "./platform";
import { showKeys, useKeymap, useShortcut } from "./shortcuts";
import type { Project } from "./types";

export type View = "library" | "running" | "toolkit" | "agents" | "settings";

export const PAGE_TITLES: Record<View, string> = {
  library: "Project browser",
  running: "Running",
  toolkit: "Developer toolkit",
  agents: "Agents",
  settings: "Settings",
};

export function TitleBar() {
  const control = (action: "minimize" | "toggleMaximize" | "close") => () => {
    if (isDesktop) void getCurrentWindow()[action]();
  };
  return (
    <header className={isMac ? "titlebar traffic-lights" : "titlebar"} data-tauri-drag-region>
      <Logo size={34} />
      <span className="wordmark" data-tauri-drag-region>
        Kazorbit
      </span>
      <span className="title-rule" />
      <span className="title-note" data-tauri-drag-region>
        Your projects orbit
      </span>
      {/* A Mac keeps its own buttons, at the other end. */}
      {!isMac && (
        <div className="window-controls">
          <button type="button" onClick={control("minimize")} aria-label="Minimize window">
            <Minus size={18} />
          </button>
          <button type="button" onClick={control("toggleMaximize")} aria-label="Maximize window">
            <Square size={15} />
          </button>
          <button type="button" className="window-close" onClick={control("close")} aria-label="Close window">
            <X size={19} />
          </button>
        </div>
      )}
    </header>
  );
}

export const VIEWS: { id: View; label: string; icon: LucideIcon }[] = [
  { id: "library", label: "Library", icon: Layers },
  { id: "running", label: "Running", icon: SquareTerminal },
  { id: "toolkit", label: "Toolkit", icon: Box },
  { id: "agents", label: "Agents", icon: Bot },
  { id: "settings", label: "Settings", icon: Settings },
];

export function Rail({
  view,
  onView,
  running,
  failed,
}: {
  view: View;
  onView: (v: View) => void;
  running: number;
  failed: boolean;
}) {
  const keymap = useKeymap();
  return (
    <nav className="rail" aria-label="Primary">
      {VIEWS.map(({ id, label, icon: Icon }) => (
        <button
          key={id}
          type="button"
          className={view === id ? "rail-item active" : "rail-item"}
          aria-current={view === id ? "page" : undefined}
          aria-label={label}
          title={keymap[`view-${id}`] ? `${label} (${showKeys(keymap[`view-${id}`])})` : label}
          onClick={() => onView(id)}
        >
          <Icon size={22} strokeWidth={1.75} />
          {id === "running" && (running > 0 || failed) && (
            <span className={failed ? "rail-badge bad" : "rail-badge"}>{failed ? "!" : running}</span>
          )}
        </button>
      ))}
    </nav>
  );
}

export type Command = { label: string; note?: string; run: () => void };

/** Search field that doubles as the command palette. */
export function SearchBox({
  projects,
  commands,
  extra,
  onProject,
}: {
  projects: Project[];
  commands: Command[];
  /** Offered only once something is typed, as there are several per project. */
  extra: Command[];
  onProject: (id: string) => void;
}) {
  const [query, setQuery] = useState("");
  const [open, setOpen] = useState(false);
  const [active, setActive] = useState(0);
  const input = useRef<HTMLInputElement>(null);

  const keymap = useKeymap();
  useShortcut("search", () => {
    input.current?.focus();
    setOpen(true);
  });

  const results = useMemo(() => {
    const needle = query.trim().toLowerCase();
    const found = projects
      .filter((p) => [p.name, p.root, ...p.stacks, ...p.tags].join(" ").toLowerCase().includes(needle))
      .slice(0, 8)
      .map((p) => ({
        key: p.id,
        title: p.name,
        note: tildePath(p.root),
        tile: p.name,
        run: () => onProject(p.id),
      }));
    const actions = [...commands, ...(needle.length > 1 ? extra.slice() : [])]
      .filter((c) => c.label.toLowerCase().includes(needle))
      .slice(0, 24)
      .map((c) => ({ key: `${c.label} ${c.note}`, title: c.label, note: c.note, tile: "", run: c.run }));
    return [...found, ...actions];
  }, [query, projects, commands, extra, onProject]);

  // The list scrolls, so the keyboard's choice is kept in sight.
  useEffect(() => {
    document.querySelector("#search-results [aria-selected=true]")?.scrollIntoView({ block: "nearest" });
  }, [active, open]);

  const choose = (index: number) => {
    const result = results[index];
    if (!result) return;
    setOpen(false);
    setQuery("");
    input.current?.blur();
    result.run();
  };

  return (
    <div className="search">
      <Search size={17} aria-hidden />
      <input
        ref={input}
        role="combobox"
        aria-expanded={open}
        aria-controls="search-results"
        aria-activedescendant={open && results[active] ? `search-result-${active}` : undefined}
        aria-label="Search projects and actions"
        placeholder={keymap.search ? `Search projects... (${showKeys(keymap.search)})` : "Search projects..."}
        value={query}
        spellCheck={false}
        onFocus={() => setOpen(true)}
        onBlur={() => setOpen(false)}
        onChange={(e) => {
          setQuery(e.target.value);
          setActive(0);
          setOpen(true);
        }}
        onKeyDown={(e) => {
          if (e.key === "ArrowDown" || e.key === "ArrowUp") {
            e.preventDefault();
            const step = e.key === "ArrowDown" ? 1 : -1;
            setActive((i) => (i + step + results.length) % Math.max(1, results.length));
          } else if (e.key === "Enter") {
            e.preventDefault();
            choose(active);
          } else if (e.key === "Escape") {
            setQuery("");
            input.current?.blur();
          }
        }}
      />
      {open && (
        <ul className="menu search-results" id="search-results" role="listbox">
          {results.length === 0 && <li className="muted menu-empty">Nothing matches</li>}
          {results.map((result, index) => (
            <li key={result.key} id={`search-result-${index}`} role="option" aria-selected={index === active}>
              <button
                type="button"
                className={index === active ? "menu-item active" : "menu-item"}
                onMouseDown={(e) => e.preventDefault()}
                onMouseEnter={() => setActive(index)}
                onClick={() => choose(index)}
              >
                {result.tile && <Tile name={result.tile} />}
                <span>{result.title}</span>
                <small>{result.note}</small>
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
