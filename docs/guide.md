# Guide

The parts of Kazorbit that need more than a line. Start with the [README](../README.md).

## Developer toolkit

Each section has its tools as tabs. Pick what a tool acts on, all projects, a workspace or one
project, and it stays picked as you move between tools.

| Section | What you can do |
| --- | --- |
| Overview | See what needs attention, fix it from the same line, and read what was run |
| Maintain | Clean up, install and audit dependencies, fetch, pull, push and `git gc`, archive finished projects and bring them back |
| Diagnose | Check health, free a busy port, see what would stop a saved service starting, compare runtime versions, repair `.env` files, look for exposed secrets |
| Create | Start a project with an official generator or your own template, run scripts, the same one across several projects |
| Publish | Start missing release files, write a handover report, brief a coding agent on the docs, export a clean copy |
| Automate | Save checks as a routine, run by a click or when you first open Kazorbit each day |

An export leaves out environment files, key files, dependencies and build output. It does not rewrite
your source, so a key typed into a file is still there. The secret scan helps find those, and can miss
things.

Some of these use the network, through your own tools: auditing and update checks send package names
and versions to their registry, fetching and pushing talk to your Git remote, and generators download
code and run it. Each starts only when you ask, or from a routine you switched on. Stopping a process
on a port sends it a polite request to end (on Windows it is ended at once), and only works for your
own processes.

## Share how a project runs

Once a project is set up, open the menu beside its launch profile and choose **Save setup file to
share**. Kazorbit writes `kazorbit.json` in the project folder. Commit it. When someone else adds the
project, the file is offered first under auto-detect.

```json
{
  "kazorbit": 1,
  "profiles": [
    {
      "name": "Develop",
      "services": [
        { "id": "vite", "executable": "npm", "args": ["run", "dev"], "cwd": "web", "port": 5173 }
      ]
    }
  ]
}
```

The file is treated like any other code you did not write. Its commands are shown to you and nothing
runs until you set it up and press start. It cannot name a shell as its program, a folder outside the
project or an address outside your computer. It can name any other program, so read each command
before you start it. Kazorbit will not write a file that holds a path from your home folder or
something that looks like a password.

## Containers

Projects run by DDEV, Lando, Sail or Supabase keep running when Kazorbit closes, and it finds them
again when you open it. To have closing stop them too, turn it on in **Settings → Running services**.
Dev servers and other ordinary processes are always stopped on close.

If another service in the profile fails to start, a container project that is already up is left
running. Stop it from the project. If its stop command fails, Kazorbit says so, and the button beside
the service, "Stop tracking it and leave it running", does just that.

## Connect a coding agent

Agents can ask Kazorbit what is in your library and how a project is doing, instead of searching your
disk for it. Everything is on the **Agents** page.

1. **Share projects.** One at a time or a whole workspace. Nothing is shared until you pick it, and a
   project you add later starts private, even when its folder sits inside a shared one.
2. **Connect.** Pick Claude Code, Codex, Cursor, VS Code or another MCP client, and copy what it shows.
   One connection covers every shared project, or you can limit it to one.
3. **Choose what they read.** Running services, health and release checks and cleanup previews can each
   be turned off. Service output is off until you turn it on, and secret-like values in it are hidden,
   which is best effort.

The page also lists what each agent asked for. Access is read-only. It limits what Kazorbit hands out;
it is not a sandbox around an agent that can already open your files.

## Keyboard

These are the defaults. Change any of them in **Settings → Keyboard**. On a Mac, use ⌘ where it says
Ctrl.

| Keys | Action |
| --- | --- |
| Ctrl K | Search projects and actions |
| Ctrl O | Add a project folder |
| Ctrl 1 to 5 | Switch view (3 is the toolkit) |
| Ctrl Enter | Start or stop the open project |
| Ctrl Shift Enter | Restart its services |
| Ctrl I | Open it in your editor |
| Ctrl T | Open a terminal there |
| Ctrl B | Open the running site in your browser |

## Where your data is

Your library is in one folder:

- Linux: `~/.local/share/com.abubunamay.kazorbit/`
- macOS: `~/Library/Application Support/com.abubunamay.kazorbit/`
- Windows: `%APPDATA%\com.abubunamay.kazorbit\`

Removing a project from Kazorbit, or uninstalling Kazorbit, leaves your project folders alone. Cleaned
folders wait in `.kazorbit-trash` inside their project until you delete or restore them.
