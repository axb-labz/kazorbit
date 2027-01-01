# Changelog

## 0.1.0

First public beta. Linux is the tested system; macOS and Windows builds are experimental.

- Project library with workspaces you can drag projects between, search and folder scanning. A scan leaves out projects you removed
- Branch and last commit, including for a folder inside a larger repository
- A Running page listing each project beside its services and output
- Shared setup file (`kazorbit.json`), offered for review before anything runs
- A developer toolkit for one project, a workspace or the whole library: cleanup, dependency install,
  audit and updates, Git fetch, pull, push and tidy, archiving with a backup, health checks, ports and
  saved-service diagnostics, runtime version checks, environment file repair, a secret scan, project
  generators, your own templates and scripts, release files and reports, clean exports, saved routines and a history of what you did
- Uncommitted and unpushed work, missing tools and dependencies, port clashes and disk that can be
  cleared, listed in the toolkit and on each project, with findings you can dismiss and restore
- Handover report for each project, and failure details to copy to a coding agent
- Change a project's or component's folder after moving it
- Launch profiles with several services, readiness checks, logs, restart and stop
- Auto-detect for DDEV, Lando, Sail, Docker Compose, Supabase, Procfiles and framework dev servers
- Project scripts from package.json, Composer, Cargo and Flutter
- Project checks, release readiness scan, disk cleanup with quarantine
- Verified backup and restore, with progress, cancel and removal of unfinished copies
- Read-only MCP server for coding agents, and an Agents page to choose the projects they can ask
  about, what they can read and how each agent connects, with a list of what they asked for
- Editable keyboard shortcuts
- Themes, accent colours, interface size, start view, hideable tabs and optional stop and close warnings
- Licensed under AGPL-3.0-only
- Experimental macOS builds (Apple silicon and Intel) and a Windows installer. Windows does not yet
  offer backup, restore or disk cleanup
