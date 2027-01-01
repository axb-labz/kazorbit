/** The keyboard shortcuts, the ones the user changed, and who answers them. */
import { useEffect, useRef } from "react";
import { createStore } from "./createStore";
import { isMac } from "./platform";

export const SHORTCUTS = [
  { id: "search", group: "Anywhere", label: "Search projects and actions", keys: "Ctrl+K" },
  { id: "add-folder", group: "Anywhere", label: "Add a project folder", keys: "Ctrl+O" },
  { id: "view-library", group: "Anywhere", label: "Go to Library", keys: "Ctrl+1" },
  { id: "view-running", group: "Anywhere", label: "Go to Running", keys: "Ctrl+2" },
  { id: "view-toolkit", group: "Anywhere", label: "Go to Toolkit", keys: "Ctrl+3" },
  { id: "view-agents", group: "Anywhere", label: "Go to Agents", keys: "Ctrl+4" },
  { id: "view-settings", group: "Anywhere", label: "Go to Settings", keys: "Ctrl+5" },
  { id: "theme", group: "Anywhere", label: "Switch between dark and light", keys: "" },
  { id: "develop", group: "Open project", label: "Start or stop the services", keys: "Ctrl+Enter" },
  { id: "restart", group: "Open project", label: "Restart the services", keys: "Ctrl+Shift+Enter" },
  { id: "editor", group: "Open project", label: "Open in your editor", keys: "Ctrl+I" },
  { id: "terminal", group: "Open project", label: "Open a terminal there", keys: "Ctrl+T" },
  { id: "files", group: "Open project", label: "Show its files", keys: "" },
  { id: "address", group: "Open project", label: "Open the running site in the browser", keys: "Ctrl+B" },
] as const;
export type ShortcutId = (typeof SHORTCUTS)[number]["id"];
export type Keymap = Record<ShortcutId, string>;

const KEY = "kazorbit-keys";
/** Left to the text fields and the window itself. */
const RESERVED = ["Ctrl+A", "Ctrl+C", "Ctrl+V", "Ctrl+X", "Ctrl+Y", "Ctrl+Z", "Ctrl+Shift+Z"];
/** On a Mac, "Ctrl" is the Command key, and these belong to the system. */
const SYSTEM = isMac ? ["Ctrl+H", "Ctrl+M", "Ctrl+Q", "Ctrl+W"] : [];

function load(): Partial<Keymap> {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(KEY) ?? "{}");
    return Object.fromEntries(
      Object.entries(saved as object).filter(([, keys]) => typeof keys === "string"),
    ) as Partial<Keymap>;
  } catch {
    return {};
  }
}
const merge = (changes: Partial<Keymap>) =>
  Object.fromEntries(SHORTCUTS.map((s) => [s.id, changes[s.id] ?? s.keys])) as Keymap;

let changes = load();
const store = createStore(merge(changes));
const publish = (next: Partial<Keymap>) => {
  changes = next;
  localStorage.setItem(KEY, JSON.stringify(next));
  store.set(merge(next));
};

export const useKeymap = store.use;
export const resetShortcuts = () => publish({});
export const isDefault = (id: ShortcutId, keys: string) => SHORTCUTS.find((s) => s.id === id)!.keys === keys;

/** Assigns `keys` to an action, taking them from whichever had them. Returns that one. */
export function setShortcut(id: ShortcutId, keys: string) {
  const owner = keys ? SHORTCUTS.find((s) => s.id !== id && store.get()[s.id] === keys) : undefined;
  publish({ ...changes, ...(owner ? { [owner.id]: "" } : {}), [id]: keys });
  return owner;
}

type Press = Pick<KeyboardEvent, "key" | "code" | "ctrlKey" | "metaKey" | "altKey" | "shiftKey">;

/** "Ctrl+Shift+K" for a key press, or nothing while only modifiers are held. */
export function keysOf(event: Press): string {
  if (["Control", "Shift", "Alt", "Meta", "AltGraph", "Dead"].includes(event.key)) return "";
  const digit = /^(?:Digit|Numpad)(\d)$/.exec(event.code ?? "")?.[1];
  const letter = /^Key([A-Z])$/.exec(event.code ?? "")?.[1];
  let key = event.key;
  if (digit) key = digit;
  else if (/^[a-z]$/i.test(key)) key = key.toUpperCase();
  else if (letter) key = letter;
  else if (key === " ") key = "Space";
  const held = [(event.ctrlKey || event.metaKey) && "Ctrl", event.altKey && "Alt", event.shiftKey && "Shift"];
  return [...held.filter(Boolean), key].join("+");
}

/** Why these keys cannot be a shortcut, or nothing when they can. */
export function refusal(keys: string): string {
  if (!/^(Ctrl|Alt)\+/.test(keys) && !/(^|\+)F\d\d?$/.test(keys))
    return `Hold ${showKeys("Ctrl")} or ${showKeys("Alt")}, or use an F key`;
  if (SYSTEM.includes(keys)) return `${showKeys(keys)} is used by macOS`;
  if (RESERVED.includes(keys)) return `${showKeys(keys)} is used for editing text`;
  if (keys.endsWith("+Tab") || keys.endsWith("+Escape")) return "Tab and Esc move around the window";
  return "";
}

const MAC_NAMES: Record<string, string> = { Ctrl: "⌘", Alt: "⌥", Shift: "⇧" };
export const showKeys = (keys: string) =>
  keys
    .split("+")
    .map((key) => (isMac ? (MAC_NAMES[key] ?? key) : key))
    .join(" ")
    .replace("Enter", "↵");

type Handler = () => void;
const handlers = new Map<ShortcutId, Handler[]>();
let recording = false;
/** While a new shortcut is being typed, the old ones stay quiet. */
export const setRecording = (on: boolean) => {
  recording = on;
};

function dispatch(event: KeyboardEvent) {
  if (recording || event.defaultPrevented || document.querySelector(".modal")) return;
  const keys = keysOf(event);
  if (!keys) return;
  const found = SHORTCUTS.find((s) => store.get()[s.id] === keys);
  const handler = found && handlers.get(found.id)?.at(-1);
  if (!handler) return;
  event.preventDefault();
  if (!event.repeat) handler();
}

/** Runs `run` when the keys for `id` are pressed, for as long as the caller is shown. */
export function useShortcut(id: ShortcutId, run: Handler) {
  const latest = useRef(run);
  latest.current = run;
  useEffect(() => {
    const handler = () => latest.current();
    if (!handlers.size) window.addEventListener("keydown", dispatch);
    handlers.set(id, [...(handlers.get(id) ?? []), handler]);
    return () => {
      const rest = handlers.get(id)!.filter((h) => h !== handler);
      if (rest.length) handlers.set(id, rest);
      else handlers.delete(id);
      if (!handlers.size) window.removeEventListener("keydown", dispatch);
    };
  }, [id]);
}
