import { invoke } from "@tauri-apps/api/core";
import { open, save } from "@tauri-apps/plugin-dialog";

export const isDesktop = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

/** Turns whatever a command rejected with into text that is safe to show. */
export function errorText(reason: unknown, fallback: string): string {
  let message: unknown = reason;
  if (typeof reason === "object" && reason !== null && "message" in reason) {
    message = (reason as { message?: unknown }).message;
  }
  if (typeof message !== "string" || !message.trim()) return fallback;
  const text = message.trim();
  return text.charAt(0).toUpperCase() + text.slice(1);
}

/** How a command went: its result, or what it rejected with. */
export type Outcome = { command: string; args: Record<string, unknown> } & (
  { ok: true; result: unknown } | { ok: false; error: unknown }
);
let observer: (outcome: Outcome) => void = () => undefined;
/** Every command the interface runs passes the observer, which keeps History. */
export function observe(next: (outcome: Outcome) => void) {
  observer = next;
}

/** Keeping History must never change how the command itself went. */
function tell(outcome: Outcome) {
  try {
    observer(outcome);
  } catch (error) {
    console.error(error);
  }
}

export async function call<T>(command: string, args: Record<string, unknown> = {}): Promise<T> {
  if (!isDesktop) throw { message: "Open Kazorbit as a desktop app to use your library" };
  try {
    const result = await invoke<T>(command, args);
    tell({ command, args, ok: true, result });
    return result;
  } catch (error) {
    tell({ command, args, ok: false, error });
    throw error;
  }
}

export async function pickFolder(title: string): Promise<string | null> {
  const chosen = await open({ directory: true, multiple: false, title });
  return typeof chosen === "string" ? chosen : null;
}

export async function pickFile(title: string): Promise<string | null> {
  const chosen = await open({ directory: false, multiple: false, title });
  return typeof chosen === "string" ? chosen : null;
}

export async function pickSaveFile(title: string, defaultPath: string): Promise<string | null> {
  return (await save({ title, defaultPath })) ?? null;
}
