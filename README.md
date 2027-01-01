<p align="center">
  <img src="icons/icon.svg" alt="Kazorbit logo" width="128">
</p>

<h1 align="center">Kazorbit</h1>

<p align="center"><b>All your projects in one place, ready to run</b></p>

<p align="center">
  A free desktop app that finds the projects on your computer,<br>
  remembers how each one runs, and starts it with one press.
</p>

<p align="center">
  <a href="#install"><b>Install</b></a> ·
  <a href="https://kazorbit.abubunamay.com">Website</a> ·
  <a href="#what-it-does">What it does</a> ·
  <a href="docs/guide.md">Guide</a> ·
  <a href="#what-it-will-not-do">What it will not do</a> ·
  <a href="https://github.com/axb-labz/kazorbit/issues">Report a problem</a>
</p>

<p align="center">
  <a href="https://github.com/axb-labz/kazorbit/actions/workflows/ci.yml"><img src="https://github.com/axb-labz/kazorbit/actions/workflows/ci.yml/badge.svg?branch=main" alt="Automated checks"></a>
</p>

> [!NOTE]
> **First public beta.** Kazorbit has always been a personal tool, and this is its first time out in
> public. Parts made only for my own setup were taken out to get it ready for everyone, so expect some
> rough edges, and things that work on my computer but not yet on yours.
>
> Linux is the tested system. The macOS and Windows builds are [experimental](#platforms). Please read the
> [known limitations](docs/limitations.md), and [tell me](https://github.com/axb-labz/kazorbit/issues) what
> breaks.

![A project in Kazorbit with its backend, Vite and database running](docs/images/project.webp)

<p align="center"><sub>The projects in these pictures are made up.</sub></p>

## How it works

1. **Add your projects.** Pick a folder, or scan the one where you keep your code. Nothing in it is run.
2. **Check how each one starts.** Kazorbit reads the project's files and suggests the services. It knows
   DDEV, Lando, Laravel Sail, Docker Compose, Supabase, Procfiles and the usual framework dev servers.
3. **Press start.** Services start in order. You see their logs, which ones are ready and where to open
   them.

It needs no account and sends no telemetry, and Kazorbit itself contacts no server.

## What it does

### Every day

- **Keep projects together.** Group them into workspaces, and search by name, stack or tag.
- **Start, stop and restart** a whole project or one service, and run the scripts it already has.
- **See what needs you.** Work not committed or pushed, missing tools and dependencies, and ports two
  projects both want.
- **Hand it over.** Save how a project runs as `kazorbit.json`, or write a report on how to run it, what it
  needs and what is unfinished.

### Across all your projects

| Get disk space back | Answer your coding agent |
| --- | --- |
| ![Build folders from several projects, with their sizes](docs/images/cleanup.webp) | ![A list of projects, three of them shared with agents](docs/images/agents.webp) |
| Build output and dependencies go to quarantine first. You can restore them until you delete them. | Agents can read about the projects you share, over MCP. They cannot change anything. |

- **Look after them.** Install, audit and update dependencies. Fetch, pull and push Git.
- **Find what is wrong.** Check health, free a busy port, compare runtime versions and look for exposed
  secrets.
- **Back up.** Make a verified copy, uncommitted work included, and restore it to a new folder.
- **Get ready to publish.** Find missing release files, and export a clean copy.
- **Start something new** from an official generator or your own template.

The [guide](docs/guide.md) covers the toolkit, shared setup files, containers, agents and keyboard
shortcuts.

## Install

You need Git 2.31 or newer, and the tools your own projects use. Download from the
[releases page](https://github.com/axb-labz/kazorbit/releases). The files are not signed with a paid certificate, so Windows and
macOS warn about them. Check what you downloaded against `SHA256SUMS`.

### Linux

Needs a distribution with WebKitGTK 4.1, such as Ubuntu 22.04, Debian 12 or a current Fedora, or
newer. To check a download, save `SHA256SUMS` beside it and run
`sha256sum -c SHA256SUMS --ignore-missing`.

| Package | Install |
| --- | --- |
| `.deb` (Debian, Ubuntu) | `sudo apt install ./Kazorbit_*_amd64.deb` |
| `.rpm` (Fedora) | `sudo dnf install ./Kazorbit-*.x86_64.rpm` |
| `.AppImage` | `chmod +x Kazorbit_*.AppImage` and run it |

### macOS

Needs macOS 12 or newer, and Git (`xcode-select --install`). Take the `aarch64.dmg` for Apple silicon
or the `x64.dmg` for Intel, open it and drag Kazorbit to Applications. To check a download, run
`shasum -a 256 -c SHA256SUMS --ignore-missing`.

The app is not notarised by Apple, so the first start is blocked with a message that it could not be
checked. Open **System Settings → Privacy & Security**, find the line about Kazorbit and choose
**Open Anyway**.

### Windows

Needs Windows 10 or 11, 64-bit, and [Git for Windows](https://git-scm.com/download/win). Run the
`x64-setup.exe`. It installs for your user only, and downloads the Microsoft WebView2 runtime if the
computer does not have it. To check a download, compare the output of
`Get-FileHash .\Kazorbit_*-setup.exe` in PowerShell with the line in `SHA256SUMS`.

The installer is not signed, so SmartScreen says **Windows protected your PC**. Choose **More info**,
then **Run anyway**.

### Build from source

Needs Rust 1.97 or newer, Node 24 and the [Tauri prerequisites](https://tauri.app/start/prerequisites/) for
your system.

```sh
npm ci
npm run tauri build
```

Packages land in `target/release/bundle/`. To run without packaging, use `npm run tauri dev`.

## Platforms

| | Linux | macOS (experimental) | Windows (experimental) |
| --- | --- | --- | --- |
| Library, auto-detect, launch, scripts, logs | Yes | Yes | Yes |
| Developer toolkit, health and release checks, MCP server | Yes | Yes | Yes |
| Backup and restore | Yes | Yes | Not yet |
| Disk cleanup and quarantine | Yes | Yes | Not yet |
| Laravel Sail auto-detect | Yes | Yes | No, Docker Compose is offered |

Experimental means a release is built only after the automated tests pass on that system, but the app
has had little or no hands-on use there. Please report what you find.

Backup and cleanup rely on filesystem guarantees that have not been built for Windows, so the app
does not offer them there rather than offering a weaker version.

## What it will not do

- Adding, scanning or inspecting a folder does not run anything that folder supplies, including Git
  hooks, filters and monitors.
- It never starts, installs or migrates anything unasked. Detected commands are shown to you, and
  wait until you press start.
- Closing it or stopping a project ends only what you started from it. For DDEV, Lando, Sail, Compose
  and Supabase that means running their own stop command. The one exception is the port list, where
  you can ask it to stop any process of yours, after confirming.
- It does not show or share environment values. Comparing `.env` with its example reads names only.
  A backup is the exception: a full, unencrypted copy of the folder, `.env` files included.

Commands you choose to start run with your own user's rights. Read them first, especially in a project
you did not write.

## Known limitations

Backups, cleanup, scans and the experimental systems each have limits worth knowing before you rely on
them. They are listed in [known limitations](docs/limitations.md).

## Contributing and security

See [CONTRIBUTING.md](CONTRIBUTING.md) and [SECURITY.md](SECURITY.md).

## Licence

Copyright (C) 2026 AXB LABZ.

Kazorbit is free software under the [GNU Affero General Public License, version 3 only](LICENSE)
(`AGPL-3.0-only`). You may use, study, change and share it. If you share a changed version, or let
people use one over a network, you must offer them its source under the same licence. It comes with no
warranty.
