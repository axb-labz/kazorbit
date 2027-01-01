/** Things done from more than one screen, each asked about the same way. */
import { useCallback } from "react";
import { call } from "../api";
import { useUi } from "../common";
import type { Attention, OwnTemplate, Project, Step, TaskKind } from "../types";
import { rescanProject } from "../attentionStore";
import { openToolkit, startTask } from "./store";

const listed = (steps: Step[]) =>
  steps.map((s) => (s.folder ? `${s.command}  (in ${s.folder})` : s.command)).join("\n");

const ASK: Partial<Record<TaskKind, { title: string; body: string; confirm: string }>> = {
  install: {
    title: "Install dependencies?",
    body: "This downloads packages and runs their install scripts, as it would in your terminal.",
    confirm: "Install",
  },
  push: {
    title: "Push to the remote?",
    body: "Your commits leave this computer. The project's own pre-push checks run.",
    confirm: "Push",
  },
};

export function useProjectActions() {
  const { ask, attempt, fail, notify } = useUi();

  /** Runs one task, asking first when it changes something beyond reading. */
  const run = useCallback(
    async (project: Project, kind: TaskKind) => {
      const question = ASK[kind];
      try {
        if (question) {
          const steps = await call<Step[]>("task_plan", { projectId: project.id, kind });
          if (!steps.length) return notify("There is nothing to run for this project");
          const sure = await ask({ ...question, body: `${question.body}\n\n${listed(steps)}` });
          if (sure === null) return;
        }
        const task = await startTask(project.id, kind);
        // What needed attention may be fixed now, or newly there.
        if (kind !== "audit" && kind !== "outdated") void rescanProject(project.id);
        if (task.state === "done") notify(`${task.title}: ${task.summary}`);
        // Git says why on its last line; the summary only counts what ran.
        const git = kind === "fetch" || kind === "pull" || kind === "push";
        if (task.state === "failed") fail((git && task.lines.at(-1)) || task.summary, `${task.title} failed`);
        return task;
      } catch (e) {
        fail(e, "That could not be started");
      }
    },
    [ask, fail, notify],
  );

  const open = useCallback(
    (project: Project, action: "editor" | "terminal" | "file-manager") =>
      void attempt(() => call("open_project_action", { action, path: project.root }), "Could not open it"),
    [attempt],
  );

  const saveTemplate = useCallback(
    async (project: Project) => {
      const name = await ask({
        title: "Save as a template",
        body: "A copy of this project's own files, to start other projects from. Dependencies, build output, Git history, environment files and keys are left out.",
        confirm: "Save template",
        input: { label: "Name", value: project.name },
      });
      if (!name?.trim()) return false;
      const saved = await attempt(async () => {
        const template = await call<OwnTemplate>("keep_template", { projectId: project.id, name });
        const links = template.left_behind;
        notify(
          links
            ? `Template saved, without ${links} link${links === 1 ? "" : "s"} that templates cannot hold`
            : "Template saved",
        );
      }, "The template could not be saved");
      return saved;
    },
    [ask, attempt, notify],
  );

  return { run, open, saveTemplate };
}

/** The one button worth offering for a finding, if there is one. */
export function useFindingFix(onOpen: (id: string) => void) {
  const { run, open } = useProjectActions();
  return (item: Attention, project: Project): [string, () => void] | null => {
    switch (item.kind === "service" ? "open" : item.action) {
      case "push":
        return ["Push", () => void run(project, "push")];
      case "install":
        return ["Install", () => void run(project, "install")];
      case "editor":
        return ["Open in editor", () => open(project, "editor")];
      case "terminal":
        return ["Terminal", () => open(project, "terminal")];
      case "clean":
        return ["Clean up", () => openToolkit("maintain", "clean", project.id)];
      case "open":
      case "checks":
      case "folder":
        return ["Open", () => onOpen(project.id)];
      default:
        return null;
    }
  };
}
