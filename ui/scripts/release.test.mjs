import { execFileSync } from "node:child_process";
import { createHash, generateKeyPairSync } from "node:crypto";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterAll, expect, test } from "vitest";

import { debianControl } from "./bundles.mjs";
import { add, isPending, section, sectionOf, start, unwrap } from "./changelog.mjs";
import { checkSums, describeSignature, MANIFEST, releaseKey, signerLine, signSums, SIGNATURE, writeSums } from "./checksums.mjs";
import { asRust, createKey, createManifest, openManifest, pinnedKeys, rawPublic, readKey } from "./manifest.mjs";
import { notices } from "./notices.mjs";
import { root } from "./packages.mjs";
import { bump, checkSource, expectedFiles, releaseNotes } from "./release.mjs";
import { rustSbom, steady } from "./sbom.mjs";
import { checkVersion, isLater, isPreview } from "./version.mjs";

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
  const [changed, changedJson] = bump(cargo, json, "0.10.0", "0.9.1");
  expect(changed).toBe(cargo.replace('version = "0.9.1"\n\n', 'version = "0.10.0"\n\n'));
  expect(changedJson).toContain('"version": "0.10.0"');
  for (const version of ["0.9.1", "0.9.1-rc.1", "0.9.0", "0.8.9", "1.0", "1.0.0-rc", ""]) {
    expect(() => bump(cargo, json, version, "0.9.1")).toThrow();
  }
  expect(bump(cargo, json, "1.0.0", "0.9.1")[0]).toContain("1.0.0");
  // Without a tag, the number in the source was never released.
  const [beta, betaJson] = bump(cargo, json, "0.9.1-beta.1", undefined);
  expect(beta).toContain('version = "0.9.1-beta.1"\n\n');
  expect(bump(beta, betaJson, "0.9.1", "0.9.1-beta.1")).toEqual([cargo, json]);
});

test("versions are in the order in which they are released", () => {
  const order = ["0.9.9", "0.10.0-alpha.2", "0.10.0-beta.1", "0.10.0-beta.2", "0.10.0-beta.10", "0.10.0-rc.1", "0.10.0", "0.10.1-beta.1", "1.0.0"];
  order.slice(1).forEach((version, i) => {
    expect(isLater(version, order[i]), version).toBe(true);
    expect(isLater(order[i], version), version).toBe(false);
    expect(isPreview(version)).toBe(version.includes("-"));
  });
  for (const text of ["", "1.2", "1.2.3.4", "1.2.03", "1.2.3-", "1.2.3-rc", "1.2.3-rc.01", "1.2.3-rc.1.2", "1.2.3-other.1", "1.2.3+b", "v1.2.3", "1.2.3\n", "1.2.9999999999"]) {
    expect(() => checkVersion(text), text).toThrow("1.2.3-beta.1");
  }
  expect(debianControl("Package: kryv\nVersion: 0.10.0-beta.1\nDepends: a (>= 1.0-2)\n")).toBe("Package: kryv\nVersion: 0.10.0~beta.1\nDepends: a (>= 1.0-2)\n");
  expect(debianControl("Version: 0.10.0\n")).toBe("Version: 0.10.0\n");
});

const PENDING = "# Changelog\n\n## 0.1.0 - not released yet\n\nBy hand, and\nin two lines.\n\n- One\n  more\n- Two\n";

test("what was written by hand for the next version is kept", () => {
  const text = section("0.1.0-beta.1", "2026-01-02", LOG);
  const started = start(PENDING, text);
  expect(started).toBe(PENDING.replace("0.1.0 - not released yet", "0.1.0-beta.1 - 2026-01-02"));
  expect([isPending(PENDING, "0.1.0"), isPending(started, "0.1.0-beta.1")]).toEqual([true, false]);
  expect(start(started, section("0.1.0", "2026-01-03", LOG))).toContain("## 0.1.0 - 2026-01-03\n\n### Changes");
  expect(() => start(`${PENDING}\n${text}`, text)).toThrow("already");
  expect(unwrap(sectionOf(PENDING, "0.1.0"))).toBe("By hand, and in two lines.\n\n- One more\n- Two");
});

test("only a tag with everything in its place can be released", () => {
  const source = (version, changelog = `# C\n\n## ${version} - 2026-01-02\n\nText\n`) => ({
    version,
    cargo: `[workspace.package]\nversion = "${version}"\n`,
    packageJson: JSON.stringify({ version }),
    changelog,
    hasSigners: true,
  });
  const good = source("0.1.0-beta.1");
  checkSource(good);
  checkSource({ ...good, ref: "refs/tags/v0.1.0-beta.1" });
  checkSource({ ...source("0.1.0", PENDING), hasSigners: false });
  for (const [change, message] of [
    [{ version: "0.1.0-beta.2" }, "and not of 0.1.0-beta.2"],
    [{ version: "0.1.0; echo" }, "has to be as"],
    [{ packageJson: '{"version":"0.1.0"}' }, "0.1.0-beta.1 and 0.1.0"],
    [{ changelog: "" }, "changelog has nothing"],
    [{ ref: "refs/heads/main" }, "from the tag v0.1.0-beta.1"],
    [{ ref: "refs/tags/v0.1.0" }, "from the tag v0.1.0-beta.1"],
    [{ ref: "refs/tags/v0.1.0-beta.1", hasSigners: false }, "no release-signers"],
  ]) {
    expect(() => checkSource({ ...good, ...change }), message).toThrow(message);
  }
  expect(() => checkSource({ ...source("0.1.0", PENDING), ref: "refs/tags/v0.1.0" })).toThrow("is not released");
});

test("a release has the files of the three systems, and its page says that the programs are not signed", () => {
  const files = expectedFiles("0.1.0-beta.1");
  expect(new Set(files).size).toBe(16);
  expect(files).toContain("Kryv_0.1.0-beta.1_x64-setup.exe");
  const text = releaseNotes({ version: "0.1.0", changelog: PENDING, repository: "owner/name" });
  expect(text).toContain("UNSIGNED");
  expect(text).toContain("By hand, and in two lines.");
  expect(text).toContain("--source-ref refs/tags/v0.1.0\n");
  expect(() => releaseNotes({ version: "0.2.0", changelog: PENDING, repository: "owner/name" })).toThrow("nothing about");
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
  // It is made later, from a file of the list, and has its own signature.
  writeFileSync(join(folder, MANIFEST), "{}");
  expect(checkSums(folder)).toEqual(["setup.exe"]);
  writeSums(folder);
  expect(checkSums(folder)).toEqual(["setup.exe"]);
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
