import assert from "node:assert/strict";
import test from "node:test";
import { joinCommand, splitCommand } from "../src/ui/format.ts";
import { openApp, type App } from "./support/browser.ts";

async function withApp(run: (app: App) => Promise<void>, width?: number, height?: number) {
  const app = await openApp(width, height);
  try {
    await run(app);
    assert.deepEqual(app.errors, [], "the page threw");
  } finally {
    await app.close();
  }
}
const open = async (app: App, name: string) => {
  await app.click(".tree-item", name);
  await app.waitFor(`document.querySelector('.project-head h1')?.textContent === ${JSON.stringify(name)}`);
};

test("a project never offers to launch another project's services", () =>
  withApp(async (app) => {
    await app.click(".hero-actions .primary", "Develop");
    await app.waitFor("document.querySelector('.banner strong')?.textContent.includes('ready')");
    assert.deepEqual(await app.calls("launch_service_profile"), [{ profileId: "orchard-dev" }]);

    await open(app, "Tidepool");
    assert.equal(await app.evaluate("document.querySelectorAll('.service-list li').length"), 0);
    await app.click(".hero-actions .button", "Set up services");
    // Tidepool has no profile yet, so the ways to run it are offered instead of anything starting.
    await app.waitFor("document.querySelectorAll('.modal .setup').length === 2");
    assert.equal((await app.calls("launch_service_profile")).length, 1);
  }));

test("running services show their state, ports and web addresses", () =>
  withApp(async (app) => {
    await app.click(".hero-actions .primary", "Develop");
    await app.waitFor("document.querySelectorAll('.url').length === 2");
    assert.match(await app.text(".url"), /localhost:8000/);
    assert.equal(await app.evaluate("document.querySelectorAll('.status-list em.tone-good').length"), 3);
    await app.click("[aria-label='Stop vite']");
    assert.deepEqual(await app.calls("stop_run_service"), [{ projectId: "orchard", serviceId: "vite" }]);
  }));

test("success messages stay on screen and backend errors are shown as written", () =>
  withApp(async (app) => {
    const add = async () => {
      await app.click("[aria-label='Add project or workspace']");
      await app.click(".menu-item", "Add project folder");
    };
    await add();
    await app.waitFor("document.querySelector('.toast')?.textContent.includes('Added')");
    await new Promise((done) => setTimeout(done, 500));
    assert.match(await app.text(".toast"), /Added Tidepool/);

    await app.evaluate("window.__fake.failWith.add_folder = 'that folder does not exist'");
    await add();
    await app.waitFor("document.querySelector('.toast-bad')?.textContent.includes('does not exist')");
    assert.equal(await app.evaluate("document.querySelectorAll('.tree-item').length"), 6);
  }));

test("searching never changes the open project until a result is chosen", () =>
  withApp(async (app) => {
    await open(app, "Lantern");
    await app.type(".search input", "orch");
    assert.equal(await app.text(".project-head h1"), "Lantern");
    await app.click(".search-results .menu-item", "Orchard");
    await app.waitFor("document.querySelector('.project-head h1')?.textContent === 'Orchard'");
  }));

test("every view opens, and each tab renders", () =>
  withApp(async (app) => {
    for (const [label, heading] of [
      ["Running", "Running"],
      ["Toolkit", "Developer toolkit"],
      ["Agents", "Agents"],
      ["Settings", "Settings"],
    ]) {
      await app.click(`[aria-label='${label}']`);
      await app.waitFor(
        `document.querySelector('h1.page-title')?.textContent === ${JSON.stringify(heading)}`,
      );
    }
    await app.click("[aria-label='Library']");
    for (const tab of ["Logs", "Scripts", "Storage", "Needs attention", "Release", "Readiness"]) {
      await app.click(".tab", tab);
      assert.ok((await app.text(".tabpanel")).length > 0, `${tab} is empty`);
    }
  }));

test("panels never overlap and dialogs stay inside the window", () =>
  withApp(
    async (app) => {
      const gap = await app.evaluate<number>(
        "document.querySelector('.services').getBoundingClientRect().top - document.querySelector('.project').getBoundingClientRect().bottom",
      );
      assert.ok(gap >= -1, `services panel overlaps the project by ${-gap}px`);
      await app.click(".profile-picker .button", "Edit");
      const bottom = await app.evaluate<number>(
        "document.querySelector('.modal').getBoundingClientRect().bottom",
      );
      assert.ok(bottom <= 620, `dialog ends at ${bottom}px in a 620px window`);
    },
    920,
    620,
  ));

test("nothing overflows sideways at the smallest and a large window", async () => {
  for (const [width, height] of [
    [920, 620],
    [1280, 820],
    [1720, 1050],
  ]) {
    await withApp(
      async (app) => {
        await app.click(".hero-actions .primary", "Develop");
        await app.waitFor("document.querySelectorAll('.url').length === 2");
        const overflow = await app.evaluate<string[]>(
          `[document.documentElement, ...document.querySelectorAll('.columns, .columns > *')]
             .filter(e => e.scrollWidth > e.clientWidth + 1).map(e => e.className + ' ' + e.scrollWidth + '>' + e.clientWidth)`,
        );
        assert.deepEqual(overflow, [], `overflow at ${width}px`);
      },
      width,
      height,
    );
  }
});

test("auto-detect sets a project up in one step and starts nothing", () =>
  withApp(async (app) => {
    await open(app, "Tidepool");
    await app.click(".services .setup .button", "Set it up");
    await app.waitFor("document.querySelectorAll('.service-list li').length === 2");
    const [saved] = await app.calls("save_service_profile");
    assert.equal(saved!.name, "Develop");
    assert.equal(saved!.services[0].background, true);
    assert.deepEqual(saved!.services[0].stop, { executable: "ddev", args: ["stop"] });
    assert.match(await app.text(".facts"), /https:\/\/tidepool\.ddev\.site/);
    assert.equal((await app.calls("launch_service_profile")).length, 0);
  }));

test("saving a reviewed setup keeps its stop command, address and order", () =>
  withApp(async (app) => {
    await open(app, "Tidepool");
    await app.click(".services .setup .button", "Review first");
    await app.waitFor("document.querySelectorAll('.editor-item').length === 2");
    assert.equal((await app.calls("save_service_profile")).length, 0);
    await app.click(".editor .button", "Save");
    await app.waitFor("!document.querySelector('.modal')");
    const [{ services }] = (await app.calls("save_service_profile")) as any;
    const [ddev, vite] = services;
    assert.deepEqual(
      [ddev.background, ddev.url, ddev.port, ddev.readiness],
      [true, "https://tidepool.ddev.site", null, null],
    );
    assert.deepEqual(ddev.stop, { executable: "ddev", args: ["stop"] });
    assert.deepEqual(vite.depends_on, ["ddev"]);
    assert.equal(vite.readiness.port, 5173);
  }));

test("the editor asks before throwing work away", () =>
  withApp(async (app) => {
    await app.click(".profile-picker .button", "Edit");
    await app.type(".editor-form input", "api");
    await app.click(".modal [aria-label=Close]");
    await app.waitFor("document.querySelectorAll('.modal').length === 2");
    // Escape answers the question on top and leaves the editor, and its edit, alone.
    await app.evaluate("window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))");
    await app.waitFor("document.querySelectorAll('.modal').length === 1");
    assert.equal(await app.evaluate("document.querySelector('.editor-form input').value"), "api");

    // Detecting again replaces the list only after saying so.
    await app.click(".editor-body .button", "Auto-detect");
    await app.click(".setup .button", "Use these services");
    await app.click(".modal .button", "Cancel");
    assert.equal(await app.evaluate("document.querySelectorAll('.editor-item').length"), 3);
  }));

test("a service without what it needs is shown and named", () =>
  withApp(async (app) => {
    await app.click(".service-name", "Vite");
    await app.waitFor("document.querySelector('.editor-item.active')?.textContent.includes('Vite')");
    await app.click(".segmented button", "Starts and returns");
    await app.click(".editor-item", "Backend");
    await app.click(".editor .button", "Save");
    await app.waitFor("document.querySelector('.editor .notice.bad')?.textContent.includes('stops it')");
    assert.match(await app.text(".editor-item.active"), /Vite/);
    assert.equal((await app.calls("save_service_profile")).length, 0);
  }));

test("settings are grouped, and leaving container projects up is a choice", () =>
  withApp(async (app) => {
    await app.click("[aria-label='Settings']");
    await app.waitFor("document.querySelectorAll('.pane-link').length === 8");
    await app.click(".pane-link", "Running services");
    await app.click("[aria-label='Stop container projects on close']");
    const [saved] = await app.calls("save_settings");
    assert.equal((saved as any).settings.stop_background_on_exit, true);
  }));

test("menus stay inside the window and dialog fields keep their height", () =>
  withApp(
    async (app) => {
      await app.click("[aria-label='More actions']");
      const outside = await app.evaluate<boolean>(`(() => {
        const r = document.querySelector('.menu').getBoundingClientRect();
        return r.left < 0 || r.top < 0 || r.right > innerWidth || r.bottom > innerHeight; })()`);
      assert.equal(outside, false);
      await app.click(".menu-item", "Project settings");
      await app.click(".pane-link", "Stack");
      const height = await app.evaluate<number>(
        "document.querySelector('[aria-label=\"Stack to add\"]').getBoundingClientRect().height",
      );
      assert.ok(height <= 40, `the stack field is ${height}px tall`);
    },
    920,
    620,
  ));

test("renaming a service keeps what waits for it", () =>
  withApp(async (app) => {
    await open(app, "Tidepool");
    await app.click(".services .setup .button", "Review first");
    await app.waitFor("document.querySelectorAll('.editor-item').length === 2");
    await app.type(".editor-form .field input", "containers");
    await app.click(".editor .button", "Save");
    await app.waitFor("!document.querySelector('.modal')");
    const [{ services }] = (await app.calls("save_service_profile")) as any;
    assert.equal(services[0].id, "containers");
    assert.deepEqual(services[1].depends_on, ["containers"]);
  }));

test("a failed stop is said out loud and the service can be let go", () =>
  withApp(async (app) => {
    await app.click(".hero-actions .primary", "Develop");
    await app.waitFor("document.querySelector('.banner strong')?.textContent.includes('ready')");
    await app.evaluate("window.__fake.stopFails = true");
    await app.click("[aria-label='Stop vite']");
    await app.waitFor("document.querySelector('.toast-bad')?.textContent.includes('stop command failed')");
    await app.waitFor("document.querySelector('.banner strong')?.textContent.includes('stop command')");
    await app.click("[aria-label='Forget vite']");
    await app.waitFor("!document.querySelector(\"[aria-label='Forget vite']\")");
    assert.deepEqual(await app.calls("release_service"), [{ projectId: "orchard", serviceId: "vite" }]);
  }));

test("a command survives being written out and read back", () => {
  for (const args of [["-c", "print('a b')"], ['say "hi"'], [`it's a "test"`], [""]]) {
    assert.deepEqual(splitCommand(joinCommand("run", args)), ["run", ...args]);
  }
});

const press = (app: App, key: string, code: string) =>
  app.evaluate(
    `window.dispatchEvent(new KeyboardEvent('keydown', ${JSON.stringify({ key, code, ctrlKey: true, bubbles: true, cancelable: true })}))`,
  );
const settings = async (app: App, pane: string) => {
  await app.click("[aria-label='Settings']");
  await app.click(".pane-link", pane);
};

test("the page is named beside the search and the title bar carries the tagline", () =>
  withApp(async (app) => {
    assert.equal(await app.text(".topbar .page-title"), "Project browser");
    assert.equal(await app.text(".title-note"), "Your projects orbit");
    assert.doesNotMatch(await app.text(".titlebar"), /Project browser/);
    await app.click("[aria-label='Running']");
    assert.equal(await app.text(".topbar .page-title"), "Running");
  }));

test("a shortcut can be moved to other keys and taken back", () =>
  withApp(async (app) => {
    await settings(app, "Keyboard");
    await app.click("[aria-label='Shortcut for Open in your editor']");
    await press(app, "k", "KeyK");
    await app.waitFor("document.querySelector('.toast')?.textContent.includes('Search projects')");
    assert.equal(await app.text("[aria-label='Shortcut for Open in your editor']"), "Ctrl K");
    assert.equal(await app.text("[aria-label='Shortcut for Search projects and actions']"), "Set");

    await app.click("[aria-label='Library']");
    await app.waitFor("document.querySelector('.hero-actions').textContent.includes('Open IDE (Ctrl K)')");
    await press(app, "i", "KeyI");
    assert.equal((await app.calls("open_project_action")).length, 0);
    await press(app, "k", "KeyK");
    assert.equal((await app.calls("open_project_action")).length, 1);

    await settings(app, "Keyboard");
    await app.click("button", "Restore all defaults");
    assert.equal(await app.text("[aria-label='Shortcut for Open in your editor']"), "Ctrl I");
  }));

const shareBoxes = (app: App) =>
  app.evaluate<string[]>(
    "[...document.querySelectorAll('.share-row input:checked')].map(box => box.getAttribute('aria-label'))",
  );

test("nothing is shared with agents until the person picks it", () =>
  withApp(async (app) => {
    await app.click("[aria-label='More actions']");
    await app.click(".menu-item", "Coding agent access");
    await app.waitFor("document.querySelector('.share-row.focused')?.textContent.includes('Orchard')");
    assert.match(await app.text(".agents-body"), /Nothing is shared yet/);
    assert.deepEqual(await shareBoxes(app), []);

    await app.click("[aria-label='Share Orchard']");
    await app.waitFor("document.querySelector('.agents-body').textContent.includes('1 of 6 shared')");
    assert.deepEqual(await app.calls("set_agent_projects"), [{ ids: ["orchard"], shared: true }]);
    assert.equal(
      await app.evaluate(
        "document.querySelector(\"[aria-label='Share every project in Studio']\").indeterminate",
      ),
      true,
    );

    await app.click("[aria-label='Share every project in Studio']");
    assert.deepEqual((await app.calls("set_agent_projects")).at(-1), {
      ids: ["orchard", "tidepool", "lantern"],
      shared: true,
    });
    await app.click("button", "Stop sharing all");
    await app.waitFor("document.querySelector('.agents-body').textContent.includes('Nothing is shared')");
    assert.deepEqual(await shareBoxes(app), []);

    // Bulk buttons act only on what the filter shows.
    await app.type(".share-filter", "rust");
    await app.click("button", "Share these");
    assert.deepEqual((await app.calls("set_agent_projects")).at(-1), { ids: ["fieldnote"], shared: true });
  }));

test("a change to sharing that cannot be saved is not shown as made", () =>
  withApp(async (app) => {
    await app.click("[aria-label='Agents']");
    await app.evaluate("window.__fake.failWith.set_agent_projects = 'the library is locked'");
    await app.click("[aria-label='Share Orchard']");
    await app.waitFor("document.querySelector('.toast-bad')?.textContent.includes('locked')");
    assert.deepEqual(await shareBoxes(app), []);
  }));

test("what agents may read is controlled in one place, with output off to begin with", () =>
  withApp(async (app) => {
    await app.click("[aria-label='Agents']");
    const checked = (label: string) =>
      app.evaluate<string>(`document.querySelector("[aria-label='${label}']").getAttribute('aria-checked')`);
    await app.waitFor("!!document.querySelector('.agent-access [role=switch]')");
    assert.equal(await checked("Service output"), "false");
    assert.equal(await checked("Running services"), "true");

    await app.click("[aria-label='Service output']");
    await app.click("[aria-label='Let coding agents ask about your projects']");
    const saved = (await app.calls("save_agent_access")).at(-1) as any;
    assert.deepEqual(saved.access, {
      enabled: false,
      status: true,
      checks: true,
      cleanup: true,
      logs: true,
    });
    assert.match(await app.text(".agents-body"), /Access is off/);
  }));

test("a slow save is not undone by the page looking again", () =>
  withApp(async (app) => {
    await app.click("[aria-label='Agents']");
    await app.waitFor("!!document.querySelector('.agent-access [role=switch]')");
    // Longer than the page waits between looks.
    await app.evaluate("window.__fake.slow.save_agent_access = 3500");
    await app.click("[aria-label='Service output']");
    await new Promise((done) => setTimeout(done, 3200));
    const output = "document.querySelector(\"[aria-label='Service output']\").getAttribute('aria-checked')";
    assert.equal(await app.evaluate(output), "true");

    // A second switch is saved after the first, carrying it along.
    await app.click("[aria-label='Running services']");
    await app.waitFor("window.__fake.calls.filter(c => c[0] === 'save_agent_access').length === 2");
    const saved = (await app.calls("save_agent_access")).at(-1) as any;
    assert.equal(saved.access.logs, true);
    assert.equal(saved.access.status, false);
  }));

test("a workspace box says what it acts on while the list is filtered", () =>
  withApp(async (app) => {
    await app.click("[aria-label='Agents']");
    await app.click("[aria-label='Share every project in Studio']");
    await app.type(".share-filter", "orchard");
    await app.click("[aria-label='Share the matching projects in Studio']");
    await app.waitFor("document.querySelector('.share-head small').textContent === '2 of 3 shared'");
    assert.deepEqual((await app.calls("set_agent_projects")).at(-1), { ids: ["orchard"], shared: false });
  }));

test("an agent is connected once, or narrowed to one project", () =>
  withApp(async (app) => {
    await app.click("[aria-label='Agents']");
    await app.click(".tab", "Connect");
    await app.waitFor(
      "document.querySelector('.snippet')?.textContent.startsWith('claude mcp add --scope user kazorbit -- /usr/bin/kazorbit-mcp --catalog ')",
    );
    assert.doesNotMatch(await app.text(".snippet"), /--project-id/);
    // Only shared projects can be picked.
    assert.match(await app.text(".share-first"), /Nothing is shared yet/);
    await app.click(".share-first button", "Choose projects");
    await app.click("[aria-label='Share Orchard']");
    await app.click(".tab", "Connect");
    await app.evaluate(
      `(() => { const box = document.querySelector("[aria-label='What this connection covers']");
         box.value = 'orchard'; box.dispatchEvent(new Event('change', { bubbles: true })); })()`,
    );
    await app.waitFor(
      "document.querySelector('.snippet')?.textContent.includes('claude mcp add kazorbit-orchard -- ')",
    );
    assert.match(await app.text(".snippet"), /--project-id orchard$/);
    await app.click(".segmented button", "VS Code");
    const config = JSON.parse(await app.text(".snippet"));
    assert.equal(config.servers["kazorbit-orchard"].args.at(-1), "orchard");
  }));

test("requests from agents are listed and can be cleared", () =>
  withApp(async (app) => {
    await app.click("[aria-label='Agents']");
    await app.click(".tab", "Activity");
    await app.waitFor("document.querySelectorAll('.calls tbody tr').length === 3");
    const first = await app.text(".calls tbody tr");
    assert.match(first, /claude-code.*Service output.*Orchard.*Refused.*2m ago/);
    await app.click("button", "Clear");
    await app.waitFor("document.querySelector('.agents-body').textContent.includes('No agent has asked')");
    assert.equal((await app.calls("clear_agent_activity")).length, 1);
  }));

test("tabs can be hidden and stopping a whole project can ask first", () =>
  withApp(async (app) => {
    await settings(app, "General");
    await app.click("[aria-label='Release']");
    await settings(app, "Running services");
    await app.click("[aria-label='Ask before stopping a whole project']");

    await app.click("[aria-label='Library']");
    assert.doesNotMatch(await app.text(".tabs"), /Release/);
    await app.click(".hero-actions .primary", "Develop");
    await app.click(".controls .button", "Stop all");
    await app.click(".modal .button", "Cancel");
    assert.equal((await app.calls("stop_service_profile")).length, 0);
    await app.click(".controls .button", "Stop all");
    await app.click(".modal .button", "Stop");
    assert.equal((await app.calls("stop_service_profile")).length, 1);
  }));

test("running projects are listed beside the chosen one's services and output", () =>
  withApp(async (app) => {
    await app.click(".hero-actions .primary", "Develop");
    await app.waitFor("document.querySelectorAll('.url').length === 2");
    await open(app, "Tidepool");
    await app.click(".services .setup .button", "Set it up");
    await app.click(".hero-actions .primary", "Develop");
    await app.click("[aria-label='Running']");
    await app.waitFor("document.querySelectorAll('.run-item').length === 2");
    await app.click(".run-item", "Orchard");
    await app.click(".run-service-name", "Vite");
    assert.match(await app.text(".run-output .log"), /vite listening on 5173/);
    await app.type("[aria-label='Filter output']", "nothing like this");
    assert.match(await app.text(".run-output .log"), /No line contains that/);

    // The page never scrolls; the list, the services and the output do.
    assert.equal(
      await app.evaluate(
        "(({scrollHeight, clientHeight}) => scrollHeight <= clientHeight + 1)(document.querySelector('.running'))",
      ),
      true,
    );

    await app.click(".run-total .button", "Stop all");
    await app.click(".modal .button", "Cancel");
    assert.equal((await app.calls("stop_service_profile")).length, 0);
    await app.click(".run-total .button", "Stop all");
    await app.click(".modal .button", "Stop everything");
    await app.waitFor("document.querySelector('.empty h2')?.textContent === 'Nothing is running'");
    assert.equal((await app.calls("stop_service_profile")).length, 2);
  }));

test("a project can be dragged from one workspace to another", () =>
  withApp(async (app) => {
    const group = (name: string) =>
      `[...document.querySelectorAll('.tree section')].find(s => s.querySelector('.group-toggle')?.textContent.includes(${JSON.stringify(name)}))`;
    const row = (workspace: string, name: string) =>
      `[...${group(workspace)}?.querySelectorAll('.tree-item') ?? []].find(e => e.textContent.includes(${JSON.stringify(name)}))`;
    const header = (name: string) => `${group(name)}.querySelector('.group-toggle')`;
    const open = () => app.text(".project-head h1");
    const before = await open();

    await app.drag(row("Studio", "Lantern"), header("Personal"), { drop: false });
    assert.match(await app.text(".drag-ghost"), /Lantern.*Move to Personal/);
    await app.drag(row("Studio", "Lantern"), header("Personal"));
    await app.waitFor(`!!(${row("Personal", "Lantern")}) && !(${row("Studio", "Lantern")})`);
    assert.equal(await open(), before, "letting go does not also open the project");

    await app.drag(row("Studio", "Tidepool"), header("Personal"), { ctrl: true });
    await app.waitFor(`!!(${row("Personal", "Tidepool")}) && !!(${row("Studio", "Tidepool")})`);

    // Unsorted appears as somewhere to drop, even while it is empty.
    await app.drag(row("Personal", "Relay"), header("Unsorted"));
    await app.waitFor(`!!(${row("Unsorted", "Relay")}) && !(${row("Personal", "Relay")})`);

    await app.drag(row("Studio", "Orchard"), "document.querySelector('.drop-new')");
    await app.type("[role=dialog] input", "Clients");
    await app.click("[role=dialog] .button", "Create");
    await app.waitFor(`!!(${row("Clients", "Orchard")}) && !(${row("Studio", "Orchard")})`);

    // A click that does not travel still opens the project.
    await app.evaluate(`(${row("Personal", "FieldNote")}).click()`);
    await app.waitFor("document.querySelector('.project-head h1').textContent.includes('FieldNote')");
  }));

const dialog = "document.querySelector('[role=dialog]')";

/** The section each toolkit tab is under. */
const SECTION: Record<string, string> = {
  Today: "Overview",
  History: "Overview",
  "Clean up": "Maintain",
  Dependencies: "Maintain",
  Git: "Maintain",
  Archive: "Maintain",
  "Health check": "Diagnose",
  "Ports and services": "Diagnose",
  Environment: "Diagnose",
  Security: "Diagnose",
  "New project": "Create",
  "My templates": "Create",
  Scripts: "Create",
  "Release readiness": "Publish",
  Documentation: "Publish",
  "Export project": "Publish",
  Routines: "Automate",
};
/** Moves within the toolkit to a tab, by way of its section. */
const go = async (app: App, tool: string) => {
  await app.click(".tool-nav button", SECTION[tool]);
  await app.click(".tool-tabs .tab", tool);
};
const toolkit = async (app: App, tool?: string) => {
  await app.click("[aria-label='Toolkit']");
  if (tool) await go(app, tool);
};
const checkedAll =
  "document.querySelector('.tool-body .section-title [role=status]')?.textContent.includes('checked')";
const body = (app: App) => app.text(".tool-body");
const says = (app: App, words: string) =>
  app.waitFor(`document.querySelector('.tool-body').textContent.includes(${JSON.stringify(words)})`);

test("the toolkit overview lists what needs attention, the most urgent first, with a fix", () =>
  withApp(async (app) => {
    await toolkit(app);
    await app.waitFor(checkedAll);
    assert.deepEqual(
      await app.evaluate(
        "[...document.querySelectorAll('.attention-project strong')].map(e => e.textContent)",
      ),
      ["Lantern", "Tidepool"],
    );
    await app.click(".findings .button", "Push");
    await app.waitFor(`${dialog}?.textContent.includes('git push')`);
    await app.click("[role=dialog] .button", "Push");
    await app.waitFor("document.querySelector('.operation.done')?.textContent.includes('push')");
    assert.deepEqual(await app.calls("start_task"), [{ projectId: "lantern", kind: "push" }]);

    await go(app, "History");
    await says(app, "push · lantern");
  }));

test("a taken port is one click from seeing what holds it", () =>
  withApp(async (app) => {
    await app.evaluate(
      "window.__fake.failWith.launch_service_profile = 'port 5173 is already in use; no unrelated process was stopped'",
    );
    await app.click(".hero-actions .primary", "Develop");
    await app.click(".toast .button", "See ports");
    await says(app, "node vite");
  }));

test("a project in two workspaces shows both, and leaving one keeps the other", () =>
  withApp(async (app) => {
    await app.click("[aria-label='More actions']");
    await app.click(".menu-item", "Project settings");
    await app.click("[role=dialog] .checks label", "Personal");
    assert.deepEqual(await app.calls("add_project_to_collection"), [
      { collectionId: "personal", projectId: "orchard" },
    ]);
    assert.deepEqual(await app.calls("remove_project_from_collection"), []);
  }));

test("every toolkit tool renders without overflowing", async () => {
  for (const [width, height] of [
    [920, 620],
    [1280, 820],
  ]) {
    await withApp(
      async (app) => {
        await toolkit(app);
        for (const tool of [
          "Today",
          "History",
          "Clean up",
          "Dependencies",
          "Git",
          "Archive",
          "Health check",
          "Ports and services",
          "Environment",
          "Security",
          "New project",
          "My templates",
          "Scripts",
          "Release readiness",
          "Documentation",
          "Export project",
          "Routines",
        ]) {
          await go(app, tool);
          await new Promise((done) => setTimeout(done, 150));
          assert.ok((await body(app)).length > 40, `${tool} is empty`);
          const overflow = await app.evaluate<string[]>(
            `[document.documentElement, ...document.querySelectorAll('.toolkit, .toolkit > *, .tool-rows')]
               .filter(e => e.scrollWidth > e.clientWidth + 1).map(e => e.className + ' ' + e.scrollWidth + '>' + e.clientWidth)`,
          );
          assert.deepEqual(overflow, [], `${tool} overflows at ${width}px`);
        }
        assert.deepEqual(app.errors, []);
      },
      width,
      height,
    );
  }
});

test("cleaning across projects asks once and cleans only what is ticked", () =>
  withApp(async (app) => {
    await toolkit(app, "Clean up");
    await says(app, "FieldNote");
    await app.waitFor("/Quarantine \\d/.test(document.querySelector('.tool-bar .primary').textContent)");
    await app.click("[aria-label='Include Orchard']");
    await app.click(".tool-bar .primary", "Quarantine");
    await app.waitFor(`${dialog}?.textContent.includes('FieldNote: target')`);
    assert.doesNotMatch(await app.text("[role=dialog]"), /Orchard/);
    await app.click("[role=dialog] .button", "Quarantine");
    await app.waitFor("document.querySelector('.tool-side').textContent.includes('Clean up') || true");
    await app.waitFor("window.__fake.cleaned.length === 1");
    assert.equal((await app.calls("execute_cleanup")).length, 1);
  }));

test("an audit shows what it found and writes a brief for a coding agent", () =>
  withApp(async (app) => {
    await toolkit(app, "Dependencies");
    await says(app, "Tidepool");
    await app.click(".tool-bar .primary", "Audit all");
    await app.waitFor(`${dialog}?.textContent.includes('registry')`);
    assert.deepEqual(await app.calls("start_task"), [], "nothing is sent before the answer");
    await app.click("[role=dialog] .button", "Check");
    await says(app, "1 package with advisories");
    await app.click(".row-actions .button", "Copy for agent");
    await app.waitFor(`${dialog}?.textContent.includes('lodash')`);
  }));

test("a project nothing can audit is said to be unchecked, not clean", () =>
  withApp(async (app) => {
    await toolkit(app, "Dependencies");
    await says(app, "Lantern");
    await app.click(".tool-bar .primary", "Audit all");
    await app.click("[role=dialog] .button", "Check");
    await app.waitFor("!document.querySelector('.tool-side progress')");
    await go(app, "History");
    await says(app, "Lantern: vulnerabilities not checked");
  }));

test("a click beside the scanning dialog does not stop the scan", () =>
  withApp(async (app) => {
    await app.click("[aria-label='Add project or workspace']");
    await app.click("[role=menuitem]", "Scan a folder for projects");
    await app.waitFor(`${dialog}?.textContent.includes('Looking for projects')`);
    await app.evaluate(
      "document.querySelector('.backdrop').dispatchEvent(new MouseEvent('mousedown', { bubbles: true }))",
    );
    assert.deepEqual(await app.calls("cancel_scan"), []);
  }));

test("a running operation can be stopped", () =>
  withApp(async (app) => {
    await toolkit(app, "Git");
    await app.evaluate("window.__fake.holdTasks = true");
    await app.click(".row-actions .button", "Fetch");
    await app.click(".operation [title='Stop']");
    await app.waitFor("document.querySelector('.operation.done')?.textContent.includes('Stopped')");
  }));

test("a port can be freed after being asked, and another user's cannot", () =>
  withApp(async (app) => {
    await toolkit(app, "Ports and services");
    await says(app, "python3 -m http.server");
    assert.match(await body(app), /open to your network/);
    assert.doesNotMatch(await body(app), /5432/);
    await app.click(".tool-bar input");
    await says(app, "5432");
    assert.equal(
      await app.evaluate(
        "[...document.querySelectorAll('.ports .tool-row')].find(r => r.textContent.includes('5432')).querySelector('.button').disabled",
      ),
      true,
    );
    await app.click(".ports .tool-row:nth-child(3) .button", "Stop");
    await app.waitFor(`${dialog}?.textContent.includes('Stop what is on port')`);
    await app.click("[role=dialog] .button", "Stop process");
    await app.waitFor("window.__fake.freed.length === 1");
  }));

test("environment names are repaired and missing release files added, only when asked", () =>
  withApp(async (app) => {
    await toolkit(app, "Environment");
    await says(app, "Missing: APP_KEY");
    await app.click(".sub-list .button", "Add missing");
    await app.click("[role=dialog] .button", "Change file");
    await says(app, "Matches its example");

    await go(app, "Release readiness");
    await says(app, "1 item to go");
    await app.click(".row-actions .button", "Add README.md");
    await app.click("[role=dialog] .button", "Cancel");
    assert.deepEqual(await app.calls("add_starting_file"), []);
    await app.click(".row-actions .button", "Add README.md");
    await app.click("[role=dialog] .button", "Add file");
    await app.waitFor("window.__fake.added === true");
  }));

test("a new project is made only after its command is shown, and templates can be kept", () =>
  withApp(async (app) => {
    await toolkit(app, "New project");
    await app.type(".fields input", "new-app");
    await app.type(".with-button input", "~/code");
    await app.click(".tool-body .button.primary", "Create project");
    await app.waitFor(`${dialog}?.textContent.includes('npm create vite@latest new-app')`);
    await app.click("[role=dialog] .button", "Create project");
    await says(app, "Open Orchard");
    assert.deepEqual(await app.calls("start_create"), [
      { generator: "react", parent: "~/code", name: "new-app" },
    ]);

    await go(app, "My templates");
    await app.evaluate(`(() => { const e = document.querySelector('.tool-bar select');
      e.value = 'orchard'; e.dispatchEvent(new Event('change', { bubbles: true })); })()`);
    await app.click(".tool-bar .button", "Save as template");
    await app.click("[role=dialog] .button", "Save template");
    await says(app, "42 files");
  }));

test("a routine runs its checks over every project and says what it found", () =>
  withApp(async (app) => {
    await toolkit(app, "Routines");
    await app.click(".row-actions .button", "Run now");
    await app.waitFor("!document.querySelector('.tool-side progress')");
    await go(app, "History");
    await says(app, "Relay: 1 problem");
  }));

test("a failed service can be handed to a coding agent", () =>
  withApp(async (app) => {
    await app.click(".hero-actions .primary", "Develop");
    await app.waitFor("document.querySelector('.banner strong')?.textContent.includes('ready')");
    await app.evaluate("window.__fake.stopFails = true");
    await app.click("[aria-label='Stop vite']");
    await app.click(".status-list .button", "Copy for agent");
    await app.waitFor(`${dialog}?.textContent.includes('Service: vite')`);
    assert.deepEqual(await app.calls("failure_report"), [
      { projectId: "orchard", serviceId: "vite", kind: "profile" },
    ]);
  }));

test("a handover report is shown, and a setup file is replaced only when asked", () =>
  withApp(async (app) => {
    await app.click("[aria-label='More actions']");
    await app.click(".menu-item", "Handover report");
    await app.waitFor(`${dialog}?.textContent.includes('How to run it')`);
    await app.click("[role=dialog] .button", "Close");

    const share = async () => {
      await app.click("[aria-label='Profile options']");
      await app.click(".menu-item", "Save setup file");
    };
    await share();
    await app.waitFor("document.querySelector('.toast')?.textContent.includes('Saved kazorbit.json')");
    await share();
    await app.waitFor(`${dialog}?.textContent.includes('Replace kazorbit.json?')`);
    await app.click("[role=dialog] .button", "Cancel");
    assert.deepEqual(
      (await app.calls("export_setup_file")).map((c) => c.replace),
      [false, false],
    );
  }));

test("a project can be pointed at the folder it moved to", () =>
  withApp(async (app) => {
    await app.click("[aria-label='More actions']");
    await app.click(".menu-item", "Project settings");
    await app.type("#project-folder", "~/work/orchard");
    await app.click("[role=dialog] .button", "Change");
    await app.waitFor("document.querySelector('.facts').textContent.includes('work/orchard')");
    assert.deepEqual(await app.calls("move_project"), [{ id: "orchard", path: "~/work/orchard" }]);
  }));

test("a picked folder is sent as it is, whoever's home it is in", () =>
  withApp(async (app) => {
    await reload(app, "handlers['plugin:dialog|open'] = () => '/home/shared/orchard'");
    await app.click("[aria-label='More actions']");
    await app.click(".menu-item", "Project settings");
    await app.click("[role=dialog] .button", "Browse");
    await app.waitFor("document.querySelector('#project-folder').value.includes('shared')");
    await app.click("[role=dialog] .button", "Change");
    await app.waitFor("window.__fake.calls.some(([name]) => name === 'move_project')");
    assert.deepEqual(await app.calls("move_project"), [{ id: "orchard", path: "/home/shared/orchard" }]);
  }));

test("checking again shows how far it has got", () =>
  withApp(async (app) => {
    await toolkit(app, "Health check");
    await app.waitFor("!document.querySelector('.reading')");
    await app.evaluate("window.__fake.slow.project_doctor = 3000");
    await app.click(".tool-bar .primary", "Check all again");
    await app.waitFor("!!document.querySelector('.reading')");
    assert.match(await app.text(".reading"), /0 of 6/);
  }));

test("fetching everything reads each project again once", () =>
  withApp(async (app) => {
    await toolkit(app, "Git");
    await app.waitFor("!document.querySelector('.reading') && !!document.querySelector('.tool-row')");
    const before = (await app.calls("git_overview")).length;
    await app.click(".tool-bar .primary", "Fetch all");
    await app.waitFor("!!document.querySelector('.outcome .text-button')");
    await new Promise((done) => setTimeout(done, 300));
    const fetched = (await app.calls("start_task")).length;
    assert.ok(fetched > 0);
    assert.equal((await app.calls("git_overview")).length - before, fetched);
  }));

test("an older answer about a repository does not undo a newer one", () =>
  withApp(async (app) => {
    // Coming back to the page reads Lantern slowly, and a push finishes before the answer arrives.
    await reload(
      app,
      `const read = handlers.git_overview; let count = 0;
       handlers.git_overview = async (args) => {
         const state = read(args);
         if (args.projectId !== 'lantern') return state;
         const now = ++count;
         if (now === 2) await new Promise((done) => setTimeout(done, 3000));
         return { ...state, changed: 0, ahead: now > 2 ? 0 : 7 };
       };`,
    );
    const reads =
      "window.__fake.calls.filter(([n, a]) => n === 'git_overview' && a.projectId === 'lantern').length";
    await toolkit(app, "Git");
    await says(app, "7 to push");
    await go(app, "Archive");
    await go(app, "Git");
    await app.waitFor(`${reads} === 2`);
    await app.click(".row-actions .button", "Push");
    await app.click("[role=dialog] .button", "Push");
    await app.waitFor(`${reads} === 3`);
    await new Promise((done) => setTimeout(done, 3000));
    assert.doesNotMatch(await body(app), /7 to push/);
  }));

test("a script can be stopped as soon as it has started", () =>
  withApp(async (app) => {
    await reload(
      app,
      `const start = handlers.run_script; const list = handlers.list_runs; let made = [];
       handlers.run_script = (args) => { const run = start(args); made = [run]; return run; };
       handlers.list_runs = () => [...list(), ...made];`,
    );
    await toolkit(app, "Scripts");
    await app.click(".sub-list .button", "Run");
    await new Promise((done) => setTimeout(done, 200));
    assert.match(await app.text(".sub-list"), /Stop/);
  }));

test("a project that was just made is the one shown", () =>
  withApp(async (app) => {
    await reload(
      app,
      `handlers.keep_template({ name: 'Starter' });
       const made = { ...handlers.use_template(), id: 'fresh', name: 'Fresh', root: '/home/ada/fresh' };
       const list = handlers.list_projects; let there = false;
       handlers.use_template = () => { there = true; return made; };
       handlers.refresh_project = ({ id }) => id === 'fresh' ? made : list({}).find((p) => p.id === id);
       handlers.list_projects = async (args) => {
         await new Promise((done) => setTimeout(done, 100));
         return there ? [...list(args), made] : list(args);
       };`,
    );
    await open(app, "Lantern");
    await toolkit(app, "My templates");
    await app.click(".tool-rows .button", "Use");
    await app.type("input[placeholder='my-app']", "fresh");
    await app.type("input[placeholder='Choose a folder']", "/home/ada");
    await app.click(".result .button", "Create project");
    await new Promise((done) => setTimeout(done, 600));
    assert.equal(await app.text(".project-head h1"), "Fresh");
  }));

test("the project on screen stays there when it is archived", () =>
  withApp(async (app) => {
    await app.click("[aria-label='More actions']");
    await app.click(".menu-item", "Project settings");
    await app.click("[role=dialog] [role=radio]", "Archived");
    await app.waitFor("window.__fake.calls.some(([name]) => name === 'set_lifecycle')");
    await new Promise((done) => setTimeout(done, 300));
    assert.equal(await app.text(".project-head h1"), "Orchard");
  }));

test("a project is brought back once, however often it is clicked", () =>
  withApp(async (app) => {
    await reload(
      app,
      `handlers.set_lifecycle({ id: 'orchard', lifecycle: 'archived' });
       fake.quarantine = [{ id: 'q', relative_path: 'node_modules', bytes: 1, created_at: 1, partial: false }];
       fake.slow.restore_quarantined = 1000;`,
    );
    await toolkit(app, "Archive");
    await app.click(".row-actions .button", "Bring back");
    await app.click("[role=dialog] .button", "Bring back");
    await app.click(".row-actions .button", "Bring back");
    await app.waitFor("document.querySelector('.toast')?.textContent.includes('active again')");
    assert.equal(await app.evaluate("!!document.querySelector('[role=dialog]')"), false);
    assert.equal((await app.calls("restore_quarantined")).length, 1);
  }));

test("tags written twice are saved once", () =>
  withApp(async (app) => {
    await app.click("[aria-label='More actions']");
    await app.click(".menu-item", "Project settings");
    const field = "[role=dialog] input[placeholder='client, monorepo']";
    await app.type(field, "web, web");
    const leave = `document.querySelector(${JSON.stringify(field)}).dispatchEvent(new FocusEvent('focusout', { bubbles: true }))`;
    await app.evaluate(leave);
    await app.waitFor("window.__fake.calls.some(([name]) => name === 'update_metadata')");
    await new Promise((done) => setTimeout(done, 300));
    await app.evaluate(leave);
    await new Promise((done) => setTimeout(done, 200));
    assert.equal((await app.calls("update_metadata")).length, 1);
  }));

test("the keyboard moves through choices, and a closed menu gives focus back", () =>
  withApp(async (app) => {
    const press = (key: string) =>
      app.evaluate(
        `document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: '${key}', bubbles: true, cancelable: true }))`,
      );
    await app.evaluate(
      `(() => {
        const item = document.querySelectorAll('.tree-item')[2];
        item.focus();
        item.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, clientX: 200, clientY: 200 }));
      })()`,
    );
    await app.waitFor("document.activeElement.getAttribute('role') === 'menuitem'");
    await press("Escape");
    await app.waitFor("!document.querySelector('[role=menu]')");
    assert.equal(await app.evaluate("document.activeElement.classList.contains('tree-item')"), true);

    await app.click("[aria-label='More actions']");
    await app.click(".menu-item", "Project settings");
    await app.evaluate("document.querySelector('[role=dialog] [role=radio][aria-checked=true]').focus()");
    await press("ArrowRight");
    await app.waitFor("window.__fake.calls.some(([name]) => name === 'set_lifecycle')");
    assert.deepEqual(await app.calls("set_lifecycle"), [{ id: "orchard", lifecycle: "paused" }]);
  }));

test("a folder dialog that will not open says so", () =>
  withApp(async (app) => {
    await app.evaluate("window.__fake.failWith['plugin:dialog|open'] = 'no file chooser is installed'");
    await app.click("[aria-label='More actions']");
    await app.click(".menu-item", "Project settings");
    await app.click("[role=dialog] .button", "Browse");
    await app.waitFor("document.querySelector('.toast-bad')?.textContent.includes('No file chooser')");
    assert.equal(app.errors.splice(0).length, 1);
  }));

test("a finding can be dismissed from the project and from the list, and brought back", () =>
  withApp(async (app) => {
    await open(app, "Lantern");
    await app.click(".tab", "Needs attention");
    await app.waitFor("document.querySelector('.tabpanel').textContent.includes('3 commits not pushed')");
    assert.equal(await app.text(".tab-count"), "1");
    assert.doesNotMatch(await app.text(".tabpanel"), /5173/, "another project's finding stays out");

    await app.click("[aria-label='Dismiss: 3 commits not pushed']");
    await app.waitFor("document.querySelector('.tabpanel').textContent.includes('not dismissed')");
    assert.equal(await app.text(".tab-count"), "");

    // The list across projects agrees, and keeps it dismissed.
    await toolkit(app);
    await app.waitFor(checkedAll);
    assert.doesNotMatch(await app.text(".attention-list"), /commits not pushed/);
    await app.click(".text-button", "Show 1 dismissed");
    await app.click(".findings .dismissed .text-button", "Restore");
    await app.waitFor("!document.querySelector('.findings .dismissed')");
    assert.match(await app.text(".attention-list"), /3 commits not pushed/);

    await app.click("[aria-label='Dismiss: Port 5173 is also used by Orchard']");
    await app.waitFor("!document.querySelector('.attention-list').textContent.includes('5173')");
  }));

test("a dismissed finding is shown again if it goes away and comes back", () =>
  withApp(async (app) => {
    const recheck = async () => {
      await app.click(".tabpanel .button", "Check again");
      await app.waitFor("!document.querySelector('.tabpanel .button').disabled");
    };
    const panel = () => app.text(".tabpanel");
    await open(app, "Lantern");
    await app.click(".tab", "Needs attention");
    await app.click("[aria-label='Dismiss: 3 commits not pushed']");
    await recheck();
    assert.doesNotMatch(await panel(), /commits not pushed/, "checking again does not undo it");

    await app.evaluate("window.__fake.pushed = true");
    await recheck();
    await app.evaluate("window.__fake.pushed = false");
    await recheck();
    assert.match(await panel(), /3 commits not pushed/);
    assert.equal(await app.text(".tab-count"), "1");
  }));

test("search results are on the screen, and offer actions on a project", () =>
  withApp(async (app) => {
    await app.type(".search input", "orchard");
    await app.waitFor("document.querySelectorAll('.search-results .menu-item').length > 1");
    const inside = await app.evaluate(
      "(() => { const r = document.querySelector('.search-results').getBoundingClientRect(); return r.top > 0 && r.bottom <= innerHeight && r.left >= 0 && r.right <= innerWidth; })()",
    );
    assert.equal(inside, true);
    await app.click(".search-results .menu-item", "Start Orchard");
    await app.waitFor("window.__fake.calls.some(c => c[0] === 'launch_service_profile')");
  }));

test("a right click on a project offers what can be done with it", () =>
  withApp(async (app) => {
    await app.evaluate(
      "[...document.querySelectorAll('.tree-item')].find(e => e.textContent.includes('Tidepool')).dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, clientX: 200, clientY: 200 }))",
    );
    await app.click("[role=menu] .menu-item", "Open in editor");
    assert.equal((await app.calls("open_project_action")).at(-1)!.action, "editor");
  }));

test("a cleanup the app refused is said to have failed", () =>
  withApp(async (app) => {
    await app.evaluate("window.__fake.cleanupBlocked = true");
    await toolkit(app, "Clean up");
    await app.waitFor("/Quarantine \\d/.test(document.querySelector('.tool-bar .primary').textContent)");
    await app.click(".tool-bar .primary", "Quarantine");
    await app.click("[role=dialog] .button", "Quarantine");
    await app.waitFor("document.querySelector('.toast-bad')?.textContent.includes('failed')");
    await toolkit(app, "History");
    await says(app, "Cleanup blocked while an active service is running.");
  }));

test("a project that cannot be read is not reported as healthy", () =>
  withApp(async (app) => {
    await app.evaluate("window.__fake.failWith.project_doctor = 'that folder could not be read'");
    await toolkit(app, "Health check");
    await says(app, "could not be read, so");
    assert.doesNotMatch(await body(app), /Every project passes/);
  }));

test("escape closes a menu without the dialog, and settings are kept on the way out", () =>
  withApp(async (app) => {
    await app.click("[aria-label='More actions']");
    await app.click(".menu-item", "Project settings");
    await app.type("[role=dialog] .field input", "Orchard Store");
    await app.evaluate(
      "window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))",
    );
    await app.waitFor("!document.querySelector('[role=dialog]')");
    assert.equal((await app.calls("update_metadata")).at(-1)!.name, "Orchard Store");
  }));

const WINDOWS = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Edg/140.0";
const MAC = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15";

async function onSystem(userAgent: string, run: (app: App) => Promise<void>) {
  const app = await openApp(1280, 820, userAgent);
  try {
    await run(app);
    assert.deepEqual(app.errors, [], "the page threw");
  } finally {
    await app.close();
  }
}

test("Windows is not offered backups or disk cleanup", () =>
  onSystem(WINDOWS, async (app) => {
    assert.doesNotMatch(await app.text(".tabs"), /Storage/);
    await app.click("[aria-label='Toolkit']");
    assert.doesNotMatch(await app.text(".toolkit"), /Clean up/);
    await go(app, "Dependencies");
    assert.doesNotMatch(await app.text(".toolkit"), /Clean up|Quarantine/);
    assert.match(await app.text(".toolkit"), /Install what is missing/);
    await go(app, "Routines");
    await app.click("[aria-expanded='false']");
    assert.doesNotMatch(await app.text(".toolkit"), /Measure disk use/);
    await settings(app, "General");
    assert.match(await app.text("main"), /not available on Windows yet/);
  }));

test("a Mac keeps its own window buttons and names the Command key", () =>
  onSystem(MAC, async (app) => {
    assert.equal(await app.evaluate("document.querySelectorAll('.window-controls').length"), 0);
    await settings(app, "Keyboard");
    assert.equal(await app.text("[aria-label='Shortcut for Open in your editor']"), "⌘ I");
  }));

/** Starts the window again with the fake backend changed by `patch`. */
const reload = async (app: App, patch: string, ready = ".project-head h1") => {
  await app.evaluate(`sessionStorage.setItem('fake-patch', ${JSON.stringify(patch)}); window.old = true`);
  await app.evaluate("setTimeout(() => location.reload())");
  await app.waitFor(`!window.old && !!document.querySelector(${JSON.stringify(ready)})`);
};

test("stopping a routine also stops what it would have done next", () =>
  withApp(async (app) => {
    await toolkit(app, "Routines");
    await app.evaluate("window.__fake.slow.project_doctor = 400");
    await app.click(".row-actions .button", "Run now");
    await app.click(".tool-side button", "Stop");
    await app.waitFor("!document.querySelector('.tool-side progress')");
    assert.deepEqual(await app.calls("start_task"), []);
  }));

test("a daily routine deleted while another runs stays deleted", () =>
  withApp(async (app) => {
    await app.evaluate(`localStorage.setItem('kazorbit-routines', JSON.stringify([
      { id: 'a', name: 'First', steps: ['health'], daily: true, lastRun: 0 },
      { id: 'b', name: 'Second', steps: ['health'], daily: true, lastRun: 0 },
    ]))`);
    await reload(app, "fake.slow.project_doctor = 300");
    await toolkit(app, "Routines");
    await app.click("[aria-label='Delete routine Second']");
    await app.click("[role=dialog] .button", "Delete routine");
    await app.waitFor("!document.querySelector('.tool-side progress')");
    assert.deepEqual(
      await app.evaluate("JSON.parse(localStorage.getItem('kazorbit-routines')).map(r => r.name)"),
      ["First"],
    );
  }));

test("projects that share a name are told apart in search", () =>
  withApp(async (app) => {
    await reload(
      app,
      `const list = handlers.list_projects;
       handlers.list_projects = () => list().map((p) => (p.id === 'toolshed' ? { ...p, name: 'Relay' } : p));`,
    );
    await app.type(".search input", "start relay");
    await app.waitFor("document.querySelectorAll('.search-results .menu-item small').length === 2");
    const notes = await app.evaluate<string[]>(
      "[...document.querySelectorAll('.search-results small')].map((e) => e.textContent)",
    );
    assert.deepEqual(notes.map((note) => note.split("/").at(-1)).sort(), ["relay", "toolshed"]);
  }));

test("a screen that cannot be drawn still offers a way out", () =>
  withApp(async (app) => {
    await reload(app, "handlers.list_collections = () => 5", ".crash");
    assert.match(await app.text(".crash"), /Something went wrong/);
    assert.equal(await app.evaluate("!!document.querySelector(\"[aria-label='Close window']\")"), true);
  }));

test("a port lookup that keeps failing is reported once", () =>
  withApp(async (app) => {
    await app.evaluate("window.__fake.failWith.ports = 'no permission'");
    await toolkit(app, "Ports and services");
    await app.waitFor("document.querySelectorAll('.toast-bad').length === 1");
    await new Promise((done) => setTimeout(done, 4600));
    assert.equal(await app.evaluate("document.querySelectorAll('.toast-bad').length"), 1);
  }));

test("a library of archived projects is not asked to add one", () =>
  withApp(async (app) => {
    await reload(
      app,
      `const list = handlers.list_projects;
       handlers.list_projects = () => list().map((p) => ({ ...p, lifecycle: 'archived' }));
       const get = handlers.get_project;
       handlers.get_project = (args) => { const found = get(args); found.project.lifecycle = 'archived'; return found; };`,
      ".app",
    );
    await toolkit(app);
    await says(app, "Every project in your library is archived");
  }));

test("stopping from search asks first when that is chosen", () =>
  withApp(async (app) => {
    await app.click(".hero-actions .primary", "Develop");
    await app.waitFor("document.querySelector('.banner strong')?.textContent.includes('ready')");
    await app.click("[aria-label='Settings']");
    await app.click(".pane-link", "Running services");
    await app.click("[aria-label='Ask before stopping a whole project']");
    await app.type(".search input", "stop orch");
    await app.click(".search-results .menu-item", "Stop Orchard");
    await app.waitFor("!!document.querySelector('[role=dialog]')");
    assert.deepEqual(await app.calls("stop_service_profile"), []);
  }));

test("quarantined folders are only deleted after saying which", () =>
  withApp(async (app) => {
    await app.evaluate(
      "window.__fake.quarantine = [{ id: 'q1', relative_path: 'node_modules', bytes: 1000, created_at: 1, partial: false }]",
    );
    await app.click(".tab", "Storage");
    await app.click(".text-button", "Delete all for good");
    await app.waitFor("document.querySelector('[role=dialog]')?.textContent.includes('node_modules')");
    assert.deepEqual(await app.calls("purge_quarantine"), []);
    await app.click("[role=dialog] button", "Delete for good");
    await app.waitFor("window.__fake.calls.some(c => c[0] === 'purge_quarantine')");
    assert.deepEqual(await app.calls("purge_quarantine"), [{ projectId: "orchard" }]);
  }));

test("an unfinished backup copy is deleted only once confirmed", () =>
  withApp(async (app) => {
    await app.evaluate("window.__fake.pick = '/home/me/backups'");
    await app.click(".tab", "Storage");
    await app.click(".text-button", "Find unfinished copies");
    await app.click(".plain-list button", "Delete");
    await app.waitFor("!!document.querySelector('[role=dialog]')");
    assert.deepEqual(await app.calls("discard_interrupted_archive"), []);
  }));

const scope = (app: App, value: string) =>
  app.evaluate(`(() => { const e = document.querySelector('.tool-head select');
    e.value = '${value}'; e.dispatchEvent(new Event('change', { bubbles: true })); })()`);
const names = (app: App) =>
  app.evaluate<string[]>("[...document.querySelectorAll('.tool-row .row-name')].map(e => e.textContent)");

test("the chosen scope narrows every tool and stays while moving between them", () =>
  withApp(async (app) => {
    await toolkit(app, "Git");
    await says(app, "Lantern");
    await scope(app, "w:studio");
    await app.waitFor("!document.querySelector('.tool-page').textContent.includes('Relay')");
    await go(app, "Documentation");
    await says(app, "Lantern");
    assert.equal((await names(app)).length, 3);
    await scope(app, "p:relay");
    await app.waitFor("document.querySelectorAll('.tool-row').length === 1");
  }));

test("a secret is named by file and line, and ignoring .env is asked first", () =>
  withApp(async (app) => {
    await toolkit(app, "Security");
    await says(app, "config/keys.ts:12");
    await app.click(".sub-list .button", "Ignore .env");
    await app.waitFor(`${dialog}?.textContent.includes('.gitignore')`);
    assert.deepEqual(await app.calls("fix_environment"), []);
    await app.click("[role=dialog] .button", "Change file");
    await app.waitFor("window.__fake.ignored === true");
  }));

test("archiving copies first, then quarantines, then files the project away", () =>
  withApp(async (app) => {
    await toolkit(app, "Archive");
    await says(app, "Nothing is archived");
    await app.click("[aria-label='Include Orchard']");
    await app.click(".tool-bar .primary", "Archive 1 project");
    await app.waitFor(`${dialog}?.textContent.includes('checked copy')`);
    assert.deepEqual(await app.calls("set_lifecycle"), []);
    await app.click("[role=dialog] .button", "Archive");
    await says(app, "42 files copied");
    assert.deepEqual(await app.calls("set_lifecycle"), [{ id: "orchard", lifecycle: "archived" }]);
    assert.equal((await app.calls("create_project_archive")).length, 1);
  }));

test("a project whose backup fails is not archived", () =>
  withApp(async (app) => {
    await toolkit(app, "Archive");
    await app.evaluate("window.__fake.failWith.create_project_archive = 'no space left'");
    await app.click("[aria-label='Include Orchard']");
    await app.click(".tool-bar .primary", "Archive 1 project");
    await app.click("[role=dialog] .button", "Archive");
    await says(app, "No space left");
    assert.deepEqual(await app.calls("set_lifecycle"), []);
    assert.deepEqual(await app.calls("execute_cleanup"), []);
  }));

test("the same script runs across projects only after its commands are shown", () =>
  withApp(async (app) => {
    await toolkit(app, "Scripts");
    await says(app, "npm run test");
    await app.evaluate(`(() => { const e = document.querySelector('.tool-bar select');
      e.value = 'test'; e.dispatchEvent(new Event('change', { bubbles: true })); })()`);
    await app.click(".tool-bar .primary", "Run across");
    await app.waitFor(`${dialog}?.textContent.includes('Orchard: npm run test')`);
    assert.deepEqual(await app.calls("run_script"), []);
    await app.click("[role=dialog] .button", "Run");
    await says(app, "6 projects done");
  }));

test("an export says where it will write before writing", () =>
  withApp(async (app) => {
    await toolkit(app, "Export project");
    await says(app, "Tick a project");
    assert.deepEqual(await app.calls("export_plan"), [], "nothing is read before it is chosen");
    await app.click("[aria-label='Include Orchard']");
    await says(app, "Left out (2)");
    await app.click(".tool-bar .primary", "Export");
    await app.waitFor(`${dialog}?.textContent.includes('/home/dev/code/picked/Orchard-export-')`);
    assert.deepEqual(await app.calls("export_project"), []);
    await app.click("[role=dialog] .button", "Export");
    await says(app, "1 project done");
  }));

test("runtimes and saved services are explained beside environment files and ports", () =>
  withApp(async (app) => {
    await toolkit(app, "Environment");
    await says(app, "from .nvmrc");
    await go(app, "Ports and services");
    await says(app, "postgres was not found");
  }));

test("bringing a project back goes on past a folder that cannot return", () =>
  withApp(async (app) => {
    await toolkit(app, "Archive");
    await app.click("[aria-label='Include Orchard']");
    await app.click(".tool-bar .primary", "Archive 1 project");
    await app.click("[role=dialog] .button", "Archive");
    await says(app, "Bring back");
    await app.evaluate(`(window.__fake.quarantine = [{ id: 'q', relative_path: 'node_modules', bytes: 1, created_at: 1 }],
      window.__fake.failWith.restore_quarantined = 'node_modules exists again')`);
    await app.click(".row-actions .button", "Bring back");
    await app.click("[role=dialog] .button", "Bring back");
    await app.waitFor(
      "document.querySelector('.toast')?.textContent.includes('Still in quarantine: node_modules')",
    );
    assert.equal((await app.calls("set_lifecycle")).at(-1).lifecycle, "active");
  }));

test("a folder quarantined twice comes back as its newest copy", () =>
  withApp(async (app) => {
    await toolkit(app, "Archive");
    await app.click("[aria-label='Include Orchard']");
    await app.click(".tool-bar .primary", "Archive 1 project");
    await app.click("[role=dialog] .button", "Archive");
    await says(app, "Bring back");
    await app.evaluate(`window.__fake.quarantine = [
      { id: 'old', relative_path: 'node_modules', bytes: 1, created_at: 1 },
      { id: 'new', relative_path: 'node_modules', bytes: 1, created_at: 2 }]`);
    await app.click(".row-actions .button", "Bring back");
    await app.click("[role=dialog] .button", "Bring back");
    await app.waitFor("document.querySelector('.toast')?.textContent.includes('older copy')");
    assert.deepEqual(await app.calls("restore_quarantined"), [{ projectId: "orchard", id: "new" }]);
  }));

test("history lists what was done outside the toolkit, failures included", () =>
  withApp(async (app) => {
    await app.click(".hero-actions .primary", "Develop");
    await app.waitFor("window.__fake.calls.some(c => c[0] === 'launch_service_profile')");
    await app.evaluate("window.__fake.failWith.stop_service_profile = 'docker is not running'");
    await app.click(".hero-actions button", "Stop");
    await toolkit(app, "History");
    await says(app, "Start services");
    await says(app, "Orchard: Docker is not running");
  }));
