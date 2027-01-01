// Writes THIRD-PARTY-NOTICES.txt from the locked Rust and npm dependencies.
// Run it after changing dependencies: npm run notices
import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";

const root = join(import.meta.dirname, "..");
const NAMES = /^(licen[cs]e|copying|notice|unlicense|ofl)([-_.].*)?$/i;

const texts = (folder) =>
  readdirSync(folder, { withFileTypes: true })
    .filter((entry) => entry.isFile() && NAMES.test(entry.name))
    .map((entry) => entry.name)
    .sort()
    .map((name) => readFileSync(join(folder, name), "utf8").replace(/\r\n/g, "\n").trim());

/** Every crate that ends up in a build for any platform, without test-only ones. */
function crates() {
  const metadata = JSON.parse(
    execFileSync("cargo", ["metadata", "--format-version", "1", "--locked"], {
      cwd: root,
      encoding: "utf8",
      maxBuffer: 256 * 1024 * 1024,
    }),
  );
  const packages = new Map(metadata.packages.map((p) => [p.id, p]));
  const nodes = new Map(metadata.resolve.nodes.map((n) => [n.id, n]));
  const seen = new Set([metadata.resolve.root]);
  const queue = [metadata.resolve.root];
  while (queue.length) {
    for (const dep of nodes.get(queue.pop()).deps) {
      if (seen.has(dep.pkg) || dep.dep_kinds.every((k) => k.kind === "dev")) continue;
      seen.add(dep.pkg);
      queue.push(dep.pkg);
    }
  }
  seen.delete(metadata.resolve.root);
  return [...seen].map((id) => {
    const p = packages.get(id);
    return {
      name: p.name,
      version: p.version,
      licence: p.license ?? "see the text below",
      source: `https://crates.io/crates/${p.name}/${p.version}`,
      texts: texts(dirname(p.manifest_path)),
      authors: p.authors.join(", "),
    };
  });
}

/** The npm packages whose code or fonts are built into the interface. */
function modules() {
  const read = (folder) => JSON.parse(readFileSync(join(folder, "package.json"), "utf8"));
  const found = new Map();
  const walk = (name, from) => {
    let folder = from;
    while (!existsSync(join(folder, "node_modules", name, "package.json"))) {
      if (folder === dirname(folder)) throw new Error(`${name} is not installed; run npm ci`);
      folder = dirname(folder);
    }
    const at = join(folder, "node_modules", name);
    const pkg = read(at);
    if (found.has(`${pkg.name}@${pkg.version}`)) return;
    found.set(`${pkg.name}@${pkg.version}`, {
      name: pkg.name,
      version: pkg.version,
      licence: pkg.license ?? "see the text below",
      source: `https://www.npmjs.com/package/${pkg.name}/v/${pkg.version}`,
      texts: texts(at),
    });
    for (const dep of Object.keys(pkg.dependencies ?? {})) walk(dep, at);
  };
  for (const name of Object.keys(read(root).dependencies)) walk(name, root);
  return [...found.values()];
}

const all = [...crates(), ...modules()].sort(
  (a, b) => a.name.localeCompare(b.name, "en") || a.version.localeCompare(b.version, "en"),
);

// Identical licence texts are printed once, under everything that uses them.
const byText = new Map();
for (const item of all) {
  for (const text of item.texts) {
    if (!byText.has(text)) byText.set(text, []);
    byText.get(text).push(`${item.name} ${item.version}`);
  }
}

const rule = "=".repeat(78);
const out = [
  "Kazorbit is built with the software listed here. Each part stays under its own",
  "licence. Kazorbit itself is under the GNU AGPL, version 3 only (see LICENSE).",
  "",
  "Also included:",
  "- SQLite, which is in the public domain (https://sqlite.org/copyright.html).",
  "- Brand icons from Simple Icons (CC0-1.0). Some marks have their own terms:",
  "  Android (CC BY 3.0, Google), Angular (CC BY 4.0, Google), PHP (CC BY-SA 4.0,",
  "  Colin Viebrock), Rust (CC BY-SA 4.0, Rust Foundation). Names and logos belong",
  "  to their owners. Kazorbit is not affiliated with them.",
  "- The AppImage also carries system libraries from Ubuntu, such as WebKitGTK and",
  "  GTK, mostly under the LGPL. Their source is in the Ubuntu archive.",
  "- Code under the MPL 2.0 is used unchanged; its source is at the address listed.",
  "",
  rule,
  "PARTS",
  rule,
  ...all.map((i) => `${i.name} ${i.version} | ${i.licence} | ${i.source}`),
  "",
  rule,
  "LICENCE TEXTS",
  rule,
];
for (const [text, users] of byText) {
  out.push("", `--- Used by: ${users.join(", ")}`, "", text);
}
// Some packages publish no licence file. They are offered under MIT, Apache-2.0
// or the MPL, whose texts follow or appear above.
const bare = all.filter((i) => i.texts.length === 0);
if (bare.length) {
  out.push("", rule, "PARTS PUBLISHED WITHOUT A LICENCE FILE", rule, "");
  for (const i of bare) {
    out.push(`${i.name} ${i.version} (${i.licence})${i.authors ? `: copyright ${i.authors}` : ""}`);
  }
  out.push(
    "",
    "--- The MIT License",
    "",
    `Permission is hereby granted, free of charge, to any person obtaining a copy of
this software and associated documentation files (the "Software"), to deal in
the Software without restriction, including without limitation the rights to
use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of
the Software, and to permit persons to whom the Software is furnished to do so,
subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS
FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR
COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER
IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN
CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.`,
  );
}
writeFileSync(join(root, "THIRD-PARTY-NOTICES.txt"), out.join("\n") + "\n");

console.log(`${all.length} parts, ${byText.size} licence texts`);
console.log(`${bare.length} without a licence file`);
