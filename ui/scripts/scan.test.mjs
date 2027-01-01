import { expect, test } from "vitest";

import { contents, search } from "./scan.mjs";

const found = (text, forbidden = {}, encoding = "utf8") =>
  search(Buffer.from(text, encoding), forbidden).map((hit) => hit.found);

test("finds a home folder with any separator and encoding", () => {
  expect(found("panicked at C:\\Users\\someone\\.cargo\\registry")).toEqual(["C:/Users/someone"]);
  expect(found('"c:\\\\users\\\\someone\\\\x"')).toEqual(["c:/users/someone"]);
  expect(found("at /home/someone/.cargo")).toEqual(["/home/someone"]);
  expect(found('"/home/jimmac/Projects/gtk/gtk/theme/check.svg"')).toEqual([]);
  expect(found("at /home/jimmac/.cargo")).toEqual(["/home/jimmac"]);
  expect(found("at /home/runner/.cargo/registry/src/index.crates.io-1/serde-1.0/src/lib.rs")).toEqual(["/home/runner"]);
  expect(found("C:\\Users\\someone", {}, "utf16le")).toEqual(["C:/Users/someone"]);
  expect(found("\0C\0:\0\\\0U\0s\0e\0r\0s\0\\\0s\0o\0m\0e\0o\0n\0e\0")).toEqual(["C:/Users/someone"]);
});

test("finds the given folders", () => {
  expect(found("at D:/a/Kryv/app/src", { folders: ["d:\\a\\kryv"] })).toEqual(["D:/a/Kryv"]);
  // The first one is in many libraries of Linux, and tells nothing about the computer.
  expect(found("../src/a.h /srv/kryv/a.rs", { folders: ["/src", "/srv/kryv"] })).toEqual(["/srv/kryv"]);
});

test("accepts what others built in a folder with the same name", () => {
  const forbidden = { folders: ["/home/runner/work/kryv/kryv", "/home/runner/.cargo", "/home/runner"] };
  const crates = "/home/runner/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f";
  expect(found(`at ${crates}/gstreamer-0.23.7/src/element.rs`, forbidden)).toEqual([]);
  const home = ["/home/runner", "/home/runner"];
  expect(found(`at ${crates}/serde-1.0.0/src/lib.rs`, forbidden).sort()).toEqual([...home, "/home/runner/.cargo"]);
  expect(found("at /home/runner/work/kryv/kryv/app/src/lib.rs", forbidden).sort()).toEqual([
    ...home,
    "/home/runner/work/kryv/kryv",
  ]);
});

test("accepts the paths that a clean build has", () => {
  expect(found("/cargo\\registry\\src\\x-1.0.0\\src\\lib.rs /rustc/0123/library/core\\src\\fmt\\mod.rs")).toEqual([]);
  expect(found("C:\\Program Files")).toEqual([]);
});

test("finds a word, except in the password lists and in the name of the rights", () => {
  const forbidden = { words: ["administrator"] };
  expect(found("built by Administrator", forbidden)).toEqual(["Administrator"]);
  expect(found("one,administrator,two", forbidden)).toEqual(["administrator"]);
  expect(found("findings,governed,manitoba,administrator,vital,integral,confusion", forbidden)).toEqual([]);
  expect(found("Installed without administrator rights.", forbidden)).toEqual([]);
});

/** An installer that carries a text with a folder in it, made with `xz --format=lzma`. */
const INSTALLER = Buffer.concat([
  Buffer.from("MZ and the program that unpacks"),
  Buffer.from("efbeadde4e756c6c736f6674496e7374", "hex"),
  Buffer.alloc(8),
  Buffer.from("XQAAgAAAJZyLJ4jLM+cx15RZXuHXKVNlfYe4nJZww4TN6LjjaXrdfCcTQMymxHEWArSJCf/11wAA", "base64"),
]);

test("looks inside an installer", () => {
  expect(search(INSTALLER, {})).toEqual([]);
  const [[, bytes]] = contents(INSTALLER, [["program", Buffer.from("abcdefgh".repeat(50))]]);
  expect(bytes.toString()).toBe(`${"Kryv ".repeat(40)}C:\\Users\\someone\\x ${"abcdefgh".repeat(50)}end`);
  expect(search(bytes, {})).toHaveLength(1);
});

test("refuses an installer that it cannot read", () => {
  expect(() => contents(INSTALLER, [["kryv.exe", Buffer.from("something else")]])).toThrow("kryv.exe");
  expect(() => contents(Buffer.from("MZ"), [["kryv.exe", Buffer.from("x")]])).toThrow("kryv.exe");
});
