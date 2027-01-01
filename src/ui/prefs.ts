/** Choices that only the window needs, kept in its own storage. */
import { createStore } from "./createStore";

export const THEMES = ["system", "dark", "light"] as const;
export const ACCENTS = ["plum", "blue", "green", "amber", "graphite"] as const;
export const ZOOMS = [0.9, 1, 1.1, 1.2] as const;
export const START_VIEWS = ["last", "library", "running", "toolkit", "agents"] as const;

export type Prefs = {
  theme: (typeof THEMES)[number];
  accent: (typeof ACCENTS)[number];
  zoom: (typeof ZOOMS)[number];
  startView: (typeof START_VIEWS)[number];
  scriptsTab: boolean;
  storageTab: boolean;
  attentionTab: boolean;
  releaseTab: boolean;
  showArchived: boolean;
  shortcutHints: boolean;
  confirmStop: boolean;
  warnOnClose: boolean;
  scanDepth: number;
  scanExclusions: string;
};

export const DEFAULT_PREFS: Prefs = {
  theme: "dark",
  accent: "plum",
  zoom: 1,
  startView: "last",
  scriptsTab: true,
  storageTab: true,
  attentionTab: true,
  releaseTab: true,
  showArchived: true,
  shortcutHints: true,
  confirmStop: false,
  warnOnClose: false,
  scanDepth: 4,
  scanExclusions: "",
};

const KEY = "kazorbit-prefs";
const CHOICES: Partial<Record<keyof Prefs, readonly unknown[]>> = {
  theme: THEMES,
  accent: ACCENTS,
  zoom: ZOOMS,
  startView: START_VIEWS,
  scanDepth: [1, 2, 3, 4, 5, 6],
};

/** What was saved, keeping only values that still make sense. */
function load(): Prefs {
  const prefs: Record<string, unknown> = { ...DEFAULT_PREFS };
  let saved: Record<string, unknown> = {};
  try {
    saved = JSON.parse(localStorage.getItem(KEY) ?? "{}") ?? {};
  } catch {
    // Unreadable choices fall back to the defaults.
  }
  for (const [name, fallback] of Object.entries(DEFAULT_PREFS)) {
    const value = saved[name];
    const choices = CHOICES[name as keyof Prefs];
    if (typeof value === typeof fallback && (!choices || choices.includes(value))) prefs[name] = value;
  }
  return prefs as Prefs;
}

const store = createStore(load());
const publish = (next: Prefs) => {
  store.set(next);
  localStorage.setItem(KEY, JSON.stringify(next));
};

export const getPrefs = store.get;
export const usePrefs = store.use;
export const setPref = <K extends keyof Prefs>(name: K, value: Prefs[K]) =>
  publish({ ...store.get(), [name]: value });
export const resetPrefs = () => publish(DEFAULT_PREFS);

export const exclusionList = () =>
  store
    .get()
    .scanExclusions.split(",")
    .map((name) => name.trim())
    .filter(Boolean);
