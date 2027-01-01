/** The app: which screen is shown, and the state they share. */
import { useCallback, useEffect, useRef, useState } from "react";
import { FolderPlus, FolderSearch } from "lucide-react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { call, errorText, isDesktop, pickFolder } from "./ui/api";
import { AgentsPage } from "./ui/AgentsPage";
import { forgetRecovered } from "./ui/attentionStore";
import { Logo, Modal, UiProvider, useUi } from "./ui/common";
import { Prefs, exclusionList, getPrefs, setPref, usePrefs } from "./ui/prefs";
import { ProjectView } from "./ui/ProjectView";
import { Running } from "./ui/Running";
import { SettingsView } from "./ui/Settings";
import { Command, PAGE_TITLES, Rail, SearchBox, TitleBar, VIEWS, View } from "./ui/Shell";
import { useShortcut } from "./ui/shortcuts";
import { Sidebar } from "./ui/Sidebar";
import { useQuickActions } from "./ui/quickActions";
import { useArchiveBusy, useArchiveWatch } from "./ui/tabs/Storage";
import { runDue } from "./ui/toolkit/routines";
import { OPEN_EVENT, openToolkit, useToolkit } from "./ui/toolkit/store";
import { Toolkit } from "./ui/toolkit/Toolkit";
import { serviceName } from "./ui/format";
import { isActive, serviceTone } from "./ui/status";
import "./ui/toolkit/journal";
import type { Collection, Project, Run, ScanReport } from "./ui/types";
import { canBackUp, canCleanUp, libraryFolder } from "./ui/platform";

/** "system" resolved to what the desktop asks for, and followed when it changes. */
function useTheme(choice: Prefs["theme"]): "dark" | "light" {
  const query = window.matchMedia("(prefers-color-scheme: light)");
  const [systemLight, setSystemLight] = useState(query.matches);
  useEffect(() => {
    const changed = (event: MediaQueryListEvent) => setSystemLight(event.matches);
    query.addEventListener("change", changed);
    return () => query.removeEventListener("change", changed);
  }, []);
  return choice === "system" ? (systemLight ? "light" : "dark") : choice;
}

const firstView = (): View => {
  const { startView } = getPrefs();
  if (startView !== "last") return startView;
  const last = localStorage.getItem("kazorbit-last-view");
  return VIEWS.some((v) => v.id === last) ? (last as View) : "library";
};

function Library() {
  const { ask, attempt, fail, notify } = useUi();
  const prefs = usePrefs();
  const [projects, setProjects] = useState<Project[] | null>(null);
  const [collections, setCollections] = useState<Collection[]>([]);
  const [loadError, setLoadError] = useState("");
  const [selectedId, setSelectedId] = useState<string | null>(() =>
    localStorage.getItem("kazorbit-selected"),
  );
  const [view, setView] = useState<View>(firstView);
  const [runs, setRuns] = useState<Run[]>([]);
  const [agentFocus, setAgentFocus] = useState<string | null>(null);
  const [scanning, setScanning] = useState(false);
  const theme = useTheme(prefs.theme);
  const otherTheme = theme === "dark" ? "light" : "dark";

  useEffect(() => {
    document.documentElement.dataset.theme = theme;
    document.documentElement.dataset.accent = prefs.accent;
  }, [theme, prefs.accent]);
  useEffect(() => {
    if (isDesktop)
      void getCurrentWebview()
        .setZoom(prefs.zoom)
        .catch(() => undefined);
  }, [prefs.zoom]);
  useEffect(() => localStorage.setItem("kazorbit-last-view", view), [view]);
  // A link into another page applies once; coming back later starts at the top.
  useEffect(() => {
    if (view !== "agents") setAgentFocus(null);
  }, [view]);

  const reload = useCallback(async () => {
    try {
      const [nextProjects, nextCollections] = await Promise.all([
        call<Project[]>("list_projects", { query: null, lifecycle: null, sort: "name" }),
        call<Collection[]>("list_collections"),
      ]);
      setProjects(nextProjects);
      setCollections(nextCollections);
      setLoadError("");
    } catch (e) {
      setLoadError(errorText(e, "Your library could not be read"));
    }
  }, []);
  useEffect(() => void reload(), [reload]);

  const polling = useRef(false);
  const askedAgain = useRef(false);
  const refreshRuns = useCallback(() => {
    // The answer on its way may be from before whatever asked just now.
    if (polling.current) return void (askedAgain.current = true);
    polling.current = true;
    call<Run[]>("list_runs")
      .then((next) => setRuns((old) => (JSON.stringify(old) === JSON.stringify(next) ? old : next)))
      .catch(() => undefined)
      .finally(() => {
        polling.current = false;
        if (!askedAgain.current) return;
        askedAgain.current = false;
        refreshRuns();
      });
  }, []);
  useEffect(() => {
    refreshRuns();
    const timer = window.setInterval(refreshRuns, 1000);
    return () => window.clearInterval(timer);
  }, [refreshRuns]);

  useEffect(() => forgetRecovered(runs), [runs]);

  // Says so when something that was up falls over, wherever you are looking.
  const wasUp = useRef(new Set<string>());
  useEffect(() => {
    const up = new Set<string>();
    for (const run of runs) {
      for (const service of run.services) {
        const id = `${run.project_id}|${run.kind}|${service.id}`;
        if (service.state === "running") up.add(id);
        else if (serviceTone(service) === "bad" && wasUp.current.has(id)) {
          const project = projects?.find((p) => p.id === run.project_id)?.name ?? "A project";
          const name = run.kind === "script" ? run.name : serviceName(service.id);
          fail(`${project}: ${name} failed. Its log says why`, "A service failed");
        }
      }
    }
    wasUp.current = up;
  }, [runs, projects, fail]);

  useShortcut("view-library", () => setView("library"));
  useShortcut("view-running", () => setView("running"));
  useShortcut("view-toolkit", () => setView("toolkit"));
  useShortcut("view-agents", () => setView("agents"));
  useShortcut("view-settings", () => setView("settings"));
  useShortcut("theme", () => setPref("theme", otherTheme));

  const shown =
    projects?.find((p) => p.id === selectedId) ??
    projects?.find((p) => p.lifecycle !== "archived") ??
    projects?.[0] ??
    null;

  // Re-read stacks and Git state for whichever project is opened.
  const shownId = shown?.id;
  useEffect(() => {
    if (!shownId) return;
    // The first one shown stays shown, even once it is archived. One chosen
    // before the list has it, such as a new project, is waited for.
    setSelectedId((chosen) => chosen ?? shownId);
    localStorage.setItem("kazorbit-selected", shownId);
    let gone = false;
    call<Project>("refresh_project", { id: shownId })
      .then((fresh) => setProjects((all) => all?.map((p) => (p.id === fresh.id ? fresh : p)) ?? all))
      // One removed while it was being read has nothing to report.
      .catch((e) => !gone && fail(e, "Could not refresh the project"));
    return () => {
      gone = true;
    };
  }, [shownId, fail]);

  const select = useCallback((id: string) => {
    setSelectedId(id);
    setView("library");
    void call("mark_opened", { id }).catch(() => undefined);
  }, []);

  // Other screens can ask for a place in the toolkit.
  useEffect(() => {
    const open = () => setView("toolkit");
    window.addEventListener(OPEN_EVENT, open);
    return () => window.removeEventListener(OPEN_EVENT, open);
  }, []);
  // Nothing a click starts may fail without a word, such as a folder dialog that will not open.
  useEffect(() => {
    const missed = (event: PromiseRejectionEvent) => {
      fail(event.reason, "That did not work");
    };
    window.addEventListener("unhandledrejection", missed);
    return () => window.removeEventListener("unhandledrejection", missed);
  }, [fail]);
  const routinesRun = useRef(false);
  useEffect(() => {
    if (routinesRun.current || !projects?.length) return;
    routinesRun.current = true;
    void runDue(projects);
  }, [projects]);

  const addPaths = async (paths: string[]) => {
    let added: Project | null = null;
    for (const path of paths) {
      await attempt(async () => {
        added = await call<Project>("add_folder", { path });
        notify(`Added ${added.name}`);
      }, "That folder could not be added");
    }
    await reload();
    if (added) select((added as Project).id);
  };
  const addFolder = async () => {
    await attempt(async () => {
      const path = await pickFolder("Add a project folder");
      if (path) await addPaths([path]);
    }, "That folder could not be added");
  };

  // A folder dropped onto the window is added like one that was picked.
  const dropped = useRef(addPaths);
  dropped.current = addPaths;
  useEffect(() => {
    if (!isDesktop) return;
    let off: (() => void) | undefined;
    let gone = false;
    getCurrentWebview()
      .onDragDropEvent((event) => {
        // Opening the project it adds would close a dialog and what was typed in it.
        if (event.payload.type === "drop" && !document.querySelector('[role="dialog"]'))
          void dropped.current(event.payload.paths);
      })
      .then((unlisten) => (gone ? unlisten() : (off = unlisten)))
      .catch(() => undefined);
    return () => {
      gone = true;
      off?.();
    };
  }, []);

  const scan = async () => {
    await attempt(async () => {
      const path = await pickFolder("Choose a folder to scan for projects");
      if (!path) return;
      setScanning(true);
      const report = await call<ScanReport>("scan_root", {
        path,
        maxDepth: getPrefs().scanDepth,
        exclusions: exclusionList(),
      });
      await reload();
      const count = report.projects.length;
      const skipped = [
        report.skipped.length ? `, ${report.skipped.length} folders skipped` : "",
        report.removed
          ? `, ${report.removed} you removed before left out (add a folder to bring it back)`
          : "",
      ].join("");
      notify(
        report.canceled
          ? "Scan stopped"
          : count
            ? `Found ${count} project${count === 1 ? "" : "s"}${skipped}`
            : `No projects found${skipped}`,
      );
    }, "The scan failed");
    setScanning(false);
  };

  useShortcut("add-folder", () => void addFolder());

  const commands: Command[] = [
    { label: "Add project folder", run: () => void addFolder() },
    { label: "Scan a folder for projects", run: () => void scan() },
    ...VIEWS.map((v) => ({ label: `Go to ${v.label.toLowerCase()}`, run: () => setView(v.id) })),
    ...(canCleanUp ? [{ label: "Clean up projects", run: () => openToolkit("maintain", "clean") }] : []),
    { label: "Fetch and push repositories", run: () => openToolkit("maintain", "git") },
    { label: "Audit packages", run: () => openToolkit("maintain", "dependencies") },
    { label: "Check every project's health", run: () => openToolkit("diagnose", "health") },
    { label: "Show listening ports", run: () => openToolkit("diagnose", "ports") },
    { label: "New project", run: () => openToolkit("create", "new") },
    { label: `Use ${otherTheme} theme`, run: () => setPref("theme", otherTheme) },
  ];

  const quick = useQuickActions({
    runs,
    onOpen: select,
    onChanged: () => void reload(),
    onRunsChanged: refreshRuns,
  });
  const projectCommands = quick.commandsFor(projects ?? []);

  const runningIds = new Set(runs.filter(isActive).map((r) => r.project_id));
  const failedIds = new Set(
    runs.filter((r) => r.services.some((s) => serviceTone(s) === "bad")).map((r) => r.project_id),
  );
  const { tasks, batches } = useToolkit();
  const archiving = useArchiveBusy();
  useArchiveWatch();
  // Everything that closing the app would cut off.
  const anyRunning =
    runningIds.size > 0 || batches.length > 0 || archiving || tasks.some((t) => t.state === "running");

  const [closing, setClosing] = useState(false);
  // Only listens while something is running, so closing is otherwise untouched.
  useEffect(() => {
    if (!isDesktop || !anyRunning) return;
    let off: (() => void) | undefined;
    let gone = false;
    let asking = false;
    getCurrentWindow()
      .onCloseRequested(async (event) => {
        event.preventDefault();
        if (asking) return;
        asking = true;
        const sure = prefs.warnOnClose
          ? await ask({
              title: "Close Kazorbit?",
              body: `Something is still running. Dev servers, scripts, installs${canBackUp ? " and backups" : ""} stop when Kazorbit closes.`,
              confirm: "Close Kazorbit",
            })
          : "";
        if (sure === null) {
          asking = false;
          return;
        }
        setClosing(true);
        // If it cannot be asked to, the window is closed all the same.
        await call("quit").catch(() => getCurrentWindow().destroy());
      })
      .then((unlisten) => (gone ? unlisten() : (off = unlisten)))
      .catch(() => undefined);
    return () => {
      gone = true;
      off?.();
    };
  }, [prefs.warnOnClose, anyRunning, ask]);
  const projectLayout = view === "library";

  let content;
  if (loadError) {
    content = (
      <main className="page" role="alert">
        <h1>Your library could not be opened</h1>
        <p>{loadError}</p>
        <p className="muted">
          Your project folders are not affected. The library is kept in <code>{libraryFolder}</code>.
        </p>
        <div className="actions">
          <button type="button" className="button primary" onClick={() => void reload()}>
            Try again
          </button>
          <button
            type="button"
            className="button"
            onClick={() =>
              void attempt(() => navigator.clipboard.writeText(loadError), "Could not copy it", "Copied")
            }
          >
            Copy error
          </button>
        </div>
      </main>
    );
  } else if (!projects) {
    content = (
      <main className="page">
        <p className="muted" role="status">
          Opening your library
        </p>
      </main>
    );
  } else if (view === "running") {
    content = (
      <Running
        projects={projects}
        runs={runs}
        onOpen={select}
        onLibrary={() => setView("library")}
        refreshRuns={refreshRuns}
      />
    );
  } else if (view === "toolkit") {
    content = (
      <Toolkit
        projects={projects}
        collections={collections}
        runs={runs}
        refreshRuns={refreshRuns}
        onOpen={select}
        onView={setView}
        onChanged={() => void reload()}
        onAdd={() => void addFolder()}
        onScan={() => void scan()}
      />
    );
  } else if (view === "agents") {
    content = <AgentsPage projects={projects} collections={collections} focus={agentFocus} />;
  } else if (view === "settings") {
    content = <SettingsView onAdd={() => void addFolder()} onScan={() => void scan()} />;
  } else if (projects.length === 0) {
    content = (
      <main className="empty">
        <Logo size={72} />
        <h1>Bring your first project into orbit</h1>
        <p>
          Add one folder, or scan the folder where you keep your code. You can also drop a folder here.
          Nothing is run and nothing is moved.
        </p>
        <div className="actions">
          <button type="button" className="button primary large" onClick={() => void addFolder()}>
            <FolderPlus size={17} /> Add project folder
          </button>
          <button type="button" className="button large" onClick={() => void scan()}>
            <FolderSearch size={17} /> Scan a folder
          </button>
        </div>
      </main>
    );
  } else if (shown) {
    content = (
      <ProjectView
        // Started over when the folder changes, so nothing is read from the old one.
        key={`${shown.id}:${shown.root}`}
        project={shown}
        collections={collections}
        runs={runs}
        refreshRuns={refreshRuns}
        onChanged={() => void reload()}
        onAgentAccess={() => {
          setAgentFocus(shown.id);
          setView("agents");
        }}
        onRemoved={() => {
          setSelectedId(null);
          void reload();
        }}
      />
    );
  }

  return (
    <div className="app">
      <TitleBar />
      <Rail view={view} onView={setView} running={runningIds.size} failed={failedIds.size > 0} />
      <div className="workspace">
        <div className="topbar">
          {/* The project view is headed by the project's own name. */}
          {projectLayout ? (
            <p className="page-title">{PAGE_TITLES[view]}</p>
          ) : (
            <h1 className="page-title">{PAGE_TITLES[view]}</h1>
          )}
          <SearchBox
            projects={projects ?? []}
            commands={commands}
            extra={projectCommands}
            onProject={select}
          />
        </div>
        <div className={projectLayout ? "columns" : "columns single"}>
          {projectLayout && (
            <Sidebar
              projects={projects ?? []}
              collections={collections}
              selectedId={shown?.id ?? null}
              runningIds={runningIds}
              failedIds={failedIds}
              menuFor={quick.menuFor}
              onSelect={select}
              onAdd={() => void addFolder()}
              onScan={() => void scan()}
              onChanged={() => void reload()}
            />
          )}
          {content}
        </div>
      </div>
      {closing && (
        <Modal title="Closing" sticky onClose={() => undefined}>
          <p role="status">Stopping what is running. Kazorbit closes when that is done.</p>
        </Modal>
      )}
      {scanning && (
        <Modal title="Scanning" sticky onClose={() => void call("cancel_scan")}>
          <p role="status">Looking for projects. Nothing in the folder is run.</p>
          <div className="actions end">
            <button type="button" className="button" onClick={() => void call("cancel_scan")}>
              Stop scan
            </button>
          </div>
        </Modal>
      )}
    </div>
  );
}

export default function App() {
  return (
    <UiProvider>
      <Library />
    </UiProvider>
  );
}
