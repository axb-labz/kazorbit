/** The settings screen. */
import { useCallback, useEffect, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import {
  AppWindow,
  FolderOpen,
  FolderPlus,
  FolderSearch,
  Info,
  Keyboard,
  Library,
  Palette,
  Server,
  ShieldCheck,
  SlidersHorizontal,
} from "lucide-react";
import { AboutPane } from "./AboutPane";
import { errorText, call, isDesktop, pickFile } from "./api";
import { ReadError, Panes, Segmented, SettingRow, Switch, radioKeys, useUi } from "./common";
import { KeyboardPane } from "./KeyboardPane";
import { ACCENTS, Prefs, START_VIEWS, ZOOMS, resetPrefs, setPref, usePrefs } from "./prefs";
import { resetShortcuts } from "./shortcuts";
import type { SettingsInfo } from "./types";
import { canBackUp, canCleanUp } from "./platform";

type Toggle = {
  [K in keyof Prefs]: Prefs[K] extends boolean ? K : never;
}[keyof Prefs];

const START_NAMES: Record<Prefs["startView"], string> = {
  last: "Where I left off",
  library: "Library",
  running: "Running",
  toolkit: "Toolkit",
  agents: "Agents",
};

export function SettingsView({ onAdd, onScan }: { onAdd: () => void; onScan: () => void }) {
  const { ask, attempt } = useUi();
  const prefs = usePrefs();
  const [info, setInfo] = useState<SettingsInfo | null>(null);
  const [version, setVersion] = useState("");

  const [unread, setUnread] = useState("");
  const read = useCallback(() => {
    call<SettingsInfo>("get_settings")
      .then((found) => {
        setInfo(found);
        setUnread("");
      })
      .catch((e) => setUnread(errorText(e, "Try again")));
  }, []);

  useEffect(() => {
    read();
    if (isDesktop)
      getVersion()
        .then(setVersion)
        .catch(() => undefined);
  }, [read]);

  const save = (change: Partial<SettingsInfo>) => {
    if (!info) return;
    const next = { ...info, ...change };
    setInfo(next);
    void attempt(
      async () => {
        const { editor, terminal, stop_background_on_exit } = next;
        const settings = { editor, terminal, stop_background_on_exit };
        try {
          await call("save_settings", { settings });
        } catch (e) {
          // Show what is really in effect.
          setInfo(info);
          throw e;
        }
      },
      "Could not save the settings",
      "Saved",
    );
  };

  const toggle = (name: Toggle, title: string, help: string) => (
    <SettingRow title={title} help={help}>
      <Switch label={title} checked={prefs[name]} onChange={(on) => setPref(name, on)} />
    </SettingRow>
  );

  const program = (title: string, help: string, key: "editor" | "terminal") => {
    if (!info) return null;
    const value = info[key];
    const detected = info[`detected_${key}`];
    const found = info[`${key}s`];
    return (
      <SettingRow title={title} help={help}>
        <select
          aria-label={title}
          value={value ?? ""}
          onChange={(e) => save({ [key]: e.target.value || null })}
        >
          <option value="">Automatic{detected ? ` (${detected})` : " (none found)"}</option>
          {[...new Set([...found, ...(value ? [value] : [])])].map((name) => (
            <option key={name}>{name}</option>
          ))}
        </select>
        <button
          type="button"
          className="button"
          aria-label={`Choose another ${title.toLowerCase()}`}
          onClick={() =>
            void attempt(async () => {
              const path = await pickFile(`Choose the ${title.toLowerCase()} program`);
              if (path) save({ [key]: path });
            }, "Could not choose a program")
          }
        >
          Other
        </button>
      </SettingRow>
    );
  };

  const restore = async () => {
    const sure = await ask({
      title: "Restore default preferences?",
      body: "Appearance, startup, tabs, warnings, scan options and shortcuts go back to how they started. Your projects and services are not touched.",
      confirm: "Restore",
    });
    if (sure === null) return;
    resetPrefs();
    resetShortcuts();
  };

  return (
    <main className="page settings">
      <Panes
        label="Settings categories"
        panes={[
          {
            id: "general",
            label: "General",
            icon: SlidersHorizontal,
            content: (
              <>
                <SettingRow title="Open Kazorbit on" help="The view you see when it starts.">
                  <select
                    aria-label="Open Kazorbit on"
                    value={prefs.startView}
                    onChange={(e) => setPref("startView", e.target.value as Prefs["startView"])}
                  >
                    {START_VIEWS.map((view) => (
                      <option key={view} value={view}>
                        {START_NAMES[view]}
                      </option>
                    ))}
                  </select>
                </SettingRow>
                <h3 className="group-title">Tabs on a project</h3>
                {toggle("scriptsTab", "Scripts", "Run what package.json, Composer and Cargo declare.")}
                {canBackUp || canCleanUp ? (
                  toggle("storageTab", "Storage", "Cleanup, backup and restore.")
                ) : (
                  <p className="hint">Backup, restore and disk cleanup are not available on Windows yet.</p>
                )}
                {toggle("attentionTab", "Needs attention", "What is unfinished or wrong in the project.")}
                {toggle("releaseTab", "Release", "What a public release still needs.")}
              </>
            ),
          },
          {
            id: "appearance",
            label: "Appearance",
            icon: Palette,
            content: (
              <>
                <SettingRow title="Theme" help="System follows your desktop's light or dark choice.">
                  <Segmented
                    label="Theme"
                    value={prefs.theme}
                    options={[
                      ["system", "System"],
                      ["dark", "Dark"],
                      ["light", "Light"],
                    ]}
                    onChange={(theme) => setPref("theme", theme)}
                  />
                </SettingRow>
                <SettingRow title="Accent" help="The colour of buttons and selections.">
                  <div className="swatches" role="radiogroup" aria-label="Accent" onKeyDown={radioKeys}>
                    {ACCENTS.map((accent) => (
                      <button
                        key={accent}
                        type="button"
                        role="radio"
                        aria-checked={prefs.accent === accent}
                        aria-label={accent}
                        title={accent.replace(/^./, (c) => c.toUpperCase())}
                        data-accent={accent}
                        onClick={() => setPref("accent", accent)}
                      />
                    ))}
                  </div>
                </SettingRow>
                <SettingRow title="Interface size" help="Makes text and controls larger or smaller.">
                  <Segmented
                    label="Interface size"
                    value={String(prefs.zoom)}
                    options={ZOOMS.map((zoom) => [String(zoom), `${Math.round(zoom * 100)}%`])}
                    onChange={(value) => setPref("zoom", Number(value) as Prefs["zoom"])}
                  />
                </SettingRow>
                {toggle("shortcutHints", "Shortcuts on buttons", "Show the keys beside the button's name.")}
              </>
            ),
          },
          {
            id: "open",
            label: "Open with",
            icon: AppWindow,
            content: (
              <>
                {unread && <ReadError what="Could not load the settings" error={unread} retry={read} />}
                {program("Editor", "Used by Open IDE.", "editor")}
                {program("Terminal", "Used by Open terminal.", "terminal")}
              </>
            ),
          },
          {
            id: "services",
            label: "Running services",
            icon: Server,
            content: (
              <>
                {unread && <ReadError what="Could not load the settings" error={unread} retry={read} />}
                <SettingRow
                  title="Stop container projects on close"
                  help="DDEV, Lando, Sail and Supabase keep running by themselves. When off, closing Kazorbit leaves them up and it finds them again next time."
                >
                  <Switch
                    label="Stop container projects on close"
                    checked={info?.stop_background_on_exit ?? false}
                    disabled={!info}
                    onChange={(on) => save({ stop_background_on_exit: on })}
                  />
                </SettingRow>
                {toggle(
                  "warnOnClose",
                  "Ask before closing while something runs",
                  "Dev servers and scripts are always stopped when Kazorbit closes.",
                )}
                {toggle(
                  "confirmStop",
                  "Ask before stopping a whole project",
                  "Stopping one service never asks.",
                )}
              </>
            ),
          },
          {
            id: "library",
            label: "Library",
            icon: Library,
            content: (
              <>
                <SettingRow title="Add projects" help="Nothing in a folder is run when it is added.">
                  <button type="button" className="button" onClick={onAdd}>
                    <FolderPlus size={16} /> Add folder
                  </button>
                  <button type="button" className="button" onClick={onScan}>
                    <FolderSearch size={16} /> Scan
                  </button>
                </SettingRow>
                <SettingRow title="Scan depth" help="How many folders deep a scan looks for projects.">
                  <select
                    aria-label="Scan depth"
                    value={prefs.scanDepth}
                    onChange={(e) => setPref("scanDepth", Number(e.target.value))}
                  >
                    {[1, 2, 3, 4, 5, 6].map((n) => (
                      <option key={n} value={n}>
                        {n} {n === 1 ? "folder" : "folders"}
                      </option>
                    ))}
                  </select>
                </SettingRow>
                <SettingRow
                  title="Folders to skip"
                  help="Extra folder names, separated by commas. Dependency and build folders are always skipped."
                >
                  <input
                    aria-label="Folders to skip"
                    value={prefs.scanExclusions}
                    placeholder="archive, old"
                    onChange={(e) => setPref("scanExclusions", e.target.value)}
                  />
                </SettingRow>
                {toggle("showArchived", "Show archived projects", "In the sidebar, under Archived.")}
              </>
            ),
          },
          { id: "keyboard", label: "Keyboard", icon: Keyboard, layout: "wide", content: <KeyboardPane /> },
          {
            id: "privacy",
            label: "Privacy and data",
            icon: ShieldCheck,
            content: (
              <>
                <p className="muted">
                  Kazorbit has no account and sends no telemetry. Adding, scanning or auto-detecting never
                  runs anything from a folder. Audits, Git syncing and generators use the network through your
                  own tools, only when you ask. Recent service output is kept in your library, with
                  secret-like values hidden. Coding agents see only what you share on the Agents page.
                </p>
                {info && (
                  <SettingRow title="Library folder" help={<code>{info.data_folder}</code>}>
                    <button
                      type="button"
                      className="button"
                      onClick={() =>
                        void attempt(
                          () =>
                            call("open_project_action", { action: "file-manager", path: info.data_folder }),
                          "Could not open the folder",
                        )
                      }
                    >
                      <FolderOpen size={16} /> Show
                    </button>
                  </SettingRow>
                )}
                <SettingRow title="Preferences" help="Put appearance, warnings and shortcuts back.">
                  <button type="button" className="button" onClick={() => void restore()}>
                    Restore defaults
                  </button>
                </SettingRow>
              </>
            ),
          },
          { id: "about", label: "About", icon: Info, content: <AboutPane version={version} /> },
        ]}
      />
    </main>
  );
}
