// The list of versions that Kryv trusts, and the keys that sign it. See docs/releasing.md.

import {
  createCipheriv,
  createDecipheriv,
  createHash,
  createPrivateKey,
  createPublicKey,
  generateKeyPairSync,
  randomBytes,
  scryptSync,
  sign,
  verify,
} from "node:crypto";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { isAbsolute, relative, resolve } from "node:path";

import { root } from "./packages.mjs";

const DOMAIN = Buffer.from("kryv/v1/update\n");
const TARGET = "x86_64-pc-windows-msvc";
const DAY = 24 * 60 * 60 * 1000;
const PASSWORD = "KRYV_UPDATE_KEY_PASSWORD";
/** The same limits as Kryv, which refuses anything else without saying why. */
const MOST_BYTES = 200 * 1024 * 1024;
const PLAIN = /^[!-~]{1,2048}$/;
/** 128 MiB for each attempt to guess the password. The usual format of a key costs almost nothing. */
const COST = { N: 2 ** 17, r: 8, p: 1, maxmem: 256 * 1024 * 1024 };
const KIND = "kryv-update-key-1";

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
  const [salt, nonce] = [randomBytes(16), randomBytes(12)];
  const cipher = createCipheriv("aes-256-gcm", scryptSync(passphrase, salt, 32, COST), nonce).setAAD(Buffer.from(KIND));
  const sealed = Buffer.concat([cipher.update(privateKey.export({ format: "der", type: "pkcs8" })), cipher.final()]);
  const parts = { salt, nonce, tag: cipher.getAuthTag(), key: sealed };
  const text = Object.fromEntries(Object.entries(parts).map(([name, bytes]) => [name, bytes.toString("base64")]));
  writeFileSync(path, `${JSON.stringify({ kind: KIND, ...text }, null, 2)}\n`, { flag: "wx", mode: 0o600 });
  return rawPublic(privateKey);
}

export function readKey(file, env) {
  let parts;
  try {
    parts = JSON.parse(readFileSync(file, "utf8"));
  } catch (error) {
    if (!(error instanceof SyntaxError)) throw error;
  }
  if (parts?.kind !== KIND) throw new Error("that is not a key made with keygen, which encrypts it");
  const [salt, nonce, tag, sealed] = ["salt", "nonce", "tag", "key"].map((name) => Buffer.from(parts[name], "base64"));
  const opener = scryptSync(password(env), salt, 32, COST);
  let key;
  try {
    const decipher = createDecipheriv("aes-256-gcm", opener, nonce, { authTagLength: 16 }).setAAD(Buffer.from(KIND)).setAuthTag(tag);
    key = createPrivateKey({ key: Buffer.concat([decipher.update(sealed), decipher.final()]), format: "der", type: "pkcs8" });
  } catch {
    throw new Error("that password does not open the key");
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
  return [...list[1].replace(/\/\/.*|\/\*[\s\S]*?\*\//g, "").matchAll(/\[([^[\]]+)\]/g)].map(([, bytes]) => Buffer.from(bytes.split(",").map((it) => it.trim()).filter(Boolean).map(Number)));
}

/** Writes and signs the contents. The number grows with the clock, so nobody has to remember the last one. */
export function createManifest({ version, notes, url, installer, days = 180, now = Date.now() }, keys) {
  if (!/^\d+\.\d+\.\d+$/.test(version)) throw new Error("the version has to be three numbers");
  if (!url.startsWith("https://") && !/^http:\/\/(localhost|127\.0\.0\.1)[:/]/.test(url)) throw new Error("the address has to be https");
  if (!PLAIN.test(url) || /[\\@"<>]/.test(url)) throw new Error("the address has a character that Kryv refuses");
  if (installer.length > MOST_BYTES) throw new Error("the installer is larger than what Kryv accepts");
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
