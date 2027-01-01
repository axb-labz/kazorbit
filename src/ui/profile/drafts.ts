/** A service as it is being typed, and what is saved from it. */
import { joinCommand, splitCommand } from "../format";
import type { ServiceSpec } from "../types";

export type Draft = {
  key: number;
  id: string;
  command: string;
  cwd: string;
  background: boolean;
  stop: string;
  port: string;
  url: string;
  env: string;
  /** Keys of the services this one waits for, so renaming one keeps the link. */
  after: number[];
  timeout: number;
  host: string;
};

let nextKey = 0;
export const toDraft = (spec: ServiceSpec): Draft => ({
  key: ++nextKey,
  id: spec.id,
  command: joinCommand(spec.executable, spec.args),
  cwd: spec.cwd,
  background: spec.background ?? false,
  stop: spec.stop ? joinCommand(spec.stop.executable, spec.stop.args) : "",
  port: String(spec.port ?? spec.readiness?.port ?? ""),
  url: spec.url ?? "",
  env: spec.env_refs.join(", "),
  after: [],
  timeout: spec.readiness?.timeout_ms ?? 30000,
  host: spec.readiness?.host ?? "localhost",
});
export function toDrafts(specs: ServiceSpec[]): Draft[] {
  const drafts = specs.map(toDraft);
  const keys = new Map(drafts.map((d) => [d.id, d.key]));
  return drafts.map((d, index) => ({
    ...d,
    after: specs[index]!.depends_on.flatMap((id) => keys.get(id) ?? []),
  }));
}
export const blank = (root: string): Draft =>
  toDraft({ id: "", executable: "", args: [], cwd: root, env_refs: [], depends_on: [] });

export class DraftError extends Error {
  constructor(
    readonly key: number,
    message: string,
  ) {
    super(message);
  }
}

export function toSpec(draft: Draft, index: number, all: Draft[]): ServiceSpec {
  const fail = (message: string): never => {
    throw new DraftError(draft.key, `${draft.id.trim() || `Service ${index + 1}`}: ${message}`);
  };
  const words = (line: string) => {
    try {
      return splitCommand(line);
    } catch (e) {
      return fail((e as Error).message);
    }
  };
  if (!draft.id.trim()) fail("give it a name");
  const [executable, ...args] = words(draft.command);
  if (!executable) fail("enter the command that starts it");
  const [stopper, ...stopArgs] = words(draft.stop);
  if (draft.background && !stopper) fail("enter the command that stops it");
  const port = draft.port.trim() ? Number(draft.port) : null;
  if (port !== null && !(Number.isInteger(port) && port > 0 && port < 65536)) {
    fail("the port must be between 1 and 65535");
  }
  return {
    id: draft.id.trim(),
    executable: executable!,
    args,
    cwd: draft.cwd,
    env_refs: draft.env
      .split(",")
      .map((v) => v.trim())
      .filter(Boolean),
    depends_on: draft.after.flatMap((key) => all.find((d) => d.key === key)?.id.trim() || []),
    port: draft.background ? null : port,
    readiness: port && !draft.background ? { host: draft.host, port, timeout_ms: draft.timeout } : null,
    stop: stopper ? { executable: stopper, args: stopArgs } : null,
    background: draft.background,
    url: draft.url.trim() || null,
  };
}
