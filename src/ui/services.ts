import { isWebPort, joinCommand } from "./format";
import type { ServiceProfile, ServiceSpec, ServiceState } from "./types";

/** The command as a person would type it. */
export const commandText = (spec: Pick<ServiceSpec, "executable" | "args">) =>
  joinCommand(spec.executable, spec.args);

/** The web address a service serves, if it has one. */
export function addressOf(spec: ServiceSpec): string | null {
  if (spec.url) return spec.url;
  const port = spec.port ?? spec.readiness?.port;
  return port && isWebPort(port) ? `http://localhost:${port}` : null;
}

export const isUp = (state: ServiceState | undefined) =>
  state?.state === "running" || state?.state === "starting";

/** A profile name not already taken: "DDEV", then "DDEV 2". */
export function freeName(wanted: string, profiles: ServiceProfile[]): string {
  const taken = new Set(profiles.map((p) => p.name.toLowerCase()));
  let name = wanted;
  for (let n = 2; taken.has(name.toLowerCase()); n++) name = `${wanted} ${n}`;
  return name;
}

/** Services as typed into the backend, for comparing a saved profile with a detected setup. */
export const sameServices = (a: ServiceSpec[], b: ServiceSpec[]) => {
  const shape = (all: ServiceSpec[]) => JSON.stringify(all.map((s) => [s.id, commandText(s)]));
  return shape(a) === shape(b);
};
