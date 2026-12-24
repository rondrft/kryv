// Runs the Tauri CLI. A release build gets no path of this computer, and is searched for them.
//
//   node scripts/tauri.mjs ARGUMENTS...   the same arguments as `tauri`
//   node scripts/tauri.mjs --command      builds the `kryv` command, for the installer
//   node scripts/tauri.mjs --scan FOLDER  only searches a finished `target/release`

import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join, resolve } from "node:path";

import { contents, search } from "./scan.mjs";

const root = resolve(import.meta.dirname, "../..");
const cargoHome = process.env.CARGO_HOME ?? join(homedir(), ".cargo");
const output = (program, ...args) => execFileSync(program, args, { cwd: root, encoding: "utf8" }).trim();

function run(program, args, cwd) {
  const { status, error } = spawnSync(program, args, { cwd, stdio: "inherit" });
  if (error) throw error;
  if (status !== 0) process.exit(status ?? 1);
}

/** Cargo cannot expand these folders in `.cargo/config.toml`, and adds this to the flags there. */
function remap() {
  const flags = [
    [root, "/kryv"],
    [cargoHome, "/cargo"],
    [output("rustc", "--print", "sysroot"), "/rust"],
  ].map(([from, to]) => `--remap-path-prefix=${from}=${to}`);
  return ["--config", `target.'cfg(all())'.rustflags=${JSON.stringify(flags)}`];
}

/** Words that must not be in a release. They say who the builder is, so they are not in the repository. */
function words() {
  const { stdout } = spawnSync("git", ["config", "--get-all", "kryv.forbiddenWord"], { cwd: root, encoding: "utf8" });
  return (stdout ?? "").split(/\r?\n/).filter(Boolean);
}

function scan(folder, since = 0) {
  const programs = ["kryv-app.exe", "kryv.exe"]
    .filter((name) => existsSync(join(folder, name)))
    .map((name) => [name, readFileSync(join(folder, name))]);
  if (!programs.some(([name]) => name === "kryv-app.exe")) throw new Error(`no kryv-app.exe in ${folder}`);
  const files = [...programs];
  const bundle = join(folder, "bundle", "nsis");
  for (const name of existsSync(bundle) ? readdirSync(bundle) : []) {
    const path = join(bundle, name);
    if (!name.endsWith(".exe") || statSync(path).mtimeMs < since) continue;
    const installer = readFileSync(path);
    files.push([name, installer]);
    for (const [part, bytes] of contents(installer, programs)) files.push([`${name}, ${part}`, bytes]);
  }
  const forbidden = {
    folders: [root, cargoHome, process.env.RUSTUP_HOME ?? join(homedir(), ".rustup"), homedir(), tmpdir()],
    words: words(),
  };
  let failed = false;
  for (const [name, bytes] of files) {
    const hits = search(bytes, forbidden);
    failed ||= hits.length > 0;
    console.log(`${name}: ${hits.length} forbidden strings`);
    for (const hit of hits.slice(0, 10)) console.log(`  ${hit.encoding} ${hit.found} in ${hit.context}`);
  }
  console.log(`Searched for the folders of this computer and ${forbidden.words.length} words of kryv.forbiddenWord.`);
  if (failed) {
    console.error("The build tells who made it, or where.");
    process.exit(1);
  }
}

const args = process.argv.slice(2);
const value = (...names) => args[args.findIndex((arg) => names.includes(arg)) + 1];

if (args[0] === "--scan") {
  scan(resolve(args[1]));
} else if (args[0] === "--command") {
  run("cargo", ["build", "--release", "--locked", "-p", "kryv-cli", ...remap()], root);
} else {
  const release = args[0] === "build" && !args.some((arg) => ["--debug", "-d", "--help", "-h"].includes(arg));
  const start = Date.now();
  if (release) {
    const word = words().find((word) => root.toLowerCase().includes(word.toLowerCase()));
    if (word) throw new Error(`build from another folder: "${word}" is in ${root}`);
    if (!args.includes("--")) args.push("--");
    args.push(...remap());
  }
  run(process.execPath, [join(root, "ui/node_modules/@tauri-apps/cli/tauri.js"), ...args], join(root, "app"));
  if (release) {
    const { target_directory } = JSON.parse(output("cargo", "metadata", "--no-deps", "--format-version", "1"));
    const triple = args.some((arg) => arg === "--target" || arg === "-t") ? value("--target", "-t") : "";
    scan(join(target_directory, triple, "release"), start);
  }
}
