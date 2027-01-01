# Contributing

Thanks for helping. Bug reports with exact steps are as useful as code.

Kazorbit is licensed under [AGPL-3.0-only](LICENSE). By sending a pull request you agree that your
contribution is licensed the same way, and that you have the right to license it.

## Set up

You need Rust (1.97 or newer), Node 24 and the [Tauri prerequisites](https://tauri.app/start/prerequisites/)
for your system. Linux is the tested system; what differs between systems lives in `src/platform/`.
CI runs the tests on Linux, macOS and Windows.

```sh
npm ci
npm run tauri dev
```

The app keeps its catalog in your app data folder. To try things without touching your own
library, point it somewhere else:

```sh
XDG_DATA_HOME=/tmp/kazorbit-dev npm run tauri dev
```

## Before you open a pull request

```sh
npm run format:check
npm test                 # builds the interface and runs the browser tests (needs Chromium)
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

- A bug fix comes with a test that fails without it.
- Use disposable fixtures. Tests must never read or change real projects.

## Rules the code keeps

These protect people's files. A change that breaks one will not be merged.

- Adding, scanning or inspecting a folder never runs anything that the folder supplies,
  including Git hooks, filters and monitors.
- Nothing is started, installed or migrated without an explicit action from the user.
- Cleanup only moves what it can recreate, shows it first, and can be undone until purged.
- Backup never writes to the source and restore never overwrites.
- Environment variable values are not stored or shown, only names.
- No telemetry, no account and no network calls of Kazorbit's own. Anything that uses the network
  goes through the user's own tools, and the user started it.

After changing a dependency, run `npm run notices` and commit `THIRD-PARTY-NOTICES.txt`.

## Layout

| Path | What it holds |
| --- | --- |
| `src/lib.rs` | Core library, and what the app and the MCP server share |
| `src/catalog/` | The library: projects, workspaces, saved services, settings |
| `src/supervise/` | Starting, watching and stopping services and scripts |
| `src/tasks/` | Toolkit tasks: installs, audits, Git sync and project generators |
| `src/doctor/`, `src/release/` | Doctor and release checks |
| `src/security.rs`, `src/export.rs`, `src/runtimes/` | Secret scan, clean export and runtime version checks |
| `src/setup/` | Suggesting how a project is run; `setup_file.rs` reads and writes `kazorbit.json` |
| `src/cleanup/`, `src/archive/` | Cleanup and backup on Linux and macOS; `src/windows/` holds the Windows stand-ins |
| `src/platform/` | What differs between Linux, macOS and Windows: processes, ports, filesystem |
| `src/main.rs`, `src/app/` | The desktop app: startup, and the commands the window may call |
| `src/mcp/`, `src/bin/kazorbit-mcp.rs` | Read-only MCP server and its standalone program |
| `src/ui/`, `src/App.tsx` | Interface |
| `src/ui/toolkit/` | The developer toolkit: `tools.ts` lists every tool, one folder per sidebar section |
| `src/styles/` | The stylesheet, one file per area, imported in order by `index.css` |
| `tests/` | Rust integration tests and browser tests |

Each larger module is a short parent file, such as `src/supervise.rs`, with its parts in the folder
of the same name.
