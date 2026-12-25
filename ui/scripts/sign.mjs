// Signs the programs of a release with signtool, and checks the signatures. The certificate is never in
// the repository: docs/signing.md has the variables that name it.
//
//   node scripts/sign.mjs FILE   signs one file; Tauri runs it for each one

import { execFileSync, spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdtempSync, readdirSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";

import { embedded, unpack } from "./nsis.mjs";

const TIMESTAMP = "http://timestamp.digicert.com";
const ATTEMPTS = 3;

/** Reads which certificate to use, or returns nothing if there is none. */
export function certificate(env = process.env) {
  const pfx = env.KRYV_SIGN_PFX?.trim();
  const thumbprint = env.KRYV_SIGN_THUMBPRINT?.replace(/[^\da-f]/gi, "").toUpperCase();
  if (pfx && env.KRYV_SIGN_THUMBPRINT) throw new Error("set KRYV_SIGN_PFX or KRYV_SIGN_THUMBPRINT, not both");
  if (env.KRYV_SIGN_THUMBPRINT && thumbprint.length !== 40) {
    throw new Error("KRYV_SIGN_THUMBPRINT is not a SHA-1 thumbprint of 40 digits");
  }
  if (pfx && !existsSync(pfx)) throw new Error("KRYV_SIGN_PFX is not a file");
  if (!pfx && !thumbprint) {
    // Otherwise a missing variable would end in a build without a signature that looks right.
    if (env.KRYV_SIGN_PFX_PASSWORD) throw new Error("KRYV_SIGN_PFX_PASSWORD is set, but KRYV_SIGN_PFX is not");
    if (env.KRYV_SIGN_TIMESTAMP_URL) throw new Error("KRYV_SIGN_TIMESTAMP_URL is set, but there is no certificate");
    return undefined;
  }
  return {
    ...(pfx ? { pfx, password: env.KRYV_SIGN_PFX_PASSWORD ?? "" } : { thumbprint }),
    timestamp: env.KRYV_SIGN_TIMESTAMP_URL?.trim() || TIMESTAMP,
  };
}

/** The arguments of signtool. They can hold the password, so they are never printed. */
export function signArguments({ pfx, password, thumbprint, timestamp }, file) {
  const source = pfx ? ["/f", pfx, ...(password ? ["/p", password] : [])] : ["/sha1", thumbprint];
  return ["sign", "/q", "/fd", "SHA256", "/tr", timestamp, "/td", "SHA256", ...source, file];
}

function signtool() {
  if (process.env.KRYV_SIGNTOOL) return process.env.KRYV_SIGNTOOL;
  const kits = join(process.env["ProgramFiles(x86)"] ?? "C:\\Program Files (x86)", "Windows Kits", "10", "bin");
  const arch = process.arch === "arm64" ? "arm64" : "x64";
  const found = (existsSync(kits) ? readdirSync(kits) : [])
    .filter((name) => existsSync(join(kits, name, arch, "signtool.exe")))
    .sort((a, b) => a.localeCompare(b, "en", { numeric: true }))
    .pop();
  if (!found) throw new Error("signtool.exe is not in the Windows SDK folder; install the SDK or set KRYV_SIGNTOOL");
  return join(kits, found, arch, "signtool.exe");
}

export function sign(file, using = certificate()) {
  if (!using) throw new Error("no certificate to sign with");
  // Cargo keeps a hard link to its programs. Signing one in place would also sign the copy that a
  // later build without a certificate starts from.
  const copy = `${file}.signing.exe`;
  copyFileSync(file, copy);
  try {
    for (let attempt = 1; ; attempt++) {
      const { status, error, stdout, stderr } = spawnSync(signtool(), signArguments(using, copy), { encoding: "utf8" });
      if (error) throw new Error(`cannot run signtool: ${error.code}`);
      if (status === 0) break;
      // The timestamp servers fail now and then.
      if (attempt === ATTEMPTS) throw new Error(`signtool cannot sign ${basename(file)}: ${`${stdout}${stderr}`.trim()}`);
      Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 2000 * attempt);
    }
    renameSync(copy, file);
  } finally {
    rmSync(copy, { force: true });
  }
  console.log(`Signed ${basename(file)}`);
}

/** What Windows says about the signature of each file. */
export function signatures(files) {
  const script =
    "$ErrorActionPreference = 'Stop'; [Console]::OutputEncoding = [Text.Encoding]::UTF8; " +
    "ConvertTo-Json -Compress @($env:KRYV_FILES -split '\\|' | ForEach-Object { $s = Get-AuthenticodeSignature -LiteralPath $_; " +
    "@{ status = \"$($s.Status)\"; signer = $s.SignerCertificate.Thumbprint; subject = $s.SignerCertificate.Subject; " +
    "stamped = $null -ne $s.TimeStamperCertificate; original = [Diagnostics.FileVersionInfo]::GetVersionInfo($_).OriginalFilename } })";
  const env = { ...process.env, KRYV_FILES: files.join("|") };
  // PowerShell 7 leaves its own modules here, and Windows PowerShell cannot load them.
  delete env.PSModulePath;
  const shell = join(process.env.SystemRoot ?? "C:\\Windows", "System32", "WindowsPowerShell", "v1.0", "powershell.exe");
  return JSON.parse(execFileSync(shell, ["-NoProfile", "-NonInteractive", "-Command", script], { env, encoding: "utf8" }));
}

/** Says what is wrong with a signature, or nothing. */
export function problem({ status, signer, stamped }, { thumbprint, untrusted = false }) {
  if (status === "NotSigned") return "is not signed";
  if (status === "HashMismatch") return "changed after it was signed";
  if (!signer) return `has no valid signature (${status})`;
  if (thumbprint && signer !== thumbprint) return "is signed with another certificate";
  if (!stamped) return "has no timestamp";
  // Windows answers UnknownError for a chain that ends in a root that it does not trust.
  if (status !== "Valid" && !(untrusted && ["UnknownError", "NotTrusted"].includes(status))) {
    return `is signed with a certificate that Windows does not trust (${status})`;
  }
  return undefined;
}

/**
 * The installer of WebView2, which only counts if Windows trusts that Microsoft signed it as it is. Tauri
 * takes it from a folder where any program of the user can write, and Microsoft signs many others, so the
 * signed name counts too.
 */
export const isWebviewInstaller = ({ status, subject, original }) =>
  status === "Valid" &&
  /(?:^|, )O=Microsoft Corporation(?:,|$)/.test(subject ?? "") &&
  original?.trim().toLowerCase() === "microsoftedgeupdatesetup.exe";

/** Checks that an installer carries the one of WebView2, which it runs, and that Microsoft signed it. */
export function verifyWebview(installer) {
  const [path, bytes] = installer;
  const work = mkdtempSync(join(tmpdir(), "kryv-verify-"));
  try {
    const files = unpack(bytes)
      .flatMap(([, data]) => embedded(data))
      .filter(({ name }) => name === "program")
      .map(({ bytes: program }, i) => {
        const copy = join(work, `${i}.exe`);
        writeFileSync(copy, program);
        return copy;
      });
    const count = files.length ? signatures(files).filter(isWebviewInstaller).length : 0;
    if (count !== 1) throw new Error(`${basename(path)} has ${count} installers of WebView2 signed by Microsoft, and not one`);
    console.log(`${basename(path)}: the installer of WebView2 in it is signed by Microsoft`);
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
}

/**
 * Checks the given programs, and every program inside the installers, with the uninstaller. Throws if
 * one is not signed as it should.
 */
export function verify(programs, installers, using = certificate(), untrusted = process.env.KRYV_SIGN_ALLOW_UNTRUSTED === "1") {
  const work = mkdtempSync(join(tmpdir(), "kryv-verify-"));
  try {
    const files = [...programs, ...installers].map(([path]) => [basename(path), path]);
    for (const [path, bytes] of installers) {
      const inside = unpack(bytes).flatMap(([part, data]) => embedded(data).map((program) => [part, program]));
      if (!inside.some(([, { name }]) => name === "uninstaller")) throw new Error(`cannot find a signed uninstaller in ${basename(path)}`);
      // One that is not found would not be checked. The other one is the installer of WebView2.
      const count = inside.filter(([, { name }]) => name === "program").length;
      if (count !== programs.length + 1) throw new Error(`${basename(path)} has ${count} programs, and not ${programs.length + 1}`);
      for (const [part, { name, bytes: program }] of inside) {
        const copy = join(work, `${files.length}.${name === "library" ? "dll" : "exe"}`);
        writeFileSync(copy, program);
        files.push([`${basename(path)}, ${part} > ${name} of ${program.length} bytes`, copy]);
      }
    }
    const found = signatures(files.map(([, path]) => path));
    const thumbprint = using?.thumbprint ?? found[0].signer;
    let failed = 0;
    files.forEach(([name], i) => {
      // Only one is allowed; see `verifyWebview`.
      const isWebview = name.includes(" > program of ") && isWebviewInstaller(found[i]);
      const wrong = isWebview ? undefined : problem(found[i], { thumbprint, untrusted });
      if (wrong) failed++;
      console.log(`${wrong ? "FAIL" : "ok  "} ${name} ${wrong ?? `is signed and timestamped (${found[i].status})`}`);
    });
    if (failed) throw new Error(`${failed} of ${files.length} programs are not signed as they should`);
    console.log(`All ${files.length} programs are signed, by ${found[0].subject} or, the installer of WebView2, by Microsoft.`);
    if (found.some(({ status }) => status !== "Valid")) {
      console.log("Windows does not trust this certificate, so this build is only a test. Do not publish it.");
    }
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
}

if (import.meta.main) {
  try {
    sign(process.argv[2]);
  } catch (error) {
    console.error(error.message);
    process.exit(1);
  }
}
