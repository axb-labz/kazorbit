import { spawn } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { extname, join, normalize } from "node:path";

const dist = new URL("../../dist/", import.meta.url).pathname;
const fake = new URL("./fake-backend.js", import.meta.url).pathname;
const TYPES: Record<string, string> = {
  ".js": "text/javascript",
  ".css": "text/css",
  ".html": "text/html",
  ".woff2": "font/woff2",
};

function chromiumPath(): string {
  const found = [
    process.env.CHROMIUM,
    "/usr/bin/chromium",
    "/usr/bin/chromium-browser",
    "/usr/bin/google-chrome",
  ].find((path) => path && existsSync(path));
  if (!found) throw new Error("No Chromium found. Set CHROMIUM to its path.");
  return found;
}

/** Serves the built app with the fake backend and drives it over the DevTools protocol. */
export async function openApp(width = 1280, height = 820, userAgent?: string) {
  if (!existsSync(join(dist, "index.html"))) throw new Error("Run npm run build first");
  const server = createServer((request, response) => {
    const path = normalize(new URL(request.url!, "http://x").pathname);
    try {
      let body: Buffer | string;
      if (path === "/fake-backend.js") body = readFileSync(fake);
      else body = readFileSync(join(dist, path === "/" ? "index.html" : path));
      if (path === "/")
        body = body.toString().replace("<head>", '<head><script src="/fake-backend.js"></script>');
      response.setHeader(
        "content-type",
        TYPES[path === "/" ? ".html" : extname(path)] ?? "application/octet-stream",
      );
      response.end(body);
    } catch {
      response.statusCode = 404;
      response.end();
    }
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));

  const profile = mkdtempSync(join(tmpdir(), "kazorbit-ui-"));
  const browser = spawn(chromiumPath(), [
    "--headless",
    "--no-sandbox",
    "--disable-gpu",
    ...(userAgent ? [`--user-agent=${userAgent}`] : []),
    "--remote-debugging-port=0",
    `--user-data-dir=${profile}`,
    "about:blank",
  ]);
  const endpoint = await new Promise<string>((done, fail) => {
    browser.stderr.on("data", (chunk) => {
      const match = String(chunk).match(/ws:\/\/\S+/);
      if (match) done(match[0]);
    });
    browser.on("exit", () => fail(new Error("Chromium exited before it was ready")));
  });
  const list = (await (await fetch(`http://127.0.0.1:${new URL(endpoint).port}/json/list`)).json()) as {
    type: string;
    webSocketDebuggerUrl: string;
  }[];
  const socket = new WebSocket(list.find((t) => t.type === "page")!.webSocketDebuggerUrl);
  await new Promise((done) => (socket.onopen = done));
  let id = 0;
  const waiting = new Map<number, (message: any) => void>();
  const errors: string[] = [];
  socket.onmessage = (event) => {
    const message = JSON.parse(String(event.data));
    if (message.method === "Runtime.exceptionThrown")
      errors.push(message.params.exceptionDetails.exception?.description);
    waiting.get(message.id)?.(message);
    waiting.delete(message.id);
  };
  const send = (method: string, params: object = {}) =>
    new Promise<any>((done) => {
      waiting.set(++id, done);
      socket.send(JSON.stringify({ id, method, params }));
    });

  const evaluate = async <T = unknown>(expression: string): Promise<T> => {
    const reply = await send("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true });
    if (reply.result?.exceptionDetails) throw new Error(reply.result.exceptionDetails.exception?.description);
    return reply.result?.result?.value as T;
  };
  const waitFor = async (expression: string, label = expression) => {
    for (let tries = 0; tries < 100; tries++) {
      if (await evaluate(expression)) return;
      await new Promise((done) => setTimeout(done, 50));
    }
    throw new Error(`Timed out waiting for ${label}`);
  };
  const resize = (w: number, h: number) =>
    send("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: 1, mobile: false });

  await send("Runtime.enable");
  await resize(width, height);
  await send("Page.navigate", { url: `http://127.0.0.1:${(server.address() as { port: number }).port}/` });
  await waitFor("!!document.querySelector('.project-head h1')", "the first project");

  const find = (selector: string, text?: string) =>
    `[...document.querySelectorAll(${JSON.stringify(selector)})].find(e => ${
      text ? `e.textContent.trim().includes(${JSON.stringify(text)})` : "true"
    })`;

  return {
    errors,
    evaluate,
    waitFor,
    resize,
    text: (selector: string) =>
      evaluate<string>(`document.querySelector(${JSON.stringify(selector)})?.textContent ?? ""`),
    async click(selector: string, text?: string) {
      await waitFor(`!!${find(selector, text)}`, `${selector} ${text ?? ""}`);
      await evaluate(`${find(selector, text)}.click()`);
    },
    /** A real pointer drag from one element to another; `drop: false` leaves the button held. */
    async drag(from: string, to: string, { drop = true, ctrl = false } = {}) {
      const centre = async (expression: string) => {
        await waitFor(`!!(${expression})`);
        return evaluate<{ x: number; y: number }>(
          `(() => { const r = (${expression}).getBoundingClientRect();
            return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; })()`,
        );
      };
      const mouse = (type: string, point: { x: number; y: number }, buttons: number) =>
        send("Input.dispatchMouseEvent", {
          type,
          ...point,
          button: "left",
          buttons,
          clickCount: 1,
          modifiers: ctrl ? 2 : 0,
        });
      const start = await centre(from);
      await mouse("mousePressed", start, 1);
      await mouse("mouseMoved", { x: start.x + 10, y: start.y + 10 }, 1);
      // The target may only appear once the drag has begun.
      const end = await centre(to);
      await mouse("mouseMoved", end, 1);
      if (drop) await mouse("mouseReleased", end, 0);
    },
    async type(selector: string, value: string) {
      await evaluate(`(() => { const e = document.querySelector(${JSON.stringify(selector)}); e.focus();
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(e, ${JSON.stringify(value)});
        e.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    },
    calls: (command: string) =>
      evaluate<Record<string, any>[]>(
        `window.__fake.calls.filter(c => c[0] === ${JSON.stringify(command)}).map(c => c[1])`,
      ),
    async screenshot(path: string) {
      await new Promise((done) => setTimeout(done, 300));
      const reply = await send("Page.captureScreenshot", { format: "png" });
      writeFileSync(path, Buffer.from(reply.result.data, "base64"));
    },
    async close() {
      socket.close();
      const exited = new Promise((done) => browser.once("exit", done));
      browser.kill();
      await exited;
      server.close();
      rmSync(profile, { recursive: true, force: true, maxRetries: 5 });
    },
  };
}
export type App = Awaited<ReturnType<typeof openApp>>;
