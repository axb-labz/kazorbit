/** What can be done with a project without opening it: from a right click or the search field. */
import { Code, FolderOpen, Play, Square, Terminal, Trash2 } from "lucide-react";
import { call } from "./api";
import { useUi } from "./common";
import { tildePath } from "./format";
import { getPrefs } from "./prefs";
import type { MenuItem } from "./Menu";
import { isActive, stopFailureText } from "./status";
import type { Project, Run, ServiceProfile } from "./types";

export function useQuickActions({
  runs,
  onOpen,
  onChanged,
  onRunsChanged,
}: {
  runs: Run[];
  onOpen: (id: string) => void;
  onChanged: () => void;
  onRunsChanged: () => void;
}) {
  const { ask, attempt, fail, notify } = useUi();
  const running = (project: Project) =>
    runs.some((r) => r.project_id === project.id && r.kind === "profile" && isActive(r));

  const start = async (project: Project) => {
    onOpen(project.id);
    await attempt(async () => {
      const profiles = await call<ServiceProfile[]>("list_service_profiles", { projectId: project.id });
      const chosen = localStorage.getItem(`kazorbit-profile-${project.id}`);
      const profile = profiles.find((p) => p.id === chosen) ?? profiles[0];
      if (!profile) return notify(`Set up services for ${project.name} first`);
      onRunsChanged();
      await call("launch_service_profile", { profileId: profile.id });
    }, "The services could not be started");
    onRunsChanged();
  };

  const stop = async (project: Project) => {
    await attempt(async () => {
      const after = await call<Run | null>("stop_service_profile", { projectId: project.id });
      const problem = stopFailureText(after);
      if (problem) fail(problem, "A stop command failed");
    }, "Could not stop the services");
    onRunsChanged();
  };

  const askToStop = async (project: Project) => {
    if (getPrefs().confirmStop) {
      const sure = await ask({ title: `Stop ${project.name}?`, confirm: "Stop" });
      if (sure === null) return;
    }
    await stop(project);
  };

  const open = (project: Project, action: "editor" | "terminal" | "file-manager") =>
    void attempt(() => call("open_project_action", { action, path: project.root }), "Could not open it");

  const remove = async (project: Project) => {
    const sure = await ask({
      title: `Remove ${project.name}?`,
      body: "It leaves your library. Files on disk are not changed.",
      confirm: "Remove",
      danger: true,
    });
    if (sure === null) return;
    if (running(project)) await stop(project);
    if (await attempt(() => call("remove_project", { id: project.id }), "Could not remove the project")) {
      notify("Removed from the library");
      onChanged();
    }
  };

  const menuFor = (project: Project): MenuItem[] => [
    running(project)
      ? { label: "Stop", icon: Square, run: () => void askToStop(project) }
      : { label: "Start", icon: Play, run: () => void start(project) },
    ...(project.missing
      ? []
      : [
          { label: "Open in editor", icon: Code, run: () => open(project, "editor") },
          { label: "Open terminal", icon: Terminal, run: () => open(project, "terminal") },
          { label: "Show files", icon: FolderOpen, run: () => open(project, "file-manager") },
        ]),
    { label: "Remove from library", icon: Trash2, danger: true, run: () => void remove(project) },
  ];

  const commandsFor = (projects: Project[]) => {
    const usable = projects.filter((p) => !p.missing && p.lifecycle !== "archived");
    return usable.flatMap((project) => {
      // Two projects may share a name, and starting the wrong one matters.
      const shared = usable.some((p) => p.id !== project.id && p.name === project.name);
      const note = shared ? tildePath(project.root) : "";
      return [
        running(project)
          ? { label: `Stop ${project.name}`, note, run: () => void askToStop(project) }
          : { label: `Start ${project.name}`, note, run: () => void start(project) },
        { label: `Open ${project.name} in editor`, note, run: () => open(project, "editor") },
        { label: `Open terminal in ${project.name}`, note, run: () => open(project, "terminal") },
      ];
    });
  };

  return { menuFor, commandsFor };
}
