/**
 * Writes History from the commands themselves, so that an action is listed
 * whichever page or menu it was started from. Tasks and batches record their own
 * result when they finish.
 */
import { errorText, observe, type Outcome } from "../api";
import { bytes } from "../format";
import { record, runningBatchOn } from "./store";

type Args = Record<string, unknown>;

/** Names, learned from what the app reads, so entries say more than an id. */
const names = new Map<string, string>();
/** Which project a saved service profile belongs to. */
const profiles = new Map<string, string>();

function learn({ command, args, ...outcome }: Outcome) {
  if (!outcome.ok) return;
  const found = (Array.isArray(outcome.result) ? outcome.result : [outcome.result]) as Args[];
  for (const item of found) {
    if (typeof item?.id === "string" && typeof item.name === "string") names.set(item.id, item.name);
  }
  if (command === "list_service_profiles") {
    for (const item of found) if (item) profiles.set(String(item.id), String(args.projectId));
  }
}

const projectOf = (args: Args) =>
  String(args.projectId ?? profiles.get(String(args.profileId)) ?? args.id ?? "");
const named = (id: unknown) => names.get(String(id)) ?? "";
const join = (...parts: unknown[]) => parts.filter(Boolean).join(": ");

/** What each command that changes something is called, and what to say of it. */
const ACTIONS: Record<string, [string, (args: Args, result: unknown) => string]> = {
  add_folder: ["Add project", (a, r) => (r as { name?: string })?.name ?? String(a.path)],
  remove_project: ["Remove from library", (a) => named(a.id)],
  move_project: ["Change project folder", (a) => join(named(a.id), a.path)],
  set_lifecycle: ["Change project status", (a) => join(named(a.id), a.lifecycle)],
  create_collection: ["New workspace", (a) => String(a.name)],
  rename_collection: ["Rename workspace", (a) => String(a.name)],
  delete_collection: ["Delete workspace", (a) => named(a.id)],
  add_project_to_collection: ["Add to workspace", (a) => join(named(a.projectId), named(a.collectionId))],
  remove_project_from_collection: [
    "Remove from workspace",
    (a) => join(named(a.projectId), named(a.collectionId)),
  ],
  launch_service_profile: ["Start services", (a) => named(projectOf(a))],
  restart_service_profile: ["Restart services", (a) => named(projectOf(a))],
  scan_root: [
    "Scan a folder",
    (a, r) => join(a.path, `${(r as { projects?: [] })?.projects?.length ?? 0} found`),
  ],
  update_metadata: ["Edit project", (a) => String(a.name)],
  correct_stack: ["Edit project stacks", (a) => join(named(a.id), a.stack)],
  add_component: ["Add component", (a) => join(named(a.projectId), a.name)],
  merge_component: ["Merge component", (a) => named(a.id)],
  move_component: ["Change component folder", (a) => join(named(a.id), a.path)],
  save_agent_access: ["Change what agents may read", () => ""],
  set_agent_projects: ["Change projects shared with agents", () => ""],
  clear_agent_activity: ["Clear agent requests", () => ""],
  save_settings: ["Change settings", () => ""],
  save_text_file: ["Save a file", (a) => String(a.path)],
  stop_service_profile: ["Stop services", (a) => named(a.projectId)],
  stop_run_service: ["Stop service", (a) => join(named(a.projectId), a.serviceId)],
  restart_run_service: ["Restart service", (a) => join(named(a.projectId), a.serviceId)],
  release_service: ["Leave service running", (a) => join(named(a.projectId), a.serviceId)],
  run_script: ["Run script", (a) => join(named(a.projectId), String(a.scriptId))],
  stop_script: ["Stop script", (a) => named(a.projectId)],
  save_service_profile: ["Save setup", (a) => join(named(a.projectId), a.name)],
  delete_service_profile: ["Delete setup", (a) => named(projectOf(a))],
  execute_cleanup: [
    "Clean up",
    (a, r) =>
      join(
        named(a.projectId),
        `${bytes((r as { quarantined_bytes?: number })?.quarantined_bytes ?? 0)} to quarantine`,
      ),
  ],
  restore_quarantined: ["Restore from quarantine", (a) => named(a.projectId)],
  purge_quarantine: ["Empty quarantine", (a, r) => join(named(a.projectId), `freed ${bytes(Number(r))}`)],
  create_project_archive: ["Back up project", (a) => join(named(a.id), a.destination)],
  restore_project_archive: ["Restore backup", (a) => String(a.destination)],
  verify_project_archive: ["Verify backup", (a) => String(a.path)],
  discard_interrupted_archive: ["Delete unfinished copy", (a) => String(a.name)],
  export_project: ["Export project", (a) => join(named(a.projectId), a.destination)],
  export_setup_file: ["Save setup file", (a) => named(a.projectId)],
  add_starting_file: ["Add file", (a) => join(named(a.projectId), a.path)],
  fix_environment: ["Environment file", (a) => join(named(a.projectId), a.fix)],
  keep_template: ["Save template", (a) => join(named(a.projectId), a.name)],
  use_template: ["New project from template", (a) => String(a.name)],
  remove_template: ["Delete template", () => ""],
  stop_listener: ["Stop process", (a) => `Port ${a.port}`],
};

observe((outcome) => {
  learn(outcome);
  const action = ACTIONS[outcome.command];
  if (!action) return;
  const [title, describe] = action;
  const { args } = outcome;
  // A batch sums up its own projects in one entry.
  if (runningBatchOn(projectOf(args))) return;
  if (outcome.ok) {
    // Nothing was written, and the person is about to be asked.
    if (outcome.command === "export_setup_file" && outcome.result === false) return;
    const result = outcome.result as { state?: string; services?: { health?: string }[] } | null;
    // Commands that answer rather than fail when only part of it worked.
    const partly =
      (outcome.command === "execute_cleanup" && result?.state !== "completed") ||
      (outcome.command.startsWith("stop_") && !!result?.services?.some((s) => s.health === "stop-failed"));
    record(title, describe(args, outcome.result) || "Done", !partly);
  } else {
    record(title, join(describe(args, undefined), errorText(outcome.error, "failed")), false);
  }
});
