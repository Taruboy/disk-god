// Writes THIRD_PARTY_NOTICES.txt: the license of every library and font in the installer.
// Run from the repository root after `npm ci` in ui/: node src-tauri/notices.mjs
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";

const OUT = "THIRD_PARTY_NOTICES.txt";
const LICENSE_FILE = /^(licen[cs]e|copying|notice)/i;
// packages that keep their license text in a folder of their own
const LICENSE_DIR = { pretendard: "dist" };
// dev dependencies whose code still ends up in the app's bundle
const BUNDLED_DEV = ["svelte", "esm-env"];

// packages that leave out their license text: where the same text is
const TEXT_FROM_PACKAGE = { "alloc-stdlib": "alloc-no-stdlib", selectors: "cssparser" };
const TEXT_FROM_FILE = { "webview2-com": "webview2-rs", "webview2-com-macros": "webview2-rs", "webview2-com-sys": "webview2-rs" };
// Microsoft's loader comes inside webview2-com-sys and is linked into the app, so no package list names it
const WEBVIEW2_LOADER = { name: "WebView2 Loader (Microsoft.Web.WebView2 SDK, inside webview2-com-sys)", version: "", license: "BSD-3-Clause", repository: "https://www.nuget.org/packages/Microsoft.Web.WebView2" };

const byText = (a, b) => (a < b ? -1 : a > b ? 1 : 0);
const id = (p) => `${p.name} ${p.version}`.trim();
const readJson = (path) => JSON.parse(readFileSync(path, "utf8"));

const licenseTexts = (dir) =>
  readdirSync(dir, { withFileTypes: true })
    .filter((f) => f.isFile() && LICENSE_FILE.test(f.name))
    .map((f) => readFileSync(join(dir, f.name), "utf8").replace(/^\uFEFF/, "").replace(/[ \t]*\r?\n/g, "\n").trim())
    .filter(Boolean);

function rustPackages() {
  const args = ["metadata", "--format-version", "1", "--filter-platform", "x86_64-pc-windows-msvc"];
  const meta = JSON.parse(execFileSync("cargo", args, { maxBuffer: 1 << 28, encoding: "utf8" }));
  const packages = new Map(meta.packages.map((p) => [p.id, p]));
  const nodes = new Map(meta.resolve.nodes.map((n) => [n.id, n]));
  const own = new Set(meta.workspace_members);
  const seen = new Set();
  const queue = [meta.packages.find((p) => own.has(p.id) && p.name === "disk-god").id];
  while (queue.length) {
    const id = queue.pop();
    if (seen.has(id)) continue;
    seen.add(id);
    for (const dep of nodes.get(id).deps) if (dep.dep_kinds.some((k) => k.kind === null)) queue.push(dep.pkg);
  }
  return [...seen].filter((id) => !own.has(id)).map((id) => {
    const p = packages.get(id);
    return { name: p.name, version: p.version, license: p.license, repository: p.repository, texts: licenseTexts(dirname(p.manifest_path)) };
  });
}

function npmPackage(dir) {
  if (!existsSync(dir)) throw new Error(`${dir} is missing: run npm ci there first`);
  const p = readJson(join(dir, "package.json"));
  const repository = typeof p.repository === "string" ? p.repository : p.repository?.url;
  return { name: p.name, version: p.version, license: p.license, repository, texts: licenseTexts(join(dir, LICENSE_DIR[p.name] ?? "")) };
}

function npmPackages() {
  const locked = Object.entries(readJson("ui/package-lock.json").packages).filter(([path, p]) => path && !p.dev).map(([path]) => path);
  const paths = [...new Set([...locked, ...BUNDLED_DEV.map((n) => `node_modules/${n}`)])];
  return paths.map((path) => npmPackage(join("ui", path)));
}

const fileText = (name) => readFileSync(`src-tauri/licenses/${name}.txt`, "utf8").replace(/\r\n/g, "\n").trim();

const all = [...rustPackages(), ...npmPackages(), { ...WEBVIEW2_LOADER, texts: [fileText("webview2-sdk")] }].sort((a, b) => byText(a.name, b.name) || byText(a.version, b.version));
for (const p of all) {
  if (p.texts.length) continue;
  if (TEXT_FROM_FILE[p.name]) p.texts = [fileText(TEXT_FROM_FILE[p.name])];
  else p.texts = all.find((o) => o.name === TEXT_FROM_PACKAGE[p.name])?.texts ?? [];
}
const unknown = all.filter((p) => !p.texts.length);
if (unknown.length) {
  console.error(`No license text found: ${unknown.map(id).join(", ")}`);
  process.exit(1);
}

const usedBy = new Map(); // license text -> packages
for (const p of all) for (const text of new Set(p.texts)) usedBy.set(text, [...(usedBy.get(text) ?? []), id(p)]);

const line = "=".repeat(80);
const list = all.map((p) => `${id(p)}\n  License: ${p.license ?? "see the text below"}${p.repository ? `\n  ${p.repository}` : ""}`);
const texts = [...usedBy].map(([text, names]) => `${line}\nUsed by: ${names.join(", ")}\n${line}\n\n${text}\n`);

writeFileSync(OUT, [
  "Third-party notices for disk-god",
  "",
  "disk-god includes the libraries and the font (Pretendard) below. Each one keeps its own license.",
  "This file is made by src-tauri/notices.mjs.",
  "",
  ...list,
  "",
  ...texts,
].join("\n"));
console.log(`${OUT}: ${all.length} packages, ${usedBy.size} license texts`);
