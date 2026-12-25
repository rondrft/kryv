// Runs the Tauri CLI. A release build gets no path of this computer, and is searched for them. It is
// signed if a certificate is configured; see docs/signing.md.
//
//   node scripts/tauri.mjs ARGUMENTS...     the same arguments as `tauri`
//   node scripts/tauri.mjs --command        builds the `kryv` command and the notices, for the installer
//   node scripts/tauri.mjs --scan FOLDER    only searches a finished `target/release`
//   node scripts/tauri.mjs --verify FOLDER  only checks the signatures of a finished `target/release`

import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { basename, join, resolve } from "node:path";

import { writeNotices } from "./notices.mjs";
import { contents, search } from "./scan.mjs";
import { certificate, sign, signatures, verify, verifyWebview } from "./sign.mjs";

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
  // The linker writes a hash instead of the date, so that the same source gives the same program.
  flags.push("-Clink-arg=/Brepro");
  return ["--config", `target.'cfg(all())'.rustflags=${JSON.stringify(flags)}`];
}

const targetFolder = () =>
  JSON.parse(output("cargo", "metadata", "--no-deps", "--format-version", "1")).target_directory;

/** Words that must not be in a release. They say who the builder is, so they are not in the repository. */
function words() {
  const { stdout } = spawnSync("git", ["config", "--get-all", "kryv.forbiddenWord"], { cwd: root, encoding: "utf8" });
  return (stdout ?? "").split(/\r?\n/).filter(Boolean);
}

/** The programs of a finished build, and its installers that are not older than the given moment. */
function results(folder, since) {
  const programs = ["kryv-app.exe", "kryv.exe"].map((name) => join(folder, name)).filter((path) => existsSync(path));
  if (!programs.some((path) => basename(path) === "kryv-app.exe")) throw new Error(`no kryv-app.exe in ${folder}`);
  const bundle = join(folder, "bundle", "nsis");
  const installers = (existsSync(bundle) ? readdirSync(bundle) : [])
    .map((name) => join(bundle, name))
    .filter((path) => path.endsWith(".exe") && statSync(path).mtimeMs >= since);
  return { programs, installers };
}

function scan(folder, since = 0) {
  const { programs: paths, installers } = results(folder, since);
  const programs = paths.map((path) => [basename(path), readFileSync(path)]);
  const files = [...programs];
  for (const path of installers) {
    const name = basename(path);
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

/** Checks every signature if a certificate is configured, and otherwise says that there is none. */
function check(folder, since = 0) {
  const { programs, installers } = results(folder, since);
  const using = certificate();
  const read = (paths) => paths.map((path) => [path, readFileSync(path)]);
  for (const installer of read(installers)) verifyWebview(installer);
  if (using) {
    verify(read(programs), read(installers), using);
    return;
  }
  const paths = [...programs, ...installers];
  if (signatures(paths).some(({ status }) => status !== "NotSigned")) {
    throw new Error("no certificate is configured, but a part of this build is signed; build it again");
  }
  console.log("\n*** UNSIGNED: no certificate is configured, so nothing of Kryv in this build is signed. ***");
  for (const path of paths) console.log(`UNSIGNED ${path}`);
}

function build(args) {
  const start = Date.now();
  const word = words().find((word) => root.toLowerCase().includes(word.toLowerCase()));
  if (word) throw new Error(`build from another folder: "${word}" is in ${root}`);
  const using = certificate();
  const own = args.includes("--") ? args.indexOf("--") : args.length;
  const [before, after] = [args.slice(0, own), args.slice(own + 1)];
  if (using) {
    const signCommand = { cmd: process.execPath, args: [join(import.meta.dirname, "sign.mjs"), "%1"] };
    before.push("--config", JSON.stringify({ bundle: { windows: { signCommand } } }));
  }
  tauri([...before, "--", ...after, ...remap()]);
  const at = before.findIndex((arg) => arg === "--target" || arg === "-t");
  const folder = join(targetFolder(), at < 0 ? "" : before[at + 1], "release");
  if (using) {
    // Tauri may leave its own program as it was before the installer.
    const app = join(folder, "kryv-app.exe");
    if (signatures([app])[0].status === "NotSigned") sign(app, using);
  }
  // An installer that is not found would be neither searched nor checked.
  if (!before.includes("--no-bundle") && !results(folder, start).installers.length) {
    throw new Error(`the build left no new installer in ${folder}`);
  }
  scan(folder, start);
  check(folder, start);
}

function tauri(args) {
  run(process.execPath, [join(root, "ui/node_modules/@tauri-apps/cli/tauri.js"), ...args], join(root, "app"));
}

const args = process.argv.slice(2);
try {
  if (args[0] === "--scan") {
    scan(resolve(args[1]));
  } else if (args[0] === "--verify") {
    check(resolve(args[1]));
  } else if (args[0] === "--command") {
    run("cargo", ["build", "--release", "--locked", "-p", "kryv-cli", ...remap()], root);
    // Tauri signs its own program, the uninstaller and the installer, but not this one.
    if (certificate()) sign(join(targetFolder(), "release", "kryv.exe"));
    writeNotices(join(targetFolder(), "release", "THIRD-PARTY-NOTICES.txt"));
  } else if (args[0] === "build" && !args.some((arg) => ["--debug", "-d", "--help", "-h"].includes(arg))) {
    build(args);
  } else {
    tauri(args);
  }
} catch (error) {
  console.error(error.message);
  process.exit(1);
}
