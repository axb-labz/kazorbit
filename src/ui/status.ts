import type { Tone } from "./common";
import type { Run, ServiceState } from "./types";

/** Whether anything of a run is still up. A run with one crashed service counts while the others live. */
export const isActive = (run: Run | undefined) =>
  !!run &&
  (run.state === "running" ||
    run.state === "starting" ||
    run.services.some((s) => s.state === "running" || s.state === "starting"));

/** What to say when a stop command did not succeed, or nothing when all did. */
export function stopFailureText(run: Run | null): string | null {
  const failed = run?.services.find((s) => s.health === "stop-failed");
  return failed ? `${failed.id}: ${failed.message ?? "the stop command failed"}` : null;
}

export function serviceTone(service: ServiceState | undefined): Tone {
  if (service?.health === "stop-failed") return "warn";
  if (!service || service.state === "stopped") return "idle";
  if (service.state === "failed" || service.health === "failed") return "bad";
  if (["starting", "stopping"].includes(service.health) || service.state === "starting") return "busy";
  return "good";
}

export function statusWord(service: ServiceState | undefined): string {
  if (service?.health === "stop-failed") return "Stop failed";
  if (!service || service.state === "stopped") return "Stopped";
  if (service.health === "stopping") return "Stopping";
  if (service.state === "failed" || service.health === "failed") return "Failed";
  if (service.state === "starting" || service.health === "starting") return "Starting";
  if (service.health === "completed") return "Finished";
  if (service.health === "ready") return "Ready";
  return "Running";
}
