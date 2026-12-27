// Makes a release, step by step. It never commits, tags, pushes or publishes. See docs/releasing.md.
//
//   node scripts/release.mjs prepare VERSION       changes the version and writes the changelog
//   node scripts/release.mjs build                 builds, searches, signs and gathers the files
//   node scripts/release.mjs keygen FILE           makes a key for the updates
//   node scripts/release.mjs manifest URL KEY...   signs the list of versions for the last build
//   node scripts/release.mjs verify                checks the gathered files again

import { execFileSync, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { basename, join } from "node:path";

import { add, section, sectionOf } from "./changelog.mjs";
import { asRust, createKey, createManifest, openManifest, pinnedKeys, rawPublic, readKey } from "./manifest.mjs";
import { root } from "./packages.mjs";
import { writeSboms } from "./sbom.mjs";

const SUMS = "SHA256SUMS";
const MANIFEST = "stable.json";
const ui = join(root, "ui");
const read = (...path) => readFileSync(join(root, ...path), "utf8");
const git = (...args) => execFileSync("git", args, { cwd: root, encoding: "utf8" }).trim();
const sha256 = (path) => createHash("sha256").update(readFileSync(path)).digest("hex");

const VERSION_LINE = /(\[workspace\.package\]\r?\nversion = ")(\d+\.\d+\.\d+)(")/;

/** Replaces the version in the two files that have it. */
export function bump(cargo, packageJson, version) {
  if (!/^\d+\.\d+\.\d+$/.test(version)) throw new Error("the version has to be three numbers, such as 1.2.3");
  const current = VERSION_LINE.exec(cargo)?.[2];
  if (!current) throw new Error("cannot find the version in Cargo.toml");
  const [now, next] = [current, version].map((it) => it.split(".").map(Number));
  const at = next.findIndex((it, i) => it !== now[i]);
  if (at < 0 || next[at] < now[at]) throw new Error(`the version has to be higher than ${current}`);
  return [
    cargo.replace(VERSION_LINE, `$1${version}$3`),
    packageJson.replace(/("version": ")[^"]+(")/, `$1${version}$2`),
  ];
}

const currentVersion = () => VERSION_LINE.exec(read("Cargo.toml"))[2];
const folderOf = (version) => join(root, "target", "release", "dist", version);

function requireClean() {
  if (git("status", "--porcelain")) throw new Error("commit or put aside the changes first");
}

function prepare(version) {
  requireClean();
  const [cargo, packageJson] = bump(read("Cargo.toml"), read("ui", "package.json"), version);
  const tag = spawnSync("git", ["describe", "--tags", "--abbrev=0", "--match", "v*"], { cwd: root, encoding: "utf8" });
  const range = tag.status === 0 ? [`${tag.stdout.trim()}..HEAD`] : ["HEAD"];
  const log = git("log", "--no-merges", "--format=%s%x00%b%x01", ...range);
  const old = existsSync(join(root, "CHANGELOG.md")) ? read("CHANGELOG.md") : "";
  const changelog = add(old, section(version, new Date().toISOString().slice(0, 10), log));
  writeFileSync(join(root, "Cargo.toml"), cargo);
  writeFileSync(join(root, "ui", "package.json"), packageJson);
  writeFileSync(join(root, "CHANGELOG.md"), changelog);
  // Only the numbers of the workspace change in the lock files.
  for (const folder of [root, join(root, "fuzz")]) {
    execFileSync("cargo", ["update", "--workspace", "--offline"], { cwd: folder, stdio: "inherit" });
  }
  console.log(`\nRead CHANGELOG.md and correct it. Then:\n\n  git commit -am "chore: release ${version}"\n  git tag -a v${version} -m "Kryv ${version}"`);
}

function build() {
  requireClean();
  const version = currentVersion();
  if (!existsSync(join(root, "CHANGELOG.md")) || !sectionOf(read("CHANGELOG.md"), version)) {
    throw new Error(`the changelog has nothing about ${version}; use "prepare" first`);
  }
  const { status } = spawnSync(process.execPath, [join(ui, "scripts", "tauri.mjs"), "build"], { cwd: ui, stdio: "inherit" });
  if (status !== 0) throw new Error("the build failed");
  const release = join(root, "target", "release");
  const folder = folderOf(version);
  rmSync(folder, { recursive: true, force: true });
  mkdirSync(folder, { recursive: true });
  copyFileSync(join(release, "bundle", "nsis", `Kryv_${version}_x64-setup.exe`), join(folder, `Kryv_${version}_x64-setup.exe`));
  copyFileSync(join(release, "kryv.exe"), join(folder, `kryv-${version}-x64.exe`));
  copyFileSync(join(release, "THIRD-PARTY-NOTICES.txt"), join(folder, "THIRD-PARTY-NOTICES.txt"));
  writeSboms(folder, version, new Date(Number(git("log", "-1", "--format=%ct")) * 1000).toISOString());
  const names = readdirSync(folder).sort();
  writeFileSync(join(folder, SUMS), names.map((name) => `${sha256(join(folder, name))}  ${name}\n`).join(""));
  console.log(`\nThe release of ${git("rev-parse", "HEAD")} is in ${folder}`);
  verify();
}

function manifest(url, files) {
  if (!url || !files.length) throw new Error("say the address of the installer and the file of the key");
  const version = currentVersion();
  const folder = folderOf(version);
  // Before signing: a list that is signed is valid, wherever it ends up.
  checkSums(folder);
  const keys = files.map((file) => readKey(file));
  const pinned = pinnedKeys();
  if (!keys.some((key) => pinned.some((it) => it.equals(rawPublic(key))))) {
    throw new Error("the key is not in crates/kryv-update/src/pinned.rs, so no installed Kryv would accept it");
  }
  const text = createManifest(
    {
      version,
      notes: sectionOf(read("CHANGELOG.md"), version),
      url,
      installer: readFileSync(join(folder, `Kryv_${version}_x64-setup.exe`)),
    },
    keys,
  );
  openManifest(text, pinned);
  writeFileSync(join(folder, MANIFEST), text);
  verify();
}

/** Fails if a file is not the one that was built. */
export function checkSums(folder) {
  const lines = readFileSync(join(folder, SUMS), "utf8").trim().split("\n");
  for (const line of lines) {
    const [sum, name] = line.split("  ");
    if (sha256(join(folder, basename(name))) !== sum) throw new Error(`${name} is not the one of ${SUMS}`);
  }
  return lines.length;
}

function verify() {
  const version = currentVersion();
  const folder = folderOf(version);
  console.log(`The ${checkSums(folder)} files are the ones of ${SUMS}.`);
  if (!existsSync(join(folder, MANIFEST))) return;
  const { files, expires, version: signed } = openManifest(readFileSync(join(folder, MANIFEST), "utf8"), pinnedKeys());
  const installer = join(folder, `Kryv_${version}_x64-setup.exe`);
  if (signed !== version || files[0].sha256 !== sha256(installer)) throw new Error(`${MANIFEST} is not about this installer`);
  console.log(`${MANIFEST} is signed, and valid until ${new Date(expires).toISOString().slice(0, 10)}.`);
}

if (import.meta.main) {
  const [action, ...args] = process.argv.slice(2);
  try {
    if (action === "prepare") prepare(args[0] ?? "");
    else if (action === "build") build();
    else if (action === "keygen" && args[0]) {
      console.log(`Add this to KEYS in crates/kryv-update/src/pinned.rs:\n\n  ${asRust(createKey(args[0]))},`);
    } else if (action === "manifest") manifest(args[0], args.slice(1));
    else if (action === "verify") verify();
    else throw new Error("use prepare VERSION, build, keygen FILE, manifest URL KEY..., or verify");
  } catch (error) {
    console.error(error.message);
    process.exit(1);
  }
}
