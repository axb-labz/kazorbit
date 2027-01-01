/** Every tool in the toolkit: the section it is a tab of and what it is for. */
import { HardHat, LayoutDashboard, Plus, Share2, Stethoscope, Workflow, type LucideIcon } from "lucide-react";
import { canCleanUp } from "../platform";
import type { Section } from "./store";

export type Tool = {
  id: string;
  label: string;
  about: string;
  /** Whether the choice of project or workspace narrows what it shows. */
  scoped: boolean;
};

export const GROUPS: { id: Section; label: string; icon: LucideIcon; tools: Tool[] }[] = [
  {
    id: "overview",
    label: "Overview",
    icon: LayoutDashboard,
    tools: [
      {
        id: "today",
        label: "Today",
        about: "What needs you, the most urgent first.",
        scoped: true,
      },
      {
        id: "history",
        label: "History",
        about: "What you have done in Kazorbit on this computer, newest first.",
        scoped: false,
      },
    ],
  },
  {
    id: "maintain",
    label: "Maintain",
    icon: HardHat,
    tools: [
      ...(canCleanUp
        ? [
            {
              id: "clean",
              label: "Clean up",
              about:
                "Build output and installed dependencies that can be recreated. They are quarantined first.",
              scoped: true,
            },
          ]
        : []),
      {
        id: "dependencies",
        label: "Dependencies",
        about: "Install what is missing, and ask each package registry what is vulnerable or newer.",
        scoped: true,
      },
      {
        id: "git",
        label: "Git",
        about: "Every repository at once. Fetching changes no files, and pulling only fast-forwards.",
        scoped: true,
      },
      {
        id: "archive",
        label: "Archive",
        about: "Put finished work away without losing it, and bring it back.",
        scoped: true,
      },
    ],
  },
  {
    id: "diagnose",
    label: "Diagnose",
    icon: Stethoscope,
    tools: [
      {
        id: "health",
        label: "Health check",
        about: "Tools, lockfiles, environment names, ports, Docker and Git.",
        scoped: true,
      },
      {
        id: "ports",
        label: "Ports and services",
        about: "What is listening, which project it came from, and what will stop a setup from starting.",
        scoped: true,
      },
      {
        id: "environment",
        label: "Environment",
        about: "The runtime versions each project asks for and its variable names. Values are never shown.",
        scoped: true,
      },
      {
        id: "security",
        label: "Security",
        about: "Keys, tokens and passwords sitting in project files. What is found is never shown in full.",
        scoped: true,
      },
    ],
  },
  {
    id: "create",
    label: "Create",
    icon: Plus,
    tools: [
      {
        id: "new",
        label: "New project",
        about: "Start from an official generator. The new project joins your library, under Git.",
        scoped: false,
      },
      {
        id: "templates",
        label: "My templates",
        about: "Your own starting points, saved from projects you already have.",
        scoped: false,
      },
      {
        id: "scripts",
        label: "Scripts",
        about: "The scripts your projects declare. Run one, or the same one across several projects.",
        scoped: true,
      },
    ],
  },
  {
    id: "publish",
    label: "Publish",
    icon: Share2,
    tools: [
      {
        id: "release",
        label: "Release readiness",
        about: "How close each project is to being shared, nearest first.",
        scoped: true,
      },
      {
        id: "documents",
        label: "Documentation",
        about: "READMEs, handover reports and a brief for your coding agent.",
        scoped: true,
      },
      {
        id: "export",
        label: "Export project",
        about:
          "A clean copy to hand over, without environment files, key files or anything that can be rebuilt.",
        scoped: true,
      },
    ],
  },
  {
    id: "automate",
    label: "Automate",
    icon: Workflow,
    tools: [
      {
        id: "routines",
        label: "Routines",
        about: "Checks that run together, on demand or daily.",
        scoped: false,
      },
    ],
  },
];
