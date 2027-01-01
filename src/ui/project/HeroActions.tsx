import {
  Bot,
  Code,
  CopyPlus,
  Ellipsis,
  FileText,
  FolderOpen,
  Play,
  Plus,
  SlidersHorizontal,
  Square,
  Terminal,
  Trash2,
} from "lucide-react";
import { serviceName } from "../format";
import { Menu } from "../Menu";
import { usePrefs } from "../prefs";
import { ShortcutId, showKeys, useKeymap } from "../shortcuts";
import type { Project } from "../types";

export type OpenTarget = "editor" | "terminal" | "file-manager";

/** The buttons under a project's name: start or stop it, open it, and the rest. */
export function HeroActions({
  project,
  loading,
  unconfigured,
  profileName,
  services,
  running,
  starting,
  stopping,
  onDevelop,
  onOpen,
  onSettings,
  onAgentAccess,
  onHandover,
  onSaveTemplate,
  onRemove,
}: {
  project: Project;
  /** Its launch profiles are still being read. */
  loading: boolean;
  /** It has none yet. */
  unconfigured: boolean;
  profileName: string;
  /** The ids of the services that would start. */
  services: string[];
  running: boolean;
  starting: boolean;
  stopping: boolean;
  onDevelop: () => void;
  onOpen: (target: OpenTarget) => void;
  onSettings: () => void;
  onAgentAccess: () => void;
  onHandover: () => void;
  onSaveTemplate: () => void;
  onRemove: () => void;
}) {
  const prefs = usePrefs();
  const keymap = useKeymap();
  const hint = (id: ShortcutId) => (prefs.shortcutHints && keymap[id] ? ` (${showKeys(keymap[id])})` : "");
  return (
    <div className="actions hero-actions">
      {project.missing && (
        <button type="button" className="button primary large" onClick={onSettings}>
          <FolderOpen size={17} /> Point to new folder
        </button>
      )}
      <button
        type="button"
        className={
          unconfigured
            ? "button large setup-entry"
            : project.missing
              ? "button large"
              : "button primary large"
        }
        onClick={onDevelop}
        disabled={loading || stopping || (project.missing && !running)}
        title={!running && services.length ? `Starts ${services.map(serviceName).join(", ")}` : undefined}
      >
        {stopping ? (
          "Stopping"
        ) : unconfigured ? (
          <>
            <Plus size={17} /> Set up services
          </>
        ) : starting ? (
          <>
            <Square size={15} fill="currentColor" /> Cancel start
          </>
        ) : running ? (
          <>
            <Square size={15} fill="currentColor" /> Stop{hint("develop")}
          </>
        ) : (
          <>
            <Play size={17} fill="currentColor" />{" "}
            {profileName === "Develop" ? "Develop" : `Start ${profileName}`}
            {hint("develop")}
          </>
        )}
      </button>
      <button
        type="button"
        className="button large"
        disabled={project.missing}
        onClick={() => onOpen("editor")}
      >
        <Code size={19} /> Open IDE{hint("editor")}
      </button>
      <Menu
        label="More actions"
        className="button large square"
        items={[
          { label: "Open terminal", icon: Terminal, run: () => onOpen("terminal") },
          { label: "Show files", icon: FolderOpen, run: () => onOpen("file-manager") },
          { label: "Project settings", icon: SlidersHorizontal, run: onSettings },
          { label: "Coding agent access", icon: Bot, run: onAgentAccess },
          { label: "Handover report", icon: FileText, run: onHandover },
          { label: "Save as template", icon: CopyPlus, run: onSaveTemplate },
          { label: "Remove from library", icon: Trash2, danger: true, run: onRemove },
        ]}
      >
        <Ellipsis size={19} />
      </Menu>
    </div>
  );
}
