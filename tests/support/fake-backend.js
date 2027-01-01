// Stands in for the Rust backend so the built interface can run in a plain browser.
// Used by the UI tests and for documentation screenshots. All data is invented.
(() => {
  const now = Math.floor(Date.now() / 1000);
  const home = "/home/dev/code";
  const project = (id, name, stacks, extra = {}) => ({
    id,
    name,
    root: `${home}/${id}`,
    stacks,
    evidence: [],
    lifecycle: "active",
    last_opened: now - 3600,
    tags: [],
    missing: false,
    git: {
      state: "known",
      branch: "main",
      dirty: false,
      last_commit: { subject: "feat: add task filters", time: now - 7200 },
    },
    ...extra,
  });
  const projects = [
    project("orchard", "Orchard", ["JavaScript", "React", "PHP", "Laravel"]),
    project("tidepool", "Tidepool", ["JavaScript"]),
    project("lantern", "Lantern", ["Flutter/Dart"]),
    project("fieldnote", "FieldNote", ["Rust", "Tauri"]),
    project("relay", "Relay", ["Python", "Docker Compose"]),
    project("toolshed", "Toolshed", ["Go"]),
  ];
  const collections = [
    { id: "studio", name: "Studio", project_ids: ["orchard", "tidepool", "lantern"] },
    { id: "personal", name: "Personal", project_ids: ["fieldnote", "relay", "toolshed"] },
  ];
  const spec = (id, executable, args, cwd, port) => ({
    id,
    executable,
    args,
    cwd,
    env_refs: [],
    depends_on: [],
    port,
    readiness: port ? { host: "localhost", port, timeout_ms: 30000 } : null,
  });
  const profiles = {
    orchard: [
      {
        id: "orchard-dev",
        project_id: "orchard",
        name: "Develop",
        services: [
          spec("backend", "php", ["artisan", "serve"], `${home}/orchard`, 8000),
          spec("vite", "npx", ["vite"], `${home}/orchard`, 5173),
          spec("database", "postgres", ["-D", "data"], `${home}/orchard`, 5432),
        ],
      },
    ],
  };
  // Tidepool stands for a DDEV project, FieldNote for one nothing is recognised in.
  const detected = (projectId) => {
    if (projectId === "fieldnote") return [];
    const cwd = `${home}/${projectId}`;
    const vite = { ...spec("vite", "npm", ["run", "dev"], cwd, 5173), depends_on: [] };
    const ddev = {
      ...spec("ddev", "ddev", ["start"], cwd, null),
      stop: { executable: "ddev", args: ["stop"] },
      background: true,
      url: `https://${projectId}.ddev.site`,
    };
    return [
      {
        id: "ddev",
        title: "DDEV",
        summary: "Run the site in containers with DDEV.",
        found: [".ddev/config.yaml", "package.json → dev"],
        services: [ddev, { ...vite, depends_on: ["ddev"] }],
        notes: ["The dev server runs on your computer."],
        ready: true,
      },
      {
        id: "local",
        title: "On this computer",
        summary: "Run the dev servers directly, without containers.",
        found: ["artisan", "package.json → run dev"],
        services: [spec("backend", "php", ["artisan", "serve"], cwd, 8000), vite],
        notes: [],
        ready: true,
      },
    ];
  };
  let runs = [];
  const running = (projectId) => {
    const profile = profiles[projectId][0];
    return {
      project_id: projectId,
      kind: "profile",
      name: profile.name,
      profile_id: profile.id,
      state: "running",
      message: null,
      services: profile.services.map((s, i) => ({
        id: s.id,
        state: "running",
        health: "ready",
        pid: 4200 + i,
        port: s.port,
        message: null,
        logs: [`${s.id} listening on ${s.port}`],
      })),
    };
  };
  // As a new library has it: nothing shared, and service output off.
  const agents = {
    access: { enabled: true, status: true, checks: true, cleanup: true, logs: false },
    shared: [],
    calls: [
      {
        at: now - 120,
        client: "claude-code",
        tool: "get_recent_logs",
        project_id: "orchard",
        outcome: "refused",
      },
      { at: now - 180, client: "claude-code", tool: "get_project", project_id: "orchard", outcome: "ok" },
      { at: now - 200, client: "codex", tool: "list_projects", project_id: null, outcome: "ok" },
    ],
  };
  const component = (project_id, name, root) => ({
    id: `c-${name}`,
    project_id,
    name,
    root,
    stacks: [],
    evidence: [],
  });
  const archived = (destination) => ({ destination, verified: true, file_count: 42, total_bytes: 2400000 });
  const calls = [];
  const fake = {
    calls,
    failWith: {},
    // Milliseconds a command takes, for the ones a test wants to catch midway.
    slow: {},
    start: (id) => (runs = [running(id)]),
  };
  window.__fake = fake;
  Object.assign(fake, { freed: [], cleaned: [] });
  const tasks = [];
  const kept = [];
  const newTask = (kind, projectId, title) => {
    const task = {
      id: tasks.length + 1,
      kind,
      project_id: projectId,
      title,
      state: "running",
      step: 0,
      steps: 1,
      command: kind,
      summary: "",
      packages: [],
      skipped: [],
      lines: [`$ ${kind}`],
      root: home,
      started_at: now,
      finished_at: null,
      polls: 0,
    };
    tasks.push(task);
    return structuredClone(task);
  };
  const finish = (task) => {
    Object.assign(task, { state: "done", summary: "Finished", finished_at: now });
    if (task.kind === "audit") {
      task.summary = "1 package with advisories";
      task.packages = [
        {
          folder: "",
          name: "lodash",
          current: "<4.17.21",
          latest: null,
          severity: "high",
          note: "Prototype pollution",
        },
      ];
    }
    if (task.kind === "push") fake.pushed = true;
  };
  const handlers = {
    list_projects: () => structuredClone(projects),
    list_collections: () => structuredClone(collections),
    create_collection: ({ name }) => {
      const made = { id: name.toLowerCase(), name, project_ids: [] };
      collections.push(made);
      return structuredClone(made);
    },
    add_project_to_collection: ({ collectionId, projectId }) => {
      const found = collections.find((c) => c.id === collectionId);
      if (!found.project_ids.includes(projectId)) found.project_ids.push(projectId);
    },
    remove_project_from_collection: ({ collectionId, projectId }) => {
      const found = collections.find((c) => c.id === collectionId);
      found.project_ids = found.project_ids.filter((id) => id !== projectId);
    },
    refresh_project: ({ id }) => projects.find((p) => p.id === id),
    get_project: ({ id }) => ({ project: projects.find((p) => p.id === id), components: [], profiles: [] }),
    list_service_profiles: ({ projectId }) => profiles[projectId] ?? [],
    detect_setups: ({ projectId }) => detected(projectId),
    save_service_profile: ({ projectId, profileId, name, services }) => {
      const all = (profiles[projectId] ??= []);
      const saved = { id: profileId ?? `${projectId}-${all.length}`, project_id: projectId, name, services };
      const at = all.findIndex((p) => p.id === saved.id);
      if (at < 0) all.push(saved);
      else all[at] = saved;
      return saved;
    },
    delete_service_profile: ({ profileId }) => {
      for (const id of Object.keys(profiles)) profiles[id] = profiles[id].filter((p) => p.id !== profileId);
    },
    launch_service_profile: ({ profileId }) => {
      const id = Object.keys(profiles).find((id) => profiles[id].some((p) => p.id === profileId));
      runs = [...runs.filter((r) => r.project_id !== id), running(id)];
      return running(id);
    },
    stop_service_profile: ({ projectId }) => {
      runs = runs.filter((r) => r.project_id !== projectId);
    },
    stop_run_service: ({ projectId, serviceId }) => {
      const run = runs.find((r) => r.project_id === projectId);
      const service = run.services.find((s) => s.id === serviceId);
      Object.assign(
        service,
        fake.stopFails
          ? { health: "stop-failed", message: "the stop command failed: exit status 1" }
          : { state: "stopped", health: "stopped", message: "stopped by you" },
      );
      return run;
    },
    release_service: ({ serviceId }) => {
      const service = runs[0].services.find((s) => s.id === serviceId);
      Object.assign(service, { state: "stopped", health: "stopped", message: "left running" });
      return runs[0];
    },
    list_runs: () => structuredClone(runs),
    list_scripts: ({ projectId }) => [
      {
        id: "s1",
        name: "test",
        source: "package.json",
        executable: "npm",
        args: ["run", "test"],
        cwd: `${home}/${projectId}`,
      },
    ],
    security_scan: ({ projectId }) => ({
      scanned: 120,
      skipped: 0,
      truncated: false,
      findings:
        projectId === "orchard"
          ? [
              {
                kind: "token",
                path: "config/keys.ts",
                line: 12,
                detail: "Looks like an access token",
                tracked: true,
              },
              ...(fake.ignored
                ? []
                : [
                    {
                      kind: "env-exposed",
                      path: ".env",
                      line: null,
                      detail: "Git does not ignore it",
                      tracked: false,
                    },
                  ]),
            ]
          : [],
    }),
    runtime_checks: ({ projectId }) =>
      projectId === "tidepool"
        ? [{ tool: "Node.js", wanted: "20", source: ".nvmrc", installed: "22.11.0", state: "mismatch" }]
        : [],
    service_diagnostics: ({ projectId }) =>
      projectId === "orchard"
        ? [{ profile: "Develop", service: "database", level: "bad", detail: "postgres was not found" }]
        : [],
    export_plan: () => ({
      files: 310,
      bytes: 2400000,
      left_out: [".env", "node_modules/"],
      left_out_total: 2,
      too_large: false,
    }),
    export_project: ({ destination }) => ({ destination, files: 310, bytes: 2400000 }),
    create_project_archive: ({ destination }) => archived(destination),
    set_lifecycle: ({ id, lifecycle }) => {
      projects.find((p) => p.id === id).lifecycle = lifecycle;
    },
    export_setup_file: ({ replace }) => {
      const written = replace || !fake.setupFile;
      fake.setupFile = true;
      return written;
    },
    failure_report: ({ serviceId }) => `A service in my project failed.\nService: ${serviceId}`,
    handover_report: ({ projectId }) => `# ${projectId}: handover\n\n## How to run it`,
    port_clashes: () => [
      {
        project_id: "tidepool",
        kind: "ports",
        level: "note",
        title: "Port 5173 is also used by Orchard",
        detail: "They cannot run at the same time.",
        action: "open",
      },
    ],
    attention: ({ projectId }) =>
      projectId === "lantern" && !fake.pushed
        ? [
            {
              project_id: "lantern",
              kind: "git",
              level: "warn",
              title: "3 commits not pushed",
              detail: "On main. Push to keep a copy elsewhere.",
              action: "push",
            },
          ]
        : [],
    move_project: ({ id, path }) => {
      const found = projects.find((p) => p.id === id);
      found.root = path.replace(/^~/, home);
      return found;
    },
    list_quarantine: () => window.__fake.quarantine ?? [],
    purge_quarantine: () => 1000,
    verify_project_archive: () => ({ files: [1, 2, 3] }),
    archive_progress: () => null,
    find_interrupted_archives: () => [".kazorbit-partial-1-2-0"],
    discard_interrupted_archive: () => null,
    add_folder: () => projects[1],
    // Never finishes, so the dialog stays open.
    scan_root: () => new Promise(() => {}),
    get_settings: () => ({
      editor: null,
      terminal: null,
      detected_editor: "codium",
      detected_terminal: "kitty",
      editors: ["codium"],
      terminals: ["kitty"],
      stop_background_on_exit: false,
      data_folder: "/home/dev/.local/share/com.abubunamay.kazorbit",
    }),
    "plugin:app|version": () => "0.1.0",
    get_mcp_config: ({ projectId }) => ({
      command: "/usr/bin/kazorbit-mcp",
      args: [
        "--catalog",
        "/home/dev/.local/share/kazorbit/catalog.sqlite",
        ...(projectId ? ["--project-id", projectId] : []),
      ],
    }),
    get_agents: () => structuredClone(agents),
    save_agent_access: ({ access }) => {
      agents.access = access;
    },
    set_agent_projects: ({ ids, shared }) => {
      const rest = agents.shared.filter((id) => !ids.includes(id));
      agents.shared = shared ? [...rest, ...ids] : rest;
    },
    clear_agent_activity: () => {
      agents.calls = [];
    },
    "plugin:dialog|open": () => `${home}/picked`,
    "plugin:dialog|save": () => `${home}/picked.txt`,
    "plugin:event|listen": () => 1,
    "plugin:event|unlisten": () => null,
    "plugin:webview|set_webview_zoom": () => null,

    // --- Answers the interface only needs to arrive ---
    update_metadata: ({ id, name, tags }) => {
      Object.assign(
        projects.find((p) => p.id === id),
        { name, tags: [...new Set(tags)].slice(0, 20) },
      );
    },
    mark_opened: () => null,
    remove_project: ({ id }) =>
      projects.splice(
        projects.findIndex((p) => p.id === id),
        1,
      ).length > 0,
    correct_stack: () => null,
    add_component: ({ projectId, name, root }) => component(projectId, name, root),
    move_component: ({ id, path }) => component("orchard", id, path),
    merge_component: () => true,
    rename_collection: ({ id, name }) => {
      collections.find((c) => c.id === id).name = name;
    },
    delete_collection: ({ id }) => {
      collections.splice(
        collections.findIndex((c) => c.id === id),
        1,
      );
    },
    restart_service_profile: () => structuredClone(runs[0]),
    restart_run_service: () => structuredClone(runs[0]),
    cancel_service_start: () => true,
    run_script: ({ projectId, scriptId }) => {
      const made = {
        ...running("orchard"),
        project_id: projectId,
        kind: "script",
        name: handlers.list_scripts({ projectId }).find((s) => s.id === scriptId).name,
        services: [],
      };
      made.profile_id = null;
      return made;
    },
    stop_script: () => null,
    restore_project_archive: ({ destination }) => archived(destination),
    cancel_archive_operation: () => true,
    cancel_scan: () => true,
    restore_quarantined: () => null,
    release_diff_preview: () => "",
    save_text_file: () => null,
    save_settings: () => null,
    open_project_action: () => null,
    open_url: () => null,
    quit: () => null,

    // --- Toolkit ---
    system_info: () => ({
      tools: [
        { name: "Git", version: "2.47.1", state: "ok" },
        { name: "Node.js", version: "22.11.0", state: "ok" },
        { name: "PHP", version: "8.4.1", state: "ok" },
        { name: "Docker", version: "27.3.1", state: "off" },
        { name: "Bun", version: null, state: "missing" },
      ],
      disk_free: 84e9,
      disk_total: 512e9,
    }),
    task_plan: ({ projectId, kind }) => {
      const manager = { orchard: "composer", tidepool: "npm", relay: "" }[projectId];
      if (kind === "push") return [{ folder: "", command: "git push" }];
      // Lantern stands for a Flutter project: packages install, but nothing audits them.
      if (projectId === "lantern")
        return kind === "install" ? [{ folder: "", command: "flutter pub get" }] : [];
      return manager ? [{ folder: "", command: `${manager} ${kind}` }] : [];
    },
    start_task: ({ projectId, kind }) => newTask(kind, projectId, `${kind} · ${projectId}`),
    start_create: ({ name }) => newTask("create", null, `New project · ${name}`),
    list_tasks: () => {
      for (const task of tasks)
        if (task.state === "running" && !fake.holdTasks && ++task.polls > 1) finish(task);
      return structuredClone(tasks);
    },
    cancel_task: ({ id }) => {
      const task = tasks.find((t) => t.id === id);
      Object.assign(task, { state: "stopped", summary: "Stopped", finished_at: now });
    },
    adopt_project: () => structuredClone(projects[0]),
    list_generators: () => [
      {
        id: "react",
        title: "React",
        note: "Vite with TypeScript",
        command: "npm create vite@latest name",
        tool: "npm",
        available: true,
        underscores: false,
      },
      {
        id: "flutter",
        title: "Flutter",
        note: "A new app",
        command: "flutter create name",
        tool: "flutter",
        available: false,
        underscores: true,
      },
    ],
    ports: () =>
      [
        {
          port: 5173,
          exposed: false,
          pid: 4100,
          group: 4100,
          process: "node",
          command: "node vite",
          cwd: `${home}/tidepool`,
          own: false,
        },
        {
          port: 8080,
          exposed: true,
          pid: 4200,
          group: 4200,
          process: "python3",
          command: "python3 -m http.server 8080",
          cwd: "/tmp",
          own: false,
        },
        {
          port: 5432,
          exposed: false,
          pid: null,
          group: null,
          process: "",
          command: "",
          cwd: null,
          own: false,
        },
      ].filter((p) => !fake.freed.includes(p.port)),
    stop_listener: ({ port }) => void fake.freed.push(port),
    git_overview: ({ projectId }) => {
      const base = {
        repository: true,
        branch: "main",
        changed: 0,
        remote: true,
        upstream: true,
        ahead: 0,
        behind: 0,
        filtered: false,
      };
      if (projectId === "lantern") return { ...base, ahead: fake.pushed ? 0 : 3 };
      if (projectId === "orchard") return { ...base, behind: 2 };
      if (projectId === "tidepool") return { ...base, changed: 4, remote: false, upstream: false };
      return { ...base, repository: false };
    },
    environment: ({ projectId }) =>
      projectId === "orchard"
        ? [
            {
              folder: "",
              example: ".env.example",
              has_env: true,
              missing: fake.envFixed ? [] : ["APP_KEY"],
              undocumented: [],
              exposed: false,
              tracked: false,
              unreadable: [],
            },
          ]
        : [],
    fix_environment: ({ fix }) => void (fix === "ignore" ? (fake.ignored = true) : (fake.envFixed = true)),
    project_doctor: ({ path }) => ({
      overall_state: path.endsWith("relay") ? "fail" : "pass",
      required_env_names: [],
      checks: path.endsWith("relay")
        ? [
            {
              id: "docker",
              label: "Docker",
              state: "fail",
              summary: "The daemon is not running.",
              evidence: [],
              fix_preview: "Start Docker.",
            },
          ]
        : [],
    }),
    release_readiness: ({ path }) => {
      const bare = path.endsWith("toolshed") && !fake.added;
      return {
        project_name: path.split("/").at(-1),
        overall_state: bare ? "missing" : "present",
        findings: [
          {
            id: "readme",
            label: "README",
            state: bare ? "missing" : "present",
            summary: "Add a README.",
            evidence: [],
          },
        ],
        templates: bare ? [{ path: "README.md", content: "# Toolshed\n" }] : [],
        report_text: "",
      };
    },
    add_starting_file: () => void (fake.added = true),
    cleanup_preview: ({ projectId }) => {
      const path = projects.find((p) => p.id === projectId).root;
      const big = { orchard: 2.4e9, fieldnote: 6.1e9 }[path.split("/").at(-1)];
      return {
        project_root: path,
        created_at: now,
        expires_at: now + 600,
        fingerprint: path,
        items:
          big && !fake.cleaned.includes(path)
            ? [
                {
                  path: `${path}/target`,
                  relative_path: "target",
                  category: "build",
                  reason: "",
                  estimated_bytes: big,
                  metadata_fingerprint: "x",
                  regeneration_note: "",
                },
              ]
            : [],
        protected: [],
        uncertain: [],
      };
    },
    execute_cleanup: ({ plan }) => {
      fake.cleaned.push(plan.project_root);
      if (fake.cleanupBlocked) {
        return {
          state: "blocked",
          plan_fingerprint: plan.fingerprint,
          reclaimed_bytes: 0,
          quarantined_bytes: 0,
          items: [],
          message: "Cleanup blocked while an active service is running.",
        };
      }
      return {
        state: "completed",
        plan_fingerprint: plan.fingerprint,
        reclaimed_bytes: 0,
        quarantined_bytes: plan.items[0].estimated_bytes,
        items: [],
        message: "Moved",
      };
    },
    templates: () => structuredClone(kept),
    keep_template: ({ name }) => {
      const made = {
        id: `t${kept.length}`,
        name,
        source: home,
        files: 42,
        bytes: 180000,
        created_at: now,
        left_behind: 0,
      };
      kept.push(made);
      return made;
    },
    remove_template: ({ id }) =>
      void kept.splice(
        kept.findIndex((t) => t.id === id),
        1,
      ),
    use_template: () => structuredClone(projects[0]),
  };
  // A test that needs other data from the first moment leaves it here and reloads.
  const patch = sessionStorage.getItem("fake-patch");
  if (patch) new Function("fake", "handlers", patch)(fake, handlers);
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => {} };
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main" } },
    transformCallback: () => 0,
    invoke: async (command, args = {}) => {
      calls.push([command, args]);
      if (fake.slow[command]) await new Promise((done) => setTimeout(done, fake.slow[command]));
      if (fake.failWith[command]) throw { message: fake.failWith[command] };
      // A command the real backend does not have, or this one forgot, must not pass unseen.
      if (!handlers[command]) {
        const missing = new Error(`the fake backend has no ${command}`);
        // Thrown outside the call too, as many callers can do without an answer.
        setTimeout(() => {
          throw missing;
        });
        throw missing;
      }
      return handlers[command](args) ?? null;
    },
  };
})();
