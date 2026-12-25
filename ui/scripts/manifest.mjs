// The list of versions that Kryv trusts, and the keys that sign it. See docs/releasing.md.

import { createHash, createPrivateKey, createPublicKey, generateKeyPairSync, sign, verify } from "node:crypto";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { isAbsolute, relative, resolve } from "node:path";

import { root } from "./packages.mjs";

const DOMAIN = Buffer.from("kryv/v1/update\n");
const TARGET = "x86_64-pc-windows-msvc";
const DAY = 24 * 60 * 60 * 1000;
const PASSWORD = "KRYV_UPDATE_KEY_PASSWORD";

const rawPublic = (key) => createPublicKey(key).export({ format: "der", type: "spki" }).subarray(-32);

function password(env = process.env) {
  if (!env[PASSWORD]) throw new Error(`set ${PASSWORD} to the password of the key`);
  return env[PASSWORD];
}

/** Makes a key, encrypted with a password, outside of the repository. Returns the public part. */
export function createKey(file, env) {
  const path = resolve(file);
  const inside = relative(root, path);
  if (!inside.startsWith("..") && !isAbsolute(inside)) throw new Error("keep the key out of the repository");
  if (existsSync(path)) throw new Error("there is a file with that name already");
  const passphrase = password(env);
  if (passphrase.length < 16) throw new Error("the password needs 16 characters or more");
  const { privateKey } = generateKeyPairSync("ed25519");
  const pem = privateKey.export({ format: "pem", type: "pkcs8", cipher: "aes-256-cbc", passphrase });
  writeFileSync(path, pem, { flag: "wx", mode: 0o600 });
  return rawPublic(privateKey);
}

export function readKey(file, env) {
  const text = readFileSync(file, "utf8");
  if (!text.includes("BEGIN ENCRYPTED PRIVATE KEY")) throw new Error("the key has to be encrypted with a password");
  let key;
  try {
    key = createPrivateKey({ key: text, passphrase: password(env) });
  } catch (error) {
    throw new Error(error.message.includes(PASSWORD) ? error.message : "that password does not open the key");
  }
  if (key.asymmetricKeyType !== "ed25519") throw new Error("the key is not of Ed25519");
  return key;
}

/** The form that `crates/kryv-update/src/pinned.rs` has. */
export const asRust = (key) => `[${[...key].map((byte) => `0x${byte.toString(16).padStart(2, "0")}`).join(", ")}]`;

/** The public keys that a build trusts. */
export function pinnedKeys(source = readFileSync(resolve(root, "crates/kryv-update/src/pinned.rs"), "utf8")) {
  const list = /pub const KEYS[^=]*= &\[([\s\S]*?)\];/.exec(source);
  if (!list) throw new Error("cannot find the keys in pinned.rs");
  return [...list[1].matchAll(/\[([^[\]]+)\]/g)].map(([, bytes]) => Buffer.from(bytes.split(",").map((it) => it.trim()).filter(Boolean).map(Number)));
}

/** Writes and signs the contents. The number grows with the clock, so nobody has to remember the last one. */
export function createManifest({ version, notes, url, installer, days = 180, now = Date.now() }, keys) {
  if (!/^\d+\.\d+\.\d+$/.test(version)) throw new Error("the version has to be three numbers");
  if (!url.startsWith("https://") && !/^http:\/\/(localhost|127\.0\.0\.1)[:/]/.test(url)) throw new Error("the address has to be https");
  if (Buffer.byteLength(notes) > 8192) throw new Error("the notes are longer than 8 KiB");
  const payload = Buffer.from(
    JSON.stringify({
      format: 1,
      sequence: Math.floor(now / 1000),
      version,
      published: now,
      expires: now + days * DAY,
      notes,
      files: [
        { target: TARGET, url, size: installer.length, sha256: createHash("sha256").update(installer).digest("hex") },
      ],
    }),
  );
  const message = Buffer.concat([DOMAIN, payload]);
  const signatures = keys.map((key) => sign(null, message, key).toString("base64"));
  return `${JSON.stringify({ payload: payload.toString("base64"), signatures }, null, 2)}\n`;
}

/** Reads a manifest as Kryv does. Throws if none of the keys signed it. */
export function openManifest(text, keys) {
  const { payload, signatures } = JSON.parse(text);
  const bytes = Buffer.from(payload, "base64");
  const message = Buffer.concat([DOMAIN, bytes]);
  const prefix = Buffer.from("302a300506032b6570032100", "hex");
  const isSigned = keys.some((key) => {
    const known = createPublicKey({ key: Buffer.concat([prefix, key]), format: "der", type: "spki" });
    return signatures.some((it) => verify(null, message, known, Buffer.from(it, "base64")));
  });
  if (!isSigned) throw new Error("no key of pinned.rs signed this manifest, so Kryv would refuse it");
  return JSON.parse(bytes);
}

export { rawPublic };
