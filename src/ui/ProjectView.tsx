/** One project: its actions, tabs and services. */
import { useCallback, useEffect, useRef, useState } from "react";
import { call } from "./api";
import { AttentionTab, useOpenFindings } from "./Attention";
import { useProjectActions } from "./toolkit/actions";
import { scanProject } from "./attentionStore";
import { useUi } from "./common";
import { usePrefs } from "./prefs";
import { ProfileEditor } from "./ProfileEditor";
import { HeroActions, type OpenTarget } from "./project/HeroActions";
import { ProjectFacts } from "./project/ProjectFacts";
import { ProjectHeader } from "./project/ProjectHeader";
import { ProjectSettings } from "./ProjectSettings";
import { ServicesPanel, type ServiceCommand } from "./ServicesPanel";
import { addressOf, freeName } from "./services";
import { useShortcut } from "./shortcuts";
import { SetupDialog, useSetups } from "./Setups";
import { isActive, stopFailureText } from "./status";
import { TextDialog } from "./TextDialog";
import { LogsTab } from "./tabs/Logs";
import { ReadinessTab } from "./tabs/Readiness";
import { ReleaseTab } from "./tabs/Release";
import { ScriptsTab } from "./tabs/Scripts";
import { StorageTab } from "./tabs/Storage";
import { canBackUp, canCleanUp } from "./platform";
import type { Collection, Detail, Project, Run, ServiceProfile, ServiceSpec, Setup } from "./types";

const TABS = ["Readiness", "Logs", "Scripts", "Storage", "Needs attention", "Release"] as const;
type Tab = (typeof TABS)[number];

type Props = {
  project: Project;
  collections: Collection[];
  runs: Run[];
  refreshRuns: () => void;
  onChanged: () => void;
  onRemoved: () => void;
  onAgentAccess: () => void;
};

/** Mounted with a key per project, so no state can carry over to another one. */
export function ProjectView(props: Props) {
  const { project, collections, runs, refreshRuns, onChanged, onRemoved, onAgentAccess } = props;
  const { ask, attempt, fail, notify } = useUi();
  const prefs = usePrefs();
  const [detail, setDetail] = useState<Detail | null>(null);
  const [profiles, setProfiles] = useState<ServiceProfile[] | null>(null);
  const [profileId, setProfileId] = useState(() => localStorage.getItem(`kazorbit-profile-${project.id}`));
  const [chosenTab, setTab] = useState<Tab>("Readiness");
  const tabs = TABS.filter(
    (name) =>
      !(name === "Scripts" && !prefs.scriptsTab) &&
      !(name === "Storage" && !(prefs.storageTab && (canBackUp || canCleanUp))) &&
      !(name === "Needs attention" && !prefs.attentionTab) &&
      !(name === "Release" && !prefs.releaseTab),
  );
  const tab = tabs.includes(chosenTab) ? chosenTab : "Readiness";
  const [editor, setEditor] = useState<{
    profile: ServiceProfile | null;
    initial?: { name: string; services: ServiceSpec[] };
    focus?: string;
  } | null>(null);
  const [detecting, setDetecting] = useState(false);
  const [logSource, setLogSource] = useState("");
  const setups = useSetups(project.id);
  const findings = useOpenFindings(project.id, runs);
  useEffect(() => {
    if (prefs.attentionTab) void scanProject(project.id);
  }, [project.id, prefs.attentionTab]);
  const [settings, setSettings] = useState(false);
  const [handover, setHandover] = useState(false);
  const { saveTemplate } = useProjectActions();
  const [pending, setPending] = useState(false);
  const launching = useRef(false);
  const saving = useRef(false);

  const profile = profiles?.find((p) => p.id === profileId) ?? profiles?.[0] ?? null;
  const mine = runs.filter((r) => r.project_id === project.id);
  const run = mine.find((r) => r.kind === "profile");
  const script = mine.find((r) => r.kind === "script");
  const running = isActive(run);
  const stopping = run?.services.some((s) => s.health === "stopping") ?? false;
  // A finished run describes the profile it ran, not whichever is selected now.
  const shownRun = run && (running || run.profile_id === profile?.id) ? run : undefined;
  const shownProfile = profiles?.find((p) => p.id === shownRun?.profile_id) ?? profile;

  const loadDetail = useCallback(() => {
    call<Detail | null>("get_project", { id: project.id })
      .then(setDetail)
      .catch((e) => fail(e, "Could not open the project"));
  }, [project.id, fail]);
  const loadProfiles = useCallback(async () => {
    try {
      setProfiles(await call<ServiceProfile[]>("list_service_profiles", { projectId: project.id }));
    } catch (e) {
      setProfiles([]);
      fail(e, "Could not load the launch profiles");
    }
  }, [project.id, fail]);
  useEffect(() => {
    loadDetail();
    void loadProfiles();
  }, [loadDetail, loadProfiles]);

  const selectProfile = (id: string) => {
    setProfileId(id);
    localStorage.setItem(`kazorbit-profile-${project.id}`, id);
  };

  const launch = async (command: string, args: Record<string, unknown>) => {
    if (launching.current) return;
    launching.current = true;
    setPending(true);
    refreshRuns();
    await attempt(() => call(command, args), "The services could not be started");
    launching.current = false;
    setPending(false);
    refreshRuns();
  };

  const develop = () => {
    if (stopping) return;
    if (run?.state === "starting" || pending) {
      void attempt(() => call("cancel_service_start", { projectId: project.id }), "Could not cancel");
    } else if (running) {
      void askToStop();
    } else if (profile) {
      void launch("launch_service_profile", { profileId: profile.id });
    } else if (profiles) {
      setDetecting(true);
    }
  };

  // A setup the project brought with it keeps the name it was given there.
  const nameFor = (setup: Setup) =>
    freeName(profiles?.length || setup.id.startsWith("shared") ? setup.title : "Develop", profiles ?? []);
  const useSetup = async (setup: Setup) => {
    // A second click before the first has saved would be refused as a duplicate.
    if (saving.current) return;
    saving.current = true;
    setDetecting(false);
    await attempt(async () => {
      const saved = await call<ServiceProfile>("save_service_profile", {
        projectId: project.id,
        profileId: null,
        name: nameFor(setup),
        services: setup.services,
      });
      await loadProfiles();
      selectProfile(saved.id);
      notify(`Set up ${setup.title}. Start it when you are ready`);
    }, "The setup could not be saved");
    saving.current = false;
  };
  const reviewSetup = (setup: Setup) => {
    setDetecting(false);
    setEditor({ profile: null, initial: { name: nameFor(setup), services: setup.services } });
  };
  const shareSetup = async () => {
    await attempt(async () => {
      const write = (replace: boolean) =>
        call<boolean>("export_setup_file", { projectId: project.id, replace });
      if (!(await write(false))) {
        const sure = await ask({
          title: "Replace kazorbit.json?",
          body: "The project already has one. It will be overwritten with the profiles saved here.",
          confirm: "Replace",
        });
        if (sure === null) return;
        await write(true);
      }
      notify("Saved kazorbit.json in the project. Commit it to share the setup");
      void setups.detect();
    }, "The setup file could not be saved");
  };
  const deleteProfile = async () => {
    const target = shownProfile;
    if (!target) return;
    const sure = await ask({
      title: `Delete the ${target.name} profile?`,
      body: "Its services are removed from Kazorbit. Project files are not changed.",
      confirm: "Delete profile",
      danger: true,
    });
    if (sure === null) return;
    await attempt(
      () => call("delete_service_profile", { profileId: target.id }),
      "Could not delete the profile",
    );
    await loadProfiles();
  };
  const reportStop = (after: Run | null) => {
    const failure = stopFailureText(after);
    if (failure) fail(failure, "A stop command failed");
  };
  const stopAll = async () => {
    await attempt(
      async () => reportStop(await call<Run | null>("stop_service_profile", { projectId: project.id })),
      "Could not stop the services",
    );
    refreshRuns();
  };
  const askToStop = async () => {
    if (prefs.confirmStop) {
      const sure = await ask({ title: `Stop ${project.name}?`, confirm: "Stop" });
      if (sure === null) return;
    }
    await stopAll();
  };
  const restartAll = () =>
    profile && void launch("restart_service_profile", { profileId: run?.profile_id ?? profile.id });
  const serviceAction = async (command: ServiceCommand, serviceId: string) => {
    await attempt(async () => {
      const after = await call<Run>(command, { projectId: project.id, serviceId });
      if (command === "stop_run_service") reportStop(after);
      if (command === "release_service") notify("Left running. Kazorbit no longer tracks it");
    }, "That did not work");
    refreshRuns();
  };

  const open = (action: OpenTarget) =>
    void attempt(() => call("open_project_action", { action, path: project.root }), "Could not open it");

  const remove = async () => {
    const sure = await ask({
      title: `Remove ${project.name}?`,
      body: "It leaves your library. Files on disk are not changed.",
      confirm: "Remove",
      danger: true,
    });
    if (sure === null) return;
    if (running) await stopAll();
    if (await attempt(() => call("remove_project", { id: project.id }), "Could not remove the project")) {
      notify("Removed from the library");
      onRemoved();
    }
  };

  const workspace = collections.find((c) => c.project_ids.includes(project.id))?.name ?? "Library";
  const specs = shownProfile?.services ?? [];
  const rows = specs.map((spec) => ({ spec, state: shownRun?.services.find((s) => s.id === spec.id) }));
  const address = rows.map((r) => addressOf(r.spec)).find(Boolean) ?? null;
  const addressUp = rows.some((r) => addressOf(r.spec) === address && r.state?.state === "running");
  const openUrl = (url: string) =>
    void attempt(() => call("open_url", { url }), "Could not open the address");

  useShortcut("develop", develop);
  useShortcut("restart", () => {
    if (running && !stopping) void restartAll();
  });
  useShortcut("editor", () => open("editor"));
  useShortcut("terminal", () => open("terminal"));
  useShortcut("files", () => open("file-manager"));
  useShortcut("address", () => {
    if (address && addressUp) openUrl(address);
    else notify(address ? "Start the project first" : "No web address is set for this project");
  });

  return (
    <>
      <main className="project" aria-label={project.name}>
        <ProjectHeader project={project} workspace={workspace} onSettings={() => setSettings(true)} />
        <HeroActions
          project={project}
          loading={profiles === null}
          unconfigured={profiles?.length === 0}
          profileName={profile?.name ?? "Develop"}
          services={specs.map((spec) => spec.id)}
          running={running}
          starting={pending || run?.state === "starting"}
          stopping={stopping}
          onDevelop={develop}
          onOpen={open}
          onSettings={() => setSettings(true)}
          onAgentAccess={onAgentAccess}
          onHandover={() => setHandover(true)}
          onSaveTemplate={() => void saveTemplate(project)}
          onRemove={() => void remove()}
        />
        <ProjectFacts project={project} address={address} addressUp={addressUp} onOpenUrl={openUrl} />

        <div className="tabs" role="tablist" aria-label="Project sections">
          {tabs.map((name) => (
            <button
              key={name}
              type="button"
              role="tab"
              aria-selected={tab === name}
              className={tab === name ? "tab active" : "tab"}
              onClick={() => setTab(name)}
            >
              {name}
              {name === "Needs attention" && findings > 0 && <span className="tab-count">{findings}</span>}
            </button>
          ))}
        </div>
        <div role="tabpanel" className="tabpanel">
          {tab === "Readiness" && profiles && (
            <ReadinessTab
              project={project}
              rows={rows}
              run={shownRun}
              onShowLog={(id) => {
                setLogSource(`profile:${id}`);
                setTab("Logs");
              }}
            />
          )}
          {tab === "Logs" && <LogsTab runs={mine} chosen={logSource} onChoose={setLogSource} />}
          {tab === "Scripts" && <ScriptsTab project={project} script={script} refreshRuns={refreshRuns} />}
          {tab === "Storage" && <StorageTab project={project} running={mine.some(isActive)} />}
          {tab === "Needs attention" && (
            <AttentionTab
              project={project}
              runs={mine}
              onShowLog={(source) => {
                setLogSource(source);
                setTab("Logs");
              }}
            />
          )}
          {tab === "Release" && <ReleaseTab project={project} />}
        </div>
      </main>

      <ServicesPanel
        project={project}
        profiles={profiles}
        profile={shownProfile}
        run={shownRun}
        rows={rows}
        running={running}
        pending={pending}
        setups={setups}
        onSelect={selectProfile}
        onEdit={(focus) => setEditor({ profile: shownProfile, focus })}
        onNew={() => setEditor({ profile: null })}
        onDetect={() => {
          setDetecting(true);
          void setups.detect();
        }}
        onUse={(setup) => void useSetup(setup)}
        onReview={reviewSetup}
        onDelete={() => void deleteProfile()}
        onShare={() => void shareSetup()}
        onService={(command, id) => void serviceAction(command, id)}
        onRestartAll={() => void restartAll()}
        onStopAll={() => void askToStop()}
        onOpenUrl={openUrl}
      />

      {detecting && (
        <SetupDialog
          state={setups}
          root={project.root}
          profiles={profiles ?? []}
          use="Set it up"
          onUse={(setup) => void useSetup(setup)}
          onReview={reviewSetup}
          onByHand={() => {
            setDetecting(false);
            setEditor({ profile: null });
          }}
          onClose={() => setDetecting(false)}
        />
      )}

      {handover && (
        <TextDialog
          title="Handover report"
          intro="How to run this project, what it needs and what is still unfinished. It names environment variables but holds none of their values."
          load={() => call<string>("handover_report", { projectId: project.id })}
          saveAs={`${project.root}-handover.md`}
          onClose={() => setHandover(false)}
        />
      )}
      {editor && (
        <ProfileEditor
          project={project}
          profile={editor.profile}
          initial={editor.initial}
          focus={editor.focus}
          onClose={() => setEditor(null)}
          onSaved={async (saved, start) => {
            setEditor(null);
            await loadProfiles();
            selectProfile(saved.id);
            if (start)
              void launch(running ? "restart_service_profile" : "launch_service_profile", {
                profileId: saved.id,
              });
          }}
          onDeleted={async () => {
            setEditor(null);
            await loadProfiles();
          }}
        />
      )}
      {settings && detail && (
        <ProjectSettings
          project={project}
          components={detail.components}
          collections={collections}
          onClose={() => setSettings(false)}
          onChanged={() => {
            loadDetail();
            onChanged();
          }}
          onRemove={() => void remove()}
        />
      )}
    </>
  );
}
