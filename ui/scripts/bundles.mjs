// Takes apart the packages of Linux and macOS, to search in what they carry.

import { execFileSync } from "node:child_process";
import { lstatSync, mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, relative } from "node:path";

/** Each one writes the contents of a package in an empty folder. */
const TOOLS = {
  ".deb": (path, folder) => execFileSync("dpkg-deb", ["--raw-extract", path, folder]),
  ".AppImage": (path, folder) => execFileSync(path, ["--appimage-extract"], { cwd: folder, stdio: "ignore" }),
  ".dmg": (path, folder) => {
    const disk = mkdtempSync(join(tmpdir(), "kryv-disk-"));
    execFileSync("hdiutil", ["attach", path, "-readonly", "-nobrowse", "-mountpoint", disk], { stdio: "ignore" });
    try {
      execFileSync("cp", ["-R", join(disk, "Kryv.app"), folder]);
    } finally {
      execFileSync("hdiutil", ["detach", disk], { stdio: "ignore" });
    }
  },
};

/** The files of a package, without following its links. */
function filesIn(folder) {
  return readdirSync(folder).flatMap((name) => {
    const path = join(folder, name);
    const info = lstatSync(path);
    if (info.isDirectory()) return filesIn(path);
    return info.isFile() ? [path] : [];
  });
}

/** Returns what a package carries. It has to carry the program, or a search in it would prove nothing. */
export function unpackPackage(path, programs) {
  const open = Object.entries(TOOLS).find(([ending]) => path.endsWith(ending))?.[1];
  if (!open) throw new Error(`cannot open ${path}`);
  const folder = mkdtempSync(join(tmpdir(), "kryv-package-"));
  try {
    open(path, folder);
    const parts = filesIn(folder).map((file) => [relative(folder, file), readFileSync(file)]);
    const [app] = programs;
    const sample = app[1].subarray(app[1].length >> 1).subarray(0, 65536);
    if (!parts.some(([, bytes]) => bytes.includes(sample))) throw new Error(`cannot find ${app[0]} in ${path}`);
    return parts;
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
}
