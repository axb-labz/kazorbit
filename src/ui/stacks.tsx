/** The marks and names shown for each stack. */
import { Code, Folder } from "lucide-react";
import {
  siAndroid,
  siAngular,
  siDjango,
  siDocker,
  siElectron,
  siGradle,
  siJavascript,
  siOpenjdk,
  siDotnet,
  siFlutter,
  siGo,
  siKotlin,
  siLaravel,
  siNextdotjs,
  siNodedotjs,
  siPhp,
  siPostgresql,
  siPython,
  siReact,
  siRust,
  siSupabase,
  siSvelte,
  siTypescript,
  siVite,
} from "simple-icons";

type Mark = { label: string; path: string; color: string | null };
const mark = (label: string, icon: { path: string; hex: string }, color?: string | null): Mark => ({
  label,
  path: icon.path,
  color: color === undefined ? `#${icon.hex}` : color,
});

// A null colour means the brand mark is too dark to read, so it follows the text colour.
const MARKS: Record<string, Mark> = {
  android: mark("Android", siAndroid),
  dockercompose: mark("Docker Compose", siDocker),
  electron: mark("Electron", siElectron, "#9feaf9"),
  flutterdart: mark("Flutter", siFlutter, "#47c5fb"),
  gradle: mark("Gradle", siGradle, null),
  java: mark("Java", siOpenjdk, null),
  javascript: mark("JavaScript", siJavascript),
  net: mark(".NET", siDotnet),
  angular: mark("Angular", siAngular, null),
  django: mark("Django", siDjango, null),
  docker: mark("Docker", siDocker),
  compose: mark("Docker Compose", siDocker),
  dotnet: mark(".NET", siDotnet),
  flutter: mark("Flutter", siFlutter, "#47c5fb"),
  go: mark("Go", siGo),
  kotlin: mark("Kotlin", siKotlin),
  laravel: mark("Laravel", siLaravel),
  nextjs: mark("Next.js", siNextdotjs, null),
  node: mark("Node.js", siNodedotjs),
  php: mark("PHP", siPhp, "#8892bf"),
  postgresql: mark("PostgreSQL", siPostgresql, "#6b93d6"),
  python: mark("Python", siPython, "#5a9fd4"),
  react: mark("React", siReact),
  rust: mark("Rust", siRust, null),
  supabase: mark("Supabase", siSupabase),
  svelte: mark("Svelte", siSvelte),
  typescript: mark("TypeScript", siTypescript),
  vite: mark("Vite", siVite),
};

const key = (stack: string) => stack.toLowerCase().replace(/[^a-z]/g, "");

// Frameworks say more about a project than the languages and tools underneath them.
const HEADLINE = [
  "laravel",
  "django",
  "rails",
  "nextjs",
  "react",
  "vue",
  "svelte",
  "angular",
  "flutterdart",
  "flutter",
  "tauri",
  "electron",
  "android",
  "rust",
  "go",
  "net",
  "python",
  "ruby",
  "java",
  "php",
  "typescript",
  "javascript",
  "node",
  "dockercompose",
  "docker",
  "gradle",
  "vite",
  "monorepo",
  "ddev",
  "lando",
  "supabase",
];
const UNDERLYING = new Set([
  "ddev",
  "lando",
  "supabase",
  "php",
  "typescript",
  "javascript",
  "node",
  "dockercompose",
  "gradle",
  "vite",
  "monorepo",
]);

/** The few stacks worth naming on a project, most telling first. */
export function headline(stacks: string[]): string[] {
  const rank = (stack: string) => (HEADLINE.indexOf(key(stack)) + 1 || HEADLINE.length + 1) - 1;
  const sorted = [...stacks].sort((a, b) => rank(a) - rank(b));
  const specific = sorted.filter((s) => !UNDERLYING.has(key(s)));
  return (specific.length ? specific : sorted.slice(0, 1)).slice(0, 3);
}

export const stackLabel = (stack: string) =>
  MARKS[key(stack)]?.label ?? (key(stack) === "ddev" ? "DDEV" : stack.replace(/^./, (c) => c.toUpperCase()));

export function StackIcon({ stack, size = 16 }: { stack: string; size?: number }) {
  const found = MARKS[key(stack)];
  // Some projects do not license their logo for use like this.
  if (["ruby", "tauri", "vue"].includes(key(stack))) return <Code size={size} aria-hidden />;
  if (!found) return <Folder size={size} aria-hidden />;
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill={found.color ?? "currentColor"} aria-hidden>
      <path d={found.path} />
    </svg>
  );
}
