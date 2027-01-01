// Writes the licenses of everything that is inside the programs, which most of them ask for.
//
//   node scripts/notices.mjs FILE

import { writeFileSync } from "node:fs";

import { crates, licenseTexts, modules, platform } from "./packages.mjs";

const MIT = (holders) => `MIT License

Copyright (c) ${holders}

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated
documentation files (the "Software"), to deal in the Software without restriction, including without limitation the
rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit
persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the
Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE
WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR
COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.`;

/** What only the packages of each system carry. */
const PACKAGES = {
  windows: `
- The installer is made with NSIS, zlib/libpng license, https://nsis.sourceforge.io, and carries the installer of
  Microsoft Edge WebView2, which belongs to Microsoft and has its own terms.`,
  linux: `
- The AppImage starts with the runtime of AppImage, MIT, https://github.com/AppImage/type2-runtime, and carries
  libraries of Ubuntu 22.04 without changes, so that it works in systems that do not have them. Among them are WebKitGTK,
  GTK, GLib and libsoup, under the LGPL 2.0 or 2.1 or any later version, and OpenSSL, under Apache-2.0. They are separate files, so
  you can replace them: start the AppImage with --appimage-extract. The license of each one is in usr/share/doc
  inside it, and its source is in https://packages.ubuntu.com/source/jammy/
- The deb package carries none of them, and uses the ones of the system.`,
  macos: "",
};

/** What no lock file names. */
const OTHERS = `Kryv also contains:

- The standard library of Rust, MIT OR Apache-2.0, https://www.rust-lang.org
- SQLite, in the public domain, https://sqlite.org${PACKAGES[platform.name]}`;

const authorsOf = ({ authors, name }) => authors.map((it) => it.replace(/ *<[^>]*>/, "")).join(", ") || `the authors of ${name}`;

/** Joins the packages that have the same text. Fails if one has no license. */
export function notices(packages, textsOf = licenseTexts) {
  const texts = new Map(packages.map((it) => [it, textsOf(it)]));
  const missing = packages.filter((it) => !it.license);
  if (missing.length) throw new Error(`without a license: ${missing.map((it) => it.name).join(", ")}`);
  for (const it of packages) {
    if (texts.get(it).length) continue;
    // Some packages forget the file. These licenses have one text, apart from the names in the one of MIT.
    const same = packages.find((other) => other.license === it.license && texts.get(other).length === 1);
    if (it.license === "MIT") texts.set(it, [MIT(authorsOf(it))]);
    else if (same) texts.set(it, texts.get(same));
    else throw new Error(`${it.name} does not carry the text of ${it.license}`);
  }
  const groups = new Map();
  for (const it of packages) {
    const text = texts.get(it).join("\n\n");
    const words = text.replace(/\s+/g, " ");
    groups.set(words, { text, users: [...(groups.get(words)?.users ?? []), it] });
  }
  const line = "-".repeat(80);
  const sections = [...groups.values()].map(({ text, users }) => {
    const names = users.map(({ name, version, license, repository }) => {
      const address = repository?.replace(/^git\+/, "").replace(/\.git$/, "");
      return `${name} ${version} (${license})${address ? ` ${address}` : ""}`;
    });
    return `${line}\n${names.join("\n")}\n\n${text}`;
  });
  return `Third-party notices\n\nKryv is MIT OR Apache-2.0. It contains the software below, under the license of each one.\n\n${OTHERS}\n\n${sections.join("\n\n")}\n`;
}

export function writeNotices(file) {
  const byName = (a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : a.version < b.version ? -1 : 1);
  const packages = [...crates().values()].filter((it) => !it.isOurs).concat([...modules().values()]);
  writeFileSync(file, notices(packages.sort(byName)));
  return packages.length;
}

if (import.meta.main) {
  const [file] = process.argv.slice(2);
  if (!file) throw new Error("say where to write the notices");
  console.log(`Wrote the licenses of ${writeNotices(file)} packages.`);
}
