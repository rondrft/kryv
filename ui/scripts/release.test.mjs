import { execFileSync } from "node:child_process";
import { createHash, generateKeyPairSync } from "node:crypto";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterAll, expect, test } from "vitest";

import { add, section, sectionOf } from "./changelog.mjs";
import { checkSums, describeSignature, releaseKey, signerLine, signSums, SIGNATURE, writeSums } from "./checksums.mjs";
import { asRust, createKey, createManifest, openManifest, pinnedKeys, rawPublic, readKey } from "./manifest.mjs";
import { notices } from "./notices.mjs";
import { root } from "./packages.mjs";
import { bump } from "./release.mjs";
import { rustSbom, steady } from "./sbom.mjs";

const work = mkdtempSync(join(tmpdir(), "kryv-release-"));
afterAll(() => rmSync(work, { recursive: true, force: true }));
const env = { KRYV_UPDATE_KEY_PASSWORD: "fake password of a test" };

const LOG = [
  "feat(cli): change the vault key\0Details.\n",
  "fix: keep the last value.\0",
  "docs: explain it\0",
  "Merge something\0",
  "feat(vault)!: another format\0",
  "refactor(sync): move code\0BREAKING CHANGE: old servers\nare refused.",
].join("\x01\n");

test("the changelog has what a user notices, and each version once", () => {
  const text = section("0.2.0", "2026-01-02", LOG);
  expect(text).toBe(
    "## 0.2.0 - 2026-01-02\n\n### Changes that need attention\n\n- Another format (vault)\n- Old servers are refused (sync)\n\n" +
      "### Added\n\n- Change the vault key (cli)\n\n### Fixed\n\n- Keep the last value\n",
  );
  const first = add("", section("0.1.0", "2026-01-01", ""));
  const both = add(first, text);
  expect(both.indexOf("## 0.2.0")).toBeLessThan(both.indexOf("## 0.1.0"));
  expect(sectionOf(both, "0.1.0")).toBe("Only internal changes.");
  expect(sectionOf(both, "0.3.0")).toBeUndefined();
  expect(() => add(both, text)).toThrow("already");
});

test("a version only goes up", () => {
  const cargo = '[workspace]\n\n[workspace.package]\nversion = "0.9.1"\n\n[workspace.dependencies]\nx = { version = "0.9.1" }\n';
  const json = '{\n  "name": "kryv-ui",\n  "version": "0.9.1"\n}\n';
  const [changed, changedJson] = bump(cargo, json, "0.10.0");
  expect(changed).toBe(cargo.replace('version = "0.9.1"\n\n', 'version = "0.10.0"\n\n'));
  expect(changedJson).toContain('"version": "0.10.0"');
  for (const version of ["0.9.1", "0.9.0", "0.8.9", "1.0", "1.0.0-rc", ""]) {
    expect(() => bump(cargo, json, version)).toThrow();
  }
  expect(bump(cargo, json, "1.0.0")[0]).toContain("1.0.0");
});

test("a key stays encrypted and out of the repository, and signs what Kryv accepts", () => {
  const file = join(work, "update.key");
  const key = createKey(file, env);
  expect(readFileSync(file, "utf8")).not.toContain(Buffer.from(rawPublic(readKey(file, env))).toString("base64"));
  const cheap = generateKeyPairSync("ed25519").privateKey;
  const usual = join(work, "usual.pem");
  writeFileSync(usual, cheap.export({ format: "pem", type: "pkcs8", cipher: "aes-256-cbc", passphrase: env.KRYV_UPDATE_KEY_PASSWORD }));
  expect(() => readKey(usual, env)).toThrow("keygen");
  expect(() => createKey(file, env)).toThrow("already");
  expect(() => createKey(join(root, "update.key"), env)).toThrow("out of the repository");
  expect(() => createKey(join(work, "other.pem"), { KRYV_UPDATE_KEY_PASSWORD: "short" })).toThrow("16");
  expect(() => readKey(file, {})).toThrow("KRYV_UPDATE_KEY_PASSWORD");
  expect(() => readKey(file, { KRYV_UPDATE_KEY_PASSWORD: "another password here" })).toThrow("does not open");

  const secret = readKey(file, env);
  expect(rawPublic(secret).equals(key)).toBe(true);
  expect(pinnedKeys(`pub const KEYS: &[[u8; 32]] = &[\n    ${asRust(key)},\n];`)).toEqual([key]);
  expect(pinnedKeys("pub const KEYS: &[[u8; 32]] = &[];")).toEqual([]);
  expect(pinnedKeys(`pub const KEYS: &[[u8; 32]] = &[\n    // ${asRust(key)},\n];`)).toEqual([]);

  const about = { version: "0.2.0", notes: "Fixes", url: "https://kryv.example/setup.exe", installer: Buffer.from("fake") };
  const text = createManifest({ ...about, now: 1_800_000_000_000 }, [secret]);
  const opened = openManifest(text, [key]);
  expect(opened).toMatchObject({ format: 1, sequence: 1_800_000_000, version: "0.2.0", notes: "Fixes" });
  expect(opened.files[0]).toMatchObject({ size: 4, target: "x86_64-pc-windows-msvc" });
  expect(() => openManifest(text, [Buffer.alloc(32, 1)])).toThrow("refuse");
  expect(() => createManifest({ ...about, url: "http://kryv.example/x" }, [secret])).toThrow("https");
  expect(() => createManifest({ ...about, version: "0.2" }, [secret])).toThrow();
  for (const strange of ["https://user@kryv.example/x", "https://kryv.example/a b", "https://kryv.example/\u00f1"]) {
    expect(() => createManifest({ ...about, url: strange }, [secret])).toThrow("character");
  }
});

test("a file that changed after the build is not signed", () => {
  const folder = join(work, "dist");
  mkdirSync(folder);
  writeFileSync(join(folder, "setup.exe"), "fake");
  writeFileSync(join(folder, "SHA256SUMS"), `${createHash("sha256").update("fake").digest("hex")}  setup.exe\n`);
  expect(checkSums(folder)).toEqual(["setup.exe"]);
  writeFileSync(join(folder, "stray.exe"), "fake");
  expect(() => checkSums(folder)).toThrow("stray.exe is not in");
  rmSync(join(folder, "stray.exe"));
  writeFileSync(join(folder, "setup.exe"), "other");
  expect(() => checkSums(folder)).toThrow("setup.exe");
  writeFileSync(join(folder, "SHA256SUMS"), `${"0".repeat(64)}  ../setup.exe\n`);
  expect(() => checkSums(folder)).toThrow("not a file of the release");
});

test("the checksums are signed by a known key, and a release without a signature says so", () => {
  const folder = join(work, "signed");
  mkdirSync(folder);
  writeFileSync(join(folder, "setup.exe"), "fake");
  writeSums(folder);
  const signers = join(work, "signers");
  expect(describeSignature(folder, signers)).toContain("UNSIGNED");

  const [key, other] = ["release", "other"].map((name) => {
    const path = join(work, name);
    execFileSync("ssh-keygen", ["-q", "-t", "ed25519", "-N", "", "-C", "", "-f", path]);
    return path;
  });
  expect(() => signSums(folder, key, signers)).toThrow("nobody could check");
  writeFileSync(signers, signerLine(readFileSync(`${key}.pub`, "utf8")));
  signSums(folder, key, signers);
  expect(describeSignature(folder, signers)).toContain("is from a key of");

  // A key that is not in the list leaves no signature, and other checksums make the old one useless.
  expect(() => signSums(folder, other, signers)).toThrow();
  expect(existsSync(join(folder, SIGNATURE))).toBe(false);
  signSums(folder, key, signers);
  writeFileSync(join(folder, "SHA256SUMS"), `${"0".repeat(64)}  setup.exe\n`);
  expect(() => describeSignature(folder, signers)).toThrow("ssh-keygen failed");

  expect(releaseKey({})).toBeUndefined();
  expect(releaseKey({ KRYV_RELEASE_KEY: key })).toBe(key);
  expect(() => releaseKey({ KRYV_RELEASE_KEY: join(work, "missing") })).toThrow("not a file");
  expect(() => releaseKey({ KRYV_RELEASE_KEY: join(root, "README.md") })).toThrow("out of the repository");
  expect(() => signerLine("ssh-rsa AAAA")).toThrow("Ed25519");
});

test("every package has its license, once for each text", () => {
  const of = (name, license, authors = []) => ({ name, version: "1.0.0", license, authors });
  const texts = { a: ["Same  text"], b: ["Same text"], c: ["Boost"], d: [], e: [] };
  const all = [of("a", "Apache-2.0"), of("b", "Apache-2.0"), of("c", "BSL-1.0"), of("d", "BSL-1.0"), of("e", "MIT", ["Ana Fake <ana@fake.example>"])];
  const text = notices(all, ({ name }) => texts[name]);
  expect(text.match(/Same {1,2}text/g)).toHaveLength(1);
  expect(text).toContain("c 1.0.0 (BSL-1.0)\nd 1.0.0 (BSL-1.0)");
  expect(text).toContain("Copyright (c) Ana Fake\n");
  expect(text).not.toContain("ana@fake.example");
  expect(() => notices([of("x", undefined)], () => ["text"])).toThrow("without a license: x");
  expect(() => notices([of("x", "Odd-1.0")], () => [])).toThrow("does not carry");
});

test("the list of materials is the same for the same source", () => {
  const packages = new Map([
    ["1", { name: "kryv-app", version: "0.1.0", license: "MIT OR Apache-2.0", uses: ["2"] }],
    ["2", { name: "aead", version: "0.6.1", license: "MIT", checksum: "ab", uses: [] }],
  ]);
  const sbom = rustSbom(packages, "0.1.0", "2026-01-01T00:00:00.000Z");
  expect(sbom.components.map((it) => it.purl)).toEqual(["pkg:cargo/aead@0.6.1", "pkg:cargo/kryv-app@0.1.0"]);
  expect(sbom.components[0].hashes).toEqual([{ alg: "SHA-256", content: "ab" }]);
  expect(sbom.dependencies[0]).toEqual({ ref: "kryv", dependsOn: ["pkg:cargo/kryv-app@0.1.0"] });
  expect(steady({ serialNumber: "x", metadata: { timestamp: "now", tools: 1 } }, "then")).toEqual({
    metadata: { timestamp: "then", tools: 1 },
  });
});
