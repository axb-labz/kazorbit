/** Each service and whether it is ready. */
import { useState } from "react";
import { call } from "../api";
import { StateIcon, Tone, useUi } from "../common";
import { CopyForAgent } from "../CopyForAgent";
import { baseName, serviceKind, serviceName } from "../format";
import { commandText } from "../services";
import { showKeys, useKeymap } from "../shortcuts";
import { isActive, serviceTone, statusWord } from "../status";
import type { CheckState, DoctorReport, Project, Run, ServiceSpec, ServiceState } from "../types";

type Row = { spec: ServiceSpec; state: ServiceState | undefined };
type Head = { tone: Tone; title: string; note: string };

function detail(spec: ServiceSpec, service: ServiceState | undefined): string {
  const command = commandText({ ...spec, executable: baseName(spec.executable) });
  if (service?.message) return service.message.replace(/^./, (c) => c.toUpperCase());
  if (!service || service.state === "stopped") return `${command} has not been started.`;
  if (service.health === "ready") return `${command} is running and responding.`;
  if (service.state === "running")
    return `${command} is running. No port is set, so readiness is not checked.`;
  if (service.state === "starting") return `Waiting for ${command}.`;
  return `${command} stopped.`;
}

function summary(rows: Row[], run: Run | undefined, keys: string): Head {
  if (!rows.length) {
    return {
      tone: "idle",
      title: "No services set up yet.",
      note: "Set them up once, then start them from here.",
    };
  }
  if (run?.state === "failed" || rows.some((r) => serviceTone(r.state) === "bad")) {
    return { tone: "bad", title: "Something failed to run.", note: run?.message ?? "Open Logs to see why." };
  }
  if (rows.some((r) => r.state?.health === "stop-failed")) {
    return { tone: "warn", title: "A stop command failed.", note: "Something may still be running." };
  }
  if (run?.state === "starting") {
    return {
      tone: "busy",
      title: "Starting your services.",
      note: "Each one is checked before the next starts. Logs shows progress.",
    };
  }
  if (isActive(run)) {
    const all = rows.every((r) => serviceTone(r.state) === "good");
    return all
      ? {
          tone: "good",
          title: "Development environment is ready.",
          note: "All required local services are running.",
        }
      : { tone: "warn", title: "Some services are not ready.", note: "See each one below." };
  }
  const note = keys ? `Press ${showKeys(keys)} to start the services.` : "Start them with the button above.";
  return { tone: "idle", title: "Not running.", note };
}

const CHECK_TONE: Record<CheckState, Tone> = {
  pass: "good",
  warn: "warn",
  fail: "bad",
  unknown: "idle",
  skip: "idle",
};
const CHECK_WORD: Record<CheckState, string> = {
  pass: "Passed",
  warn: "Check",
  fail: "Failed",
  unknown: "Unknown",
  skip: "Not needed",
};

export function ReadinessTab({
  project,
  rows,
  run,
  onShowLog,
}: {
  project: Project;
  rows: Row[];
  run: Run | undefined;
  onShowLog: (serviceId: string) => void;
}) {
  const { fail } = useUi();
  const [report, setReport] = useState<DoctorReport | null>(null);
  const [busy, setBusy] = useState(false);
  const head = summary(rows, run, useKeymap().develop);

  const check = async () => {
    setBusy(true);
    try {
      setReport(await call<DoctorReport>("project_doctor", { path: project.root }));
    } catch (e) {
      fail(e, "The checks could not run");
    }
    setBusy(false);
  };

  return (
    <>
      <div className="banner" role="status">
        <StateIcon tone={head.tone} size={40} />
        <div>
          <strong>{head.title}</strong>
          <span>{head.note}</span>
        </div>
      </div>
      <ul className="status-list">
        {rows.map(({ spec, state }) => (
          <li key={spec.id}>
            <StateIcon tone={serviceTone(state)} size={27} />
            <div>
              <strong>
                {serviceName(spec.id)}
                {serviceKind(spec).toLowerCase() !== spec.id.toLowerCase() && ` (${serviceKind(spec)})`}
              </strong>
              <span>{detail(spec, state)}</span>
            </div>
            {state && (serviceTone(state) === "bad" || state.health === "stop-failed") && (
              <>
                <button type="button" className="button small" onClick={() => onShowLog(spec.id)}>
                  View log
                </button>
                <CopyForAgent projectId={project.id} serviceId={spec.id} kind="profile" />
              </>
            )}
            <em className={`tone-${serviceTone(state)}`}>{statusWord(state)}</em>
          </li>
        ))}
      </ul>

      <div className="section-title">
        <h3>Project checks</h3>
        <button type="button" className="button small" onClick={() => void check()} disabled={busy}>
          {busy ? "Checking" : report ? "Run again" : "Run checks"}
        </button>
      </div>
      {!report && (
        <p className="muted">Looks at tools, dependencies, environment names, ports, Docker and Git.</p>
      )}
      {report && (
        <ul className="status-list">
          {report.checks.map((item) => (
            <li key={item.id}>
              <StateIcon tone={CHECK_TONE[item.state]} size={22} />
              <div>
                <strong>{item.label}</strong>
                <span>{item.summary}</span>
                {item.evidence.length > 0 && <small>{item.evidence.join(" · ")}</small>}
                {item.fix_preview && <small>{item.fix_preview}</small>}
              </div>
              <em className={`tone-${CHECK_TONE[item.state]}`}>{CHECK_WORD[item.state]}</em>
            </li>
          ))}
        </ul>
      )}
    </>
  );
}
