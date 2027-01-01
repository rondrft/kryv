// Looks in the finished programs for what tells who built them, and where.

import { unpack } from "./nsis.mjs";

/** The home folder of any user, also one that this computer does not have. */
const HOMES = /(?:[a-z]:\/(?:users|documents and settings)|\/(?:home|users))\/[\w.~-]+/gi;

/**
 * What others built says where they did it: the icons inside the GTK library of the AppImage, and the plugin of
 * GStreamer that Tauri adds to every deb. Kryv uses no crate of GStreamer, so those paths are never its own, also
 * when the computer that builds has the same home folder, as the ones of GitHub do.
 */
const OTHERS = /^\/home\/(?:sam\/dev\/RESOURCES\/gn|jimmac\/Projects\/gtk\/|runner\/\.cargo\/registry\/src\/[^/]+\/gstrea)/;

/** zxcvbn carries lists of common passwords and names, separated by commas, with all kinds of words. */
const WORD_LIST = /^[^,]*(?:,[a-z0-9]+){4,}(?:,[^,]*)?$/;

/** What Windows calls these rights, in the texts of the installer. */
const RIGHTS = /^administrator rights/i;

const flat = (text) => text.replace(/[\\/]+/g, "/");
const literal = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
const printable = (text) => text.replace(/[^\x20-\x7e]+/g, "|");

/**
 * Finds the folders of the computer, any home folder and the given words, as UTF-8 and as UTF-16,
 * with one or two separators of either kind.
 */
export function search(bytes, { folders = [], words = [] }) {
  // A folder such as /tmp or /src tells nothing, and is in the libraries of any Linux.
  const telling = folders.map(flat).filter((folder) => !/^\/[^/]*\/?$/.test(folder));
  const paths = telling.map((folder) => new RegExp(literal(folder), "gi"));
  const names = words.map((word) => new RegExp(literal(word), "gi"));
  const hits = [];
  for (const [encoding, raw] of [
    ["UTF-8", bytes.toString("latin1")],
    ["UTF-16", bytes.toString("utf16le")],
    ["UTF-16", bytes.subarray(1).toString("utf16le")],
  ]) {
    const text = flat(raw);
    const report = (match) =>
      hits.push({
        found: match[0],
        encoding,
        context: printable(text.slice(Math.max(0, match.index - 40), match.index + match[0].length + 60)),
      });
    for (const pattern of [HOMES, ...paths]) {
      for (const match of text.matchAll(pattern)) {
        if (!OTHERS.test(text.slice(match.index, match.index + 90))) report(match);
      }
    }
    for (const pattern of names) {
      for (const match of text.matchAll(pattern)) {
        const around = text.slice(Math.max(0, match.index - 40), match.index + match[0].length + 40);
        if (!WORD_LIST.test(around) && !RIGHTS.test(text.slice(match.index, match.index + 20))) report(match);
      }
    }
  }
  return hits;
}

/** Unpacks an installer. It has to carry the programs, or a search in it would prove nothing. */
export function contents(installer, programs) {
  const parts = unpack(installer);
  for (const [name, program] of programs) {
    const middle = program.length >> 1;
    const sample = program.subarray(middle, middle + 65536);
    if (!parts.some(([, bytes]) => bytes.includes(sample))) {
      throw new Error(`cannot find ${name} in the installer`);
    }
  }
  return parts;
}
