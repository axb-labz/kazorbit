/** How each coding agent is told about the read-only server. */
import { isWindows } from "./platform";
export type ServerCommand = { command: string; args: string[] };

export const AGENTS = [
  ["claude", "Claude Code"],
  ["codex", "Codex"],
  ["cursor", "Cursor"],
  ["vscode", "VS Code"],
  ["other", "Other"],
] as const;
export type AgentId = (typeof AGENTS)[number][0];

/** Every shared project, or one of them. */
export type Scope = "all" | { project: string };

/** A name an agent can show, different for each project it is narrowed to. */
export const serverName = (scope: Scope) => {
  if (scope === "all") return "kazorbit";
  const slug = scope.project
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-|-$/g, "");
  return `kazorbit-${slug || "project"}`;
};

/** One argument as a POSIX shell reads it, or on Windows, Command Prompt and PowerShell. */
export const shellQuote = (part: string) => {
  if (isWindows) return /^[\w.\\/:=@+,-]+$/.test(part) ? part : `"${part}"`;
  return /^[\w./:=@%+,-]+$/.test(part) ? part : `'${part.replaceAll("'", `'\\''`)}'`;
};

/** Everything is added once for the person; a single project, in its own folder. */
export function connection(
  agent: AgentId,
  scope: Scope,
  { command, args }: ServerCommand,
): { where: string; file: string; text: string } {
  const name = serverName(scope);
  const everywhere = scope === "all";
  const line = [command, ...args].map(shellQuote).join(" ");
  const json = (value: object) => JSON.stringify(value, null, 2);
  const inProject = "Save this in the project's folder. If the file exists, add the entry to it.";
  switch (agent) {
    case "claude":
      return {
        where: everywhere
          ? "Run this in a terminal, once."
          : "Run this in a terminal, in the project's folder.",
        file: "Terminal",
        text: `claude mcp add ${everywhere ? "--scope user " : ""}${name} -- ${line}`,
      };
    case "codex":
      return { where: "Run this in a terminal.", file: "Terminal", text: `codex mcp add ${name} -- ${line}` };
    case "cursor":
      return {
        where: everywhere
          ? "Save this in your home folder. If the file exists, add the entry to it."
          : inProject,
        file: everywhere ? "~/.cursor/mcp.json" : ".cursor/mcp.json",
        text: json({ mcpServers: { [name]: { command, args } } }),
      };
    case "vscode":
      return {
        where: everywhere
          ? 'Run "MCP: Open User Configuration" from the command palette and add the entry.'
          : inProject,
        file: everywhere ? "mcp.json" : ".vscode/mcp.json",
        text: json({ servers: { [name]: { type: "stdio", command, args } } }),
      };
    case "other":
      return {
        where: "Add this to your agent's MCP server settings.",
        file: "MCP settings",
        text: json({ mcpServers: { [name]: { command, args } } }),
      };
  }
}
