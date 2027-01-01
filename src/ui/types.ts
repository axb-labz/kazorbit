export type GitInfo = {
  state: "known" | "not-repository" | "unknown";
  branch: string | null;
  dirty: boolean | null;
  last_commit?: { subject: string; time: number } | null;
};
export type Lifecycle = "active" | "paused" | "archived";
export type Project = {
  id: string;
  root: string;
  name: string;
  stacks: string[];
  evidence: string[];
  lifecycle: Lifecycle;
  last_opened: number | null;
  tags: string[];
  missing?: boolean;
  git: GitInfo;
};
export type Component = { id: string; name: string; root: string; stacks: string[] };
export type Detail = { project: Project; components: Component[] };
export type Collection = { id: string; name: string; project_ids: string[] };
export type Attention = {
  /** For a failed service, the log that shows why. */
  source?: string;
  project_id: string;
  kind: string;
  level: "bad" | "warn" | "note";
  title: string;
  detail: string;
  /** What can be done about it, where there is one thing. */
  action?: string;
};
export type ScanReport = { projects: Project[]; skipped: string[]; removed: number; canceled: boolean };

export type Readiness = { host: string; port: number; timeout_ms?: number };
export type ServiceSpec = {
  id: string;
  executable: string;
  args: string[];
  cwd: string;
  env_refs: string[];
  depends_on: string[];
  readiness?: Readiness | null;
  port?: number | null;
  stop?: Command | null;
  background?: boolean;
  url?: string | null;
};
export type Command = { executable: string; args: string[] };
/** One way of running a project that was found in its files. */
export type Setup = {
  id: string;
  title: string;
  summary: string;
  found: string[];
  services: ServiceSpec[];
  notes: string[];
  ready: boolean;
};
export type ServiceProfile = { id: string; project_id: string; name: string; services: ServiceSpec[] };
export type Script = {
  id: string;
  name: string;
  source: string;
  executable: string;
  args: string[];
  cwd: string;
};

export type ProcessState = "starting" | "running" | "exited" | "failed" | "stopped";
export type ServiceState = {
  id: string;
  state: ProcessState;
  health:
    "starting" | "ready" | "unchecked" | "completed" | "failed" | "stopping" | "stop-failed" | "stopped";
  pid: number | null;
  port: number | null;
  message: string | null;
  logs: string[];
};
export type Run = {
  project_id: string;
  kind: "profile" | "script";
  name: string;
  profile_id: string | null;
  state: ProcessState;
  services: ServiceState[];
  message: string | null;
};

export type CheckState = "pass" | "warn" | "fail" | "unknown" | "skip";
export type DoctorReport = {
  overall_state: CheckState;
  required_env_names: string[];
  checks: {
    id: string;
    label: string;
    state: CheckState;
    summary: string;
    evidence: string[];
    fix_preview: string | null;
  }[];
};
export type ReleaseReport = {
  project_name: string;
  overall_state: string;
  findings: { id: string; label: string; state: string; summary: string; evidence: string[] }[];
  templates: { path: string; content: string }[];
  report_text: string;
};
export type CleanupItem = {
  path: string;
  relative_path: string;
  category: string;
  reason: string;
  estimated_bytes: number;
  regeneration_note: string;
};
export type CleanupPlan = {
  project_root: string;
  created_at: number;
  expires_at: number;
  fingerprint: string;
  items: CleanupItem[];
  protected: CleanupItem[];
  uncertain: CleanupItem[];
};
export type CleanupReceipt = {
  state: string;
  reclaimed_bytes: number;
  quarantined_bytes: number;
  items: { path: string; status: string; message: string }[];
  message: string;
};
export type Quarantined = {
  id: string;
  relative_path: string;
  bytes: number;
  created_at: number;
  partial?: boolean;
};
export type SettingsInfo = {
  editor: string | null;
  terminal: string | null;
  detected_editor: string | null;
  detected_terminal: string | null;
  editors: string[];
  terminals: string[];
  stop_background_on_exit: boolean;
  data_folder: string;
};

export type AgentAccess = {
  enabled: boolean;
  status: boolean;
  checks: boolean;
  cleanup: boolean;
  logs: boolean;
};
export type AgentCall = {
  at: number;
  client: string;
  tool: string;
  project_id: string | null;
  outcome: "ok" | "refused" | "error";
};
export type Agents = { access: AgentAccess; shared: string[]; calls: AgentCall[] };

export type TaskKind = "install" | "audit" | "outdated" | "fetch" | "pull" | "push" | "tidy" | "create";
export type Step = { folder: string; command: string };
export type Package = {
  folder: string;
  name: string;
  current: string | null;
  latest: string | null;
  severity: string | null;
  note: string | null;
};
export type Task = {
  id: number;
  kind: TaskKind;
  project_id: string | null;
  title: string;
  state: "running" | "done" | "failed" | "stopped";
  step: number;
  steps: number;
  command: string;
  summary: string;
  packages: Package[];
  /** What a check could not cover, and why. */
  skipped: string[];
  lines: string[];
  root: string;
  started_at: number;
  finished_at: number | null;
};
export type Generator = {
  id: string;
  title: string;
  note: string;
  command: string;
  tool: string;
  available: boolean;
  underscores: boolean;
};
export type ListeningPort = {
  port: number;
  exposed: boolean;
  pid: number | null;
  group: number | null;
  process: string;
  command: string;
  cwd: string | null;
  own: boolean;
};
export type SystemInfo = {
  tools: { name: string; version: string | null; state: "ok" | "off" | "missing" }[];
  disk_free: number;
  disk_total: number;
};
export type SyncState = {
  repository: boolean;
  branch: string | null;
  changed: number;
  remote: boolean;
  upstream: boolean;
  ahead: number;
  behind: number;
  filtered: boolean;
};
export type EnvFolder = {
  folder: string;
  example: string | null;
  has_env: boolean;
  missing: string[];
  undocumented: string[];
  exposed: boolean;
  tracked: boolean;
  unreadable: string[];
};
export type OwnTemplate = {
  id: string;
  name: string;
  source: string;
  files: number;
  bytes: number;
  created_at: number;
  left_behind: number;
};
