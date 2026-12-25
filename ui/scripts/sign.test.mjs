import { fileURLToPath } from "node:url";

import { expect, test } from "vitest";

import { embedded } from "./nsis.mjs";
import { certificate, isWebviewInstaller, problem, signArguments } from "./sign.mjs";

const THUMBPRINT = "0123456789ABCDEF0123456789ABCDEF01234567";
const here = fileURLToPath(import.meta.url);

test("builds without a certificate", () => {
  expect(certificate({})).toBeUndefined();
  expect(certificate({ KRYV_SIGN_PFX: "", KRYV_SIGN_THUMBPRINT: "" })).toBeUndefined();
});

test("takes a certificate from the store or from a file", () => {
  // Windows shows thumbprints with spaces, and copies an invisible mark before them.
  expect(certificate({ KRYV_SIGN_THUMBPRINT: `\u200e${THUMBPRINT.toLowerCase().replace(/../g, "$& ")}` })).toMatchObject({
    thumbprint: THUMBPRINT,
  });
  expect(certificate({ KRYV_SIGN_PFX: here, KRYV_SIGN_TIMESTAMP_URL: "http://stamp.example" })).toEqual({
    pfx: here,
    password: "",
    timestamp: "http://stamp.example",
  });
});

test("refuses a configuration that is not complete", () => {
  expect(() => certificate({ KRYV_SIGN_THUMBPRINT: "1234" })).toThrow("40 digits");
  expect(() => certificate({ KRYV_SIGN_PFX: `${here}.missing` })).toThrow("not a file");
  expect(() => certificate({ KRYV_SIGN_PFX_PASSWORD: "fake" })).toThrow("KRYV_SIGN_PFX is not");
  expect(() => certificate({ KRYV_SIGN_TIMESTAMP_URL: "http://stamp.example" })).toThrow("no certificate");
  expect(() => certificate({ KRYV_SIGN_PFX: here, KRYV_SIGN_THUMBPRINT: THUMBPRINT })).toThrow("not both");
});

test("always asks for SHA-256 and a timestamp", () => {
  const common = ["sign", "/q", "/fd", "SHA256", "/tr", "http://t", "/td", "SHA256"];
  expect(signArguments({ thumbprint: THUMBPRINT, timestamp: "http://t" }, "a.exe")).toEqual([
    ...common, "/sha1", THUMBPRINT, "a.exe",
  ]);
  expect(signArguments({ pfx: "c.pfx", password: "fake", timestamp: "http://t" }, "a.exe")).toEqual([
    ...common, "/f", "c.pfx", "/p", "fake", "a.exe",
  ]);
});

test("accepts only a trusted signature of the right certificate with a timestamp", () => {
  const good = { status: "Valid", signer: THUMBPRINT, stamped: true };
  const using = { thumbprint: THUMBPRINT };
  expect(problem(good, using)).toBeUndefined();
  expect(problem({ status: "NotSigned", signer: null, stamped: false }, using)).toContain("not signed");
  expect(problem({ ...good, status: "HashMismatch" }, { ...using, untrusted: true })).toContain("changed");
  expect(problem({ ...good, signer: "F".repeat(40) }, using)).toContain("another certificate");
  expect(problem({ ...good, stamped: false }, using)).toContain("timestamp");
  expect(problem({ ...good, status: "UnknownError" }, using)).toContain("does not trust");
  expect(problem({ ...good, status: "UnknownError" }, { ...using, untrusted: true })).toBeUndefined();
});

test("finds the programs in the data of an installer", () => {
  const program = (flags) => {
    const bytes = Buffer.alloc(300);
    bytes.write("MZ");
    bytes.writeUInt32LE(64, 60);
    bytes.write("PE", 64);
    bytes.writeUInt16LE(flags, 64 + 22);
    const size = Buffer.alloc(4);
    size.writeUInt32LE(bytes.length);
    return Buffer.concat([size, bytes]);
  };
  const data = Buffer.concat([Buffer.from("MZ in a text, "), program(0x22), Buffer.from("...."), program(0x2022)]);
  expect(embedded(data).map(({ name, bytes }) => [name, bytes.length])).toEqual([["program", 300], ["library", 300]]);
});

test("only takes the installer of WebView2, with a valid signature of Microsoft", () => {
  const good = {
    status: "Valid",
    subject: "CN=Microsoft Corporation, O=Microsoft Corporation, L=Redmond, S=Washington, C=US",
    original: "MicrosoftEdgeUpdateSetup.exe",
  };
  expect(isWebviewInstaller(good)).toBe(true);
  expect(isWebviewInstaller({ ...good, status: "HashMismatch" })).toBe(false);
  expect(isWebviewInstaller({ ...good, status: "UnknownError" })).toBe(false);
  expect(isWebviewInstaller({ ...good, subject: "CN=O=Microsoft Corporation Tools, O=Somebody" })).toBe(false);
  expect(isWebviewInstaller({ ...good, original: "signtool.exe" })).toBe(false);
  expect(isWebviewInstaller({ ...good, original: null })).toBe(false);
  expect(isWebviewInstaller({ status: "NotSigned", subject: null, original: null })).toBe(false);
});
