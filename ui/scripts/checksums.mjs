// The checksums of a release, and their signature. Anybody can check both with what the three systems
// already have. See docs/releasing.md.

import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { basename, isAbsolute, join, relative, resolve } from "node:path";

import { root } from "./packages.mjs";

export const SUMS = "SHA256SUMS";
export const SIGNATURE = `${SUMS}.sig`;
/** The signed list of versions. It names a file of the release, has its own signature, and is made after the checksums. */
export const MANIFEST = "stable.json";
/** Who can sign a release, in the format of `ssh-keygen`. It does not exist until there is a key. */
export const SIGNERS = join(root, "release-signers");
const IDENTITY = "kryv-release";

const sha256 = (path) => createHash("sha256").update(readFileSync(path)).digest("hex");

/** Writes the checksums of everything in a folder. A signature of other checksums would not be valid. */
export function writeSums(folder) {
  rmSync(join(folder, SIGNATURE), { force: true });
  const names = readdirSync(folder)
    .filter((name) => ![SUMS, MANIFEST].includes(name))
    .sort();
  writeFileSync(join(folder, SUMS), names.map((name) => `${sha256(join(folder, name))}  ${name}\n`).join(""));
}

/** Fails if a file is not the one that was built. Returns the names. */
export function checkSums(folder) {
  const lines = readFileSync(join(folder, SUMS), "utf8").trim().split("\n");
  const names = lines.map((line) => {
    const [sum, name] = line.split("  ");
    if (name !== basename(name)) throw new Error(`${name} is not a file of the release`);
    if (sha256(join(folder, name)) !== sum) throw new Error(`${name} is not the one of ${SUMS}`);
    return name;
  });
  // Another file would end up in the next list, and signed, without anybody having checked it.
  const other = readdirSync(folder).find((name) => ![SUMS, SIGNATURE, MANIFEST, ...names].includes(name));
  if (other) throw new Error(`${other} is not in ${SUMS}`);
  return names;
}

function ssh(args, options = {}) {
  const { status, error, stderr } = spawnSync("ssh-keygen", args, { encoding: "utf8", ...options });
  if (error) throw new Error(`ssh-keygen does not start: ${error.message}`);
  if (status !== 0) throw new Error(`ssh-keygen failed${stderr ? `: ${stderr.trim()}` : ""}`);
}

/** The key that `KRYV_RELEASE_KEY` names, if there is one. */
export function releaseKey(env = process.env) {
  const file = env.KRYV_RELEASE_KEY?.trim();
  if (!file) return undefined;
  const path = resolve(file);
  if (!existsSync(path)) throw new Error("KRYV_RELEASE_KEY is not a file");
  const inside = relative(root, path);
  if (!inside.startsWith("..") && !isAbsolute(inside)) throw new Error("keep the key out of the repository");
  return path;
}

/** Signs the checksums. `ssh-keygen` asks for the password of the key in the terminal. */
export function signSums(folder, key, signers = SIGNERS) {
  if (!existsSync(signers)) throw new Error(`there is no ${basename(signers)}, so nobody could check the signature`);
  const sums = join(folder, SUMS);
  rmSync(`${sums}.sig`, { force: true });
  ssh(["-Y", "sign", "-q", "-f", key, "-n", IDENTITY, sums], { stdio: ["inherit", "inherit", "inherit"] });
  try {
    verifySums(folder, signers);
  } catch (error) {
    rmSync(`${sums}.sig`, { force: true });
    throw error;
  }
}

/** Fails if the signature is not from one of the signers. */
export function verifySums(folder, signers = SIGNERS) {
  const input = readFileSync(join(folder, SUMS));
  const args = ["-Y", "verify", "-f", signers, "-I", IDENTITY, "-n", IDENTITY, "-s", join(folder, SIGNATURE)];
  ssh(args, { input });
}

/** Says whether a release is signed. Fails if it has a signature that is not good. */
export function describeSignature(folder, signers = SIGNERS) {
  if (!existsSync(join(folder, SIGNATURE))) {
    return `*** UNSIGNED: ${SUMS} has no signature, so it only shows that a download is complete, not who made it. ***`;
  }
  verifySums(folder, signers);
  return `${SIGNATURE} is from a key of ${basename(signers)}.`;
}

/** Makes the line of `release-signers` for a public key of `ssh-keygen`. */
export function signerLine(publicKey) {
  const [kind, key] = publicKey.trim().split(/\s+/);
  if (kind !== "ssh-ed25519" || !key) throw new Error("the key has to be of Ed25519");
  return `${IDENTITY} namespaces="${IDENTITY}" ${kind} ${key}\n`;
}
