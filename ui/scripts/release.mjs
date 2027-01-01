// Makes a release, step by step. It never commits, tags, pushes or publishes. See docs/releasing.md.
//
//   node scripts/release.mjs prepare VERSION       changes the version and writes the changelog
//   node scripts/release.mjs build                 builds for this system, searches, signs and gathers the files
//   node scripts/release.mjs join FOLDER...        adds the files that other systems built
//   node scripts/release.mjs sign                  signs the checksums with KRYV_RELEASE_KEY
//   node scripts/release.mjs signer FILE           adds a public key to the ones that can sign a release
//   node scripts/release.mjs keygen FILE           makes a key for the updates
//   node scripts/release.mjs manifest URL KEY...   signs the list of versions for the last build
//   node scripts/release.mjs verify                checks the gathered files again

import { execFileSync, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { appendFileSync, copyFileSync, cpSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

import { add, section, sectionOf } from "./changelog.mjs";
import { checkSums, describeSignature, releaseKey, signerLine, SIGNERS, signSums, SUMS, writeSums } from "./checksums.mjs";
import { asRust, createKey, createManifest, openManifest, pinnedKeys, rawPublic, readKey } from "./manifest.mjs";
import { platform, root } from "./packages.mjs";
import { writeSboms } from "./sbom.mjs";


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
  for (const [kind, ending] of [["nsis", ".exe"], ["deb", ".deb"], ["appimage", ".AppImage"], ["dmg", ".dmg"]]) {
    const bundle = join(release, "bundle", kind);
    const names = (existsSync(bundle) ? readdirSync(bundle) : []).filter((it) => it.includes(`_${version}_`) && it.endsWith(ending));
    for (const name of names) copyFileSync(join(bundle, name), join(folder, name));
  }
  if (!readdirSync(folder).length) throw new Error(`the build left no package of ${version}`);
  const notices = `THIRD-PARTY-NOTICES-${platform.label}.txt`;
  copyFileSync(join(release, "THIRD-PARTY-NOTICES.txt"), join(folder, notices));
  const command = `kryv-${version}-${platform.label}`;
  if (platform.name === "windows") {
    copyFileSync(join(release, "kryv.exe"), join(folder, `${command}.exe`));
  } else {
    // A plain download would lose the permission to run it. The archive would name the user who made it.
    const nobody = platform.name === "macos" ? ["--uid", "0", "--gid", "0", "--uname", "", "--gname", ""] : ["--owner=0", "--group=0", "--numeric-owner"];
    execFileSync("tar", [...nobody, "-czf", join(folder, `${command}.tar.gz`), "-C", release, "kryv", "-C", root, "LICENSE-MIT", "LICENSE-APACHE"]);
  }
  writeSboms(folder, version, new Date(Number(git("log", "-1", "--format=%ct")) * 1000).toISOString());
  console.log(`\nThe release of ${git("rev-parse", "HEAD")} is in ${folder}`);
  finish(folder);
}

/** Writes the checksums, and signs them if there is a key. */
function finish(folder) {
  writeSums(folder);
  const key = releaseKey();
  if (key) signSums(folder, key);
  verify();
}

/** Gathers in one folder what each system built, after checking it. */
function joinBuilds(folders) {
  if (!folders.length) throw new Error("say the folders with what the other systems built");
  const version = currentVersion();
  const folder = folderOf(version);
  const own = existsSync(folder) ? checkSums(folder) : [];
  const found = new Map(own.map((name) => [name, join(folder, name)]));
  const copies = [];
  for (const other of folders.map((it) => resolve(it))) {
    for (const name of checkSums(other)) {
      const from = join(other, name);
      if (found.has(name) && sha256(from) !== sha256(found.get(name))) throw new Error(`${name} is already there, and is another one`);
      if (!name.includes(version) && !name.startsWith("THIRD-PARTY")) throw new Error(`${name} is not of ${version}`);
      if (!found.has(name)) copies.push([from, join(folder, name)]);
      found.set(name, from);
    }
  }
  // Only when everything is right, so that a mistake does not leave half of it.
  mkdirSync(folder, { recursive: true });
  for (const [from, to] of copies) cpSync(from, to);
  finish(folder);
}

function sign() {
  const key = releaseKey();
  if (!key) throw new Error("set KRYV_RELEASE_KEY to the file of the key");
  const folder = folderOf(currentVersion());
  checkSums(folder);
  signSums(folder, key);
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


function verify() {
  const version = currentVersion();
  const folder = folderOf(version);
  console.log(`The ${checkSums(folder).length} files are the ones of ${SUMS}.`);
  console.log(describeSignature(folder));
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
    else if (action === "join") joinBuilds(args);
    else if (action === "sign") sign();
    else if (action === "signer" && args[0]) {
      appendFileSync(SIGNERS, signerLine(readFileSync(args[0], "utf8")));
      console.log("Commit release-signers, and publish its line also in another place.");
    }
    else if (action === "keygen" && args[0]) {
      console.log(`Add this to KEYS in crates/kryv-update/src/pinned.rs:\n\n  ${asRust(createKey(args[0]))},`);
    } else if (action === "manifest") manifest(args[0], args.slice(1));
    else if (action === "verify") verify();
    else throw new Error("use prepare VERSION, build, join FOLDER..., sign, signer FILE, keygen FILE, manifest URL KEY..., or verify");
  } catch (error) {
    console.error(error.message);
    process.exit(1);
  }
}
