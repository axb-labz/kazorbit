import type { CleanupReceipt, Project, ServiceSpec } from "./types";

export function initials(name: string): string {
  const words = name
    .replace(/([a-z0-9])([A-Z])/g, "$1 $2")
    .split(/[\s\-_.]+/)
    .filter(Boolean);
  if (words.length > 1) return (words[0]![0]! + words[1]![0]!).toUpperCase();
  const word = words[0] ?? "?";
  const next = word.slice(1).match(/[^aeiou0-9]/i)?.[0] ?? word[1] ?? "";
  return (word[0]! + next).toUpperCase();
}

export const tildePath = (path: string) =>
  path.replace(/^(?:\/(?:home|Users)\/[^/]+|[A-Za-z]:\\Users\\[^\\]+)/, "~");

/** The last part of a path, with either kind of separator. */
export const baseName = (path: string) => path.split(/[\\/]/).at(-1) ?? path;

export function timeAgo(seconds: number, now = Date.now() / 1000): string {
  const age = Math.max(0, now - seconds);
  if (age < 60) return "just now";
  if (age < 3600) return `${Math.floor(age / 60)}m ago`;
  if (age < 86400) return `${Math.floor(age / 3600)}h ago`;
  if (age < 86400 * 30) return `${Math.floor(age / 86400)}d ago`;
  if (age < 86400 * 365) return `${Math.floor(age / (86400 * 30))}mo ago`;
  return `${Math.floor(age / (86400 * 365))}y ago`;
}

export function bytes(value: number): string {
  if (value < 1024) return `${value} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let size = value / 1024;
  let unit = 0;
  while (size >= 1024 && unit < units.length - 1) {
    size /= 1024;
    unit += 1;
  }
  return `${size.toFixed(size < 10 ? 1 : 0)} ${units[unit]}`;
}

/** Splits a command line into program and arguments. Quotes group words; no shell is involved. */
export function splitCommand(line: string): string[] {
  const parts: string[] = [];
  let current = "";
  let quote = "";
  let started = false;
  for (const char of line) {
    if (quote) {
      if (char === quote) quote = "";
      else current += char;
    } else if (char === '"' || char === "'") {
      quote = char;
      started = true;
    } else if (/\s/.test(char)) {
      if (started) parts.push(current);
      current = "";
      started = false;
    } else {
      current += char;
      started = true;
    }
  }
  if (quote) throw new Error("A quote is not closed");
  if (started) parts.push(current);
  return parts;
}

export function joinCommand(executable: string, args: string[]): string {
  if (!executable && !args.length) return "";
  return [executable, ...args]
    .map((part) => {
      if (part && !/[\s"']/.test(part)) return part;
      if (!part.includes('"')) return `"${part}"`;
      if (!part.includes("'")) return `'${part}'`;
      return `"${part.split('"').join(`"'"'"`)}"`;
    })
    .join(" ");
}

/** Why a cleanup did not do all it was asked. */
export const cleanupProblem = (receipt: CleanupReceipt) =>
  [receipt.message, ...receipt.items.filter((i) => i.status === "failed").map((i) => i.message)].join(" ");

const DATABASE_PORTS = new Set([1433, 3306, 5432, 6379, 9200, 11211, 27017]);
export const isWebPort = (port: number) => !DATABASE_PORTS.has(port);

const TOOL_NAMES: Record<string, string> = { ddev: "DDEV", supabase: "Supabase" };
export const serviceName = (id: string) =>
  TOOL_NAMES[id] ?? id.replace(/[-_]+/g, " ").replace(/^./, (c) => c.toUpperCase());

export function serviceKind(spec: Pick<ServiceSpec, "executable" | "args">): string {
  const line = [spec.executable, ...spec.args].join(" ").toLowerCase();
  const known: [RegExp, string][] = [
    [/\bddev\b/, "DDEV"],
    [/\blando\b/, "Lando"],
    [/\bsail\b/, "Sail"],
    [/supabase/, "Supabase"],
    [/artisan/, "Laravel"],
    [/vite/, "Vite"],
    [/next/, "Next.js"],
    [/flutter/, "Flutter"],
    [/cargo/, "Cargo"],
    [/manage\.py/, "Django"],
    [/uvicorn|fastapi/, "Python"],
    [/docker|podman/, "Docker"],
    [/postgres/, "PostgreSQL"],
    [/mysql|mariadb/, "MySQL"],
    [/redis/, "Redis"],
    [/\b(npm|pnpm|yarn|bun)\b/, "Node"],
    [/php/, "PHP"],
    [/python/, "Python"],
  ];
  return known.find(([pattern]) => pattern.test(line))?.[1] ?? baseName(spec.executable);
}

export function describe(project: Project): string {
  const found = project.stacks.map((s) => s.toLowerCase().replace(/[^a-z]/g, ""));
  const has = (...names: string[]) => names.some((n) => found.includes(n));
  const front = has("react", "vue", "svelte", "angular", "nextjs", "next", "vite");
  const back = has("laravel", "django", "rails", "express", "php");
  if (has("tauri", "electron")) return "Desktop application";
  if (has("flutter", "flutterdart", "android")) return "Mobile application";
  if (front && back) return "Full-stack web application";
  if (back) return "Web backend";
  if (front) return "Web application";
  if (has("rust")) return "Rust project";
  if (has("python")) return "Python project";
  if (has("go")) return "Go project";
  if (has("net")) return ".NET project";
  if (has("php")) return "PHP project";
  if (has("ruby")) return "Ruby project";
  if (has("java", "gradle")) return "Java project";
  if (has("node", "javascript", "typescript")) return "JavaScript project";
  if (has("docker", "dockercompose")) return "Container stack";
  return "Project folder";
}
