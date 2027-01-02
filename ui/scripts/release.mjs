// Makes a release, step by step. It never commits, tags, pushes or publishes. See docs/releasing.md.
//
//   node scripts/release.mjs prepare VERSION       changes the version and writes the changelog
//   node scripts/release.mjs build                 builds for this system, searches, signs and gathers the files
//   node scripts/release.mjs check VERSION [REF]   says if that version can be built, or released from that tag
//   node scripts/release.mjs join FOLDER...        adds the files that other systems built
//   node scripts/release.mjs complete              fails if a file of a system is missing
//   node scripts/release.mjs notes                 prints the text of the page of the release
//   node scripts/release.mjs fetch                 downloads the release of this tag, and checks that GitHub built it
//   node scripts/release.mjs sign                  signs the checksums with KRYV_RELEASE_KEY
//   node scripts/release.mjs signer FILE           adds a public key to the ones that can sign a release
//   node scripts/release.mjs keygen FILE           makes a key for the updates
//   node scripts/release.mjs manifest URL KEY...   signs the list of versions for the last build
//   node scripts/release.mjs verify                checks the gathered files again

import { execFileSync, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { appendFileSync, copyFileSync, cpSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

import { isPending, section, sectionOf, start, unwrap } from "./changelog.mjs";
import { checkSums, describeSignature, MANIFEST, releaseKey, signerLine, SIGNERS, signSums, SUMS, writeSums } from "./checksums.mjs";
import { asRust, createKey, createManifest, openManifest, pinnedKeys, rawPublic, readKey } from "./manifest.mjs";
import { platform, root } from "./packages.mjs";
import { writeSboms } from "./sbom.mjs";
import { checkVersion, isLater, isPreview } from "./version.mjs";

const ui = join(root, "ui");
const read = (...path) => readFileSync(join(root, ...path), "utf8");
const git = (...args) => execFileSync("git", args, { cwd: root, encoding: "utf8" }).trim();
const sha256 = (path) => createHash("sha256").update(readFileSync(path)).digest("hex");

const VERSION_LINE = /(\[workspace\.package\]\r?\nversion = ")([^"]+)(")/;
const WORKFLOW = ".github/workflows/release.yml";

/** Replaces the version in the two files that have it. `last` is the last one with a tag, if there is one. */
export function bump(cargo, packageJson, version, last) {
  checkVersion(version);
  if (!VERSION_LINE.test(cargo)) throw new Error("cannot find the version in Cargo.toml");
  if (last && !isLater(version, last)) throw new Error(`the version has to be higher than ${last}`);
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
  const tag = spawnSync("git", ["describe", "--tags", "--abbrev=0", "--match", "v*"], { cwd: root, encoding: "utf8" });
  const last = tag.status === 0 ? tag.stdout.trim() : undefined;
  const [cargo, packageJson] = bump(read("Cargo.toml"), read("ui", "package.json"), version, last?.slice(1));
  const range = last ? [`${last}..HEAD`] : ["HEAD"];
  const log = git("log", "--no-merges", "--format=%s%x00%b%x01", ...range);
  const old = existsSync(join(root, "CHANGELOG.md")) ? read("CHANGELOG.md") : "";
  const changelog = start(old, section(version, new Date().toISOString().slice(0, 10), log));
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

/** Fails unless the source is the one of a version, and the tag too if it is to be released. */
export function checkSource({ version, ref, cargo, packageJson, changelog, hasSigners }) {
  checkVersion(version);
  const found = [VERSION_LINE.exec(cargo)?.[2], JSON.parse(packageJson).version];
  if (found.some((it) => it !== version)) throw new Error(`the source is of ${[...new Set(found)].join(" and ")}, and not of ${version}`);
  if (!sectionOf(changelog, version)) throw new Error(`the changelog has nothing about ${version}`);
  if (ref === undefined) return;
  if (ref !== `refs/tags/v${version}`) throw new Error(`run it from the tag v${version}, and not from ${ref}`);
  if (isPending(changelog, version)) throw new Error(`the changelog says that ${version} is not released; use "prepare" first`);
  if (!hasSigners) throw new Error("there is no release-signers, so nobody could check the signature of the checksums");
}

function check(version, ref) {
  const [cargo, packageJson, changelog] = [read("Cargo.toml"), read("ui", "package.json"), read("CHANGELOG.md")];
  checkSource({ version, ref, cargo, packageJson, changelog, hasSigners: existsSync(SIGNERS) });
  console.log(`${version}${isPreview(version) ? " is a preview" : ""}, from ${git("rev-parse", "HEAD")}`);
}

/** Every file of a release, without the checksums. */
export function expectedFiles(version) {
  const packages = ["x64-setup.exe", "amd64.deb", "amd64.AppImage", "aarch64.dmg"].map((it) => `Kryv_${version}_${it}`);
  const systems = [["windows-x64", ".exe"], ["linux-x64", ".tar.gz"], ["macos-arm64", ".tar.gz"]];
  const others = systems.flatMap(([label, ending]) => [
    `kryv-${version}-${label}${ending}`,
    `kryv-${version}-rust-${label}.cdx.json`,
    `kryv-${version}-interface-${label}.cdx.json`,
    `THIRD-PARTY-NOTICES-${label}.txt`,
  ]);
  return [...packages, ...others];
}

function complete() {
  const version = currentVersion();
  const [found, expected] = [checkSums(folderOf(version)), expectedFiles(version)];
  const missing = expected.filter((it) => !found.includes(it));
  const strange = found.filter((it) => !expected.includes(it));
  if (missing.length) throw new Error(`missing: ${missing.join(", ")}`);
  if (strange.length) throw new Error(`not of a release: ${strange.join(", ")}`);
  console.log(`The ${found.length} files of ${version} are there.`);
}

/** The text of the page of a release. `repository` is as OWNER/NAME. */
export function releaseNotes({ version, changelog, repository }) {
  const text = sectionOf(changelog, version);
  if (!text) throw new Error(`the changelog has nothing about ${version}`);
  const guide = `https://github.com/${repository}/blob/v${version}/docs/install.md`;
  return `> **UNSIGNED programs.** They have no certificate of Microsoft or Apple, so Windows and macOS warn about them. [What to expect](${guide}).

${unwrap(text)}

### Check what you download

\`${SUMS}\` has the checksum of every file, and \`${SUMS}.sig\` is its signature with the key of the project. If that file is missing, do not trust this release. GitHub also says from which commit it built each file:

\`\`\`sh
gh attestation verify FILE --repo ${repository} --signer-workflow ${repository}/${WORKFLOW} --source-ref refs/tags/v${version}
\`\`\`

[All the steps](${guide}#checking-what-you-download).
`;
}

function notes() {
  const repository = process.env.GITHUB_REPOSITORY;
  if (!repository) throw new Error("set GITHUB_REPOSITORY to OWNER/NAME");
  process.stdout.write(releaseNotes({ version: currentVersion(), changelog: read("CHANGELOG.md"), repository }));
}

/** Downloads the release of this tag to check, test and sign it. It replaces what there was of that version. */
function fetchRelease() {
  const version = currentVersion();
  const tag = `v${version}`;
  const commit = git("rev-parse", "HEAD");
  if (git("rev-parse", `${tag}^{commit}`) !== commit) throw new Error(`go to the tag first: git switch --detach ${tag}`);
  const gh = (...args) => execFileSync("gh", args, { cwd: root, encoding: "utf8", stdio: ["inherit", "pipe", "inherit"] }).trim();
  const repository = gh("repo", "view", "--json", "nameWithOwner", "--jq", ".nameWithOwner");
  const isDraft = gh("release", "view", tag, "--json", "isDraft", "--jq", ".isDraft") === "true";
  const folder = folderOf(version);
  rmSync(folder, { recursive: true, force: true });
  mkdirSync(folder, { recursive: true });
  gh("release", "download", tag, "--dir", folder);
  complete();
  // The list has the checksum of all the others, so this is enough for every file.
  const from = ["--repo", repository, "--signer-workflow", `${repository}/${WORKFLOW}`];
  const source = ["--source-ref", `refs/tags/${tag}`, "--source-digest", commit, "--deny-self-hosted-runners"];
  gh("attestation", "verify", join(folder, SUMS), ...from, ...source);
  console.log(`GitHub built them with ${WORKFLOW} from ${commit}.`);
  verify();
  console.log(`It is ${isDraft ? "a draft, which nobody else sees" : "PUBLISHED"}. The files are in ${folder}`);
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
    else if (action === "check") check(args[0] ?? "", args[1]);
    else if (action === "join") joinBuilds(args);
    else if (action === "complete") complete();
    else if (action === "notes") notes();
    else if (action === "fetch") fetchRelease();
    else if (action === "sign") sign();
    else if (action === "signer" && args[0]) {
      appendFileSync(SIGNERS, signerLine(readFileSync(args[0], "utf8")));
      console.log("Commit release-signers, and publish its line also in another place.");
    }
    else if (action === "keygen" && args[0]) {
      console.log(`Add this to KEYS in crates/kryv-update/src/pinned.rs:\n\n  ${asRust(createKey(args[0]))},`);
    } else if (action === "manifest") manifest(args[0], args.slice(1));
    else if (action === "verify") verify();
    else throw new Error("use prepare VERSION, build, check VERSION [REF], join FOLDER..., complete, notes, fetch, sign, signer FILE, keygen FILE, manifest URL KEY..., or verify");
  } catch (error) {
    console.error(error.message);
    process.exit(1);
  }
}
