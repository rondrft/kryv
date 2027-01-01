// What ends inside the programs, from the lock files.

import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, realpathSync } from "node:fs";
import { dirname, join, resolve } from "node:path";

export const root = resolve(import.meta.dirname, "../..");
/** The system and the processor of this computer, which are the ones that it builds for. */
export const platform = (() => {
  const arch = { x64: "x86_64", arm64: "aarch64" }[process.arch];
  const systems = {
    win32: { name: "windows", triple: `${arch}-pc-windows-msvc`, suffix: ".exe" },
    linux: { name: "linux", triple: `${arch}-unknown-linux-gnu`, suffix: "" },
    darwin: { name: "macos", triple: `${arch}-apple-darwin`, suffix: "" },
  };
  const system = systems[process.platform];
  if (!arch || !system) throw new Error("Kryv is not built for this computer");
  return { ...system, label: `${system.name}-${process.arch}` };
})();
const PROGRAMS = ["kryv-app", "kryv-cli"];
/** The compiler puts parts of it in the interface, although it is only a tool in `package.json`. */
const COMPILER = "svelte";

const LICENSE_FILE = /^(?:licen[sc]e|copying|copyright|notice|unlicense|ofl)/i;

const output = (program, ...args) =>
  execFileSync(program, args, { cwd: root, encoding: "utf8", maxBuffer: 1 << 28 });

/** Crates in the programs, and what each one uses. What only runs while building is not in them. */
export function crates() {
  const metadata = JSON.parse(
    output("cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", platform.triple),
  );
  const packages = new Map(metadata.packages.map((it) => [it.id, it]));
  const nodes = new Map(metadata.resolve.nodes.map((it) => [it.id, it]));
  const checksums = new Map(
    [...readFileSync(join(root, "Cargo.lock"), "utf8").matchAll(
      /name = "([^"]+)"\r?\nversion = "([^"]+)"\r?\nsource = "[^"]+"\r?\nchecksum = "([0-9a-f]{64})"/g,
    )].map(([, name, version, checksum]) => [`${name}@${version}`, checksum]),
  );
  const found = new Map();
  const visit = (id) => {
    if (found.has(id)) return;
    const { name, version, license, authors, repository, source, manifest_path } = packages.get(id);
    const uses = nodes.get(id).deps.filter((it) => it.dep_kinds.some(({ kind }) => kind === null)).map((it) => it.pkg);
    found.set(id, {
      name,
      version,
      license: license?.replaceAll("/", " OR ").replace(/ {2,}/g, " "),
      authors,
      repository,
      isOurs: source === null,
      checksum: checksums.get(`${name}@${version}`),
      folder: dirname(manifest_path),
      uses,
    });
    uses.forEach(visit);
  };
  const members = metadata.workspace_members.filter((id) => PROGRAMS.includes(packages.get(id).name));
  if (members.length !== PROGRAMS.length) throw new Error("cannot find the programs in the workspace");
  members.forEach(visit);
  return found;
}

/** Packages in the interface. */
export function modules() {
  const modulesFolder = join(root, "ui", "node_modules");
  const { dependencies } = JSON.parse(readFileSync(join(root, "ui", "package.json"), "utf8"));
  const found = new Map();
  const visit = (name, from) => {
    // pnpm keeps what a package uses next to it, and not inside.
    const folder = [join(from, "node_modules", name), join(from, "..", name), join(from, "..", "..", name)].find((it) =>
      existsSync(join(it, "package.json")),
    );
    if (!folder) throw new Error(`cannot find ${name}; run pnpm install`);
    const real = JSON.parse(readFileSync(join(folder, "package.json"), "utf8"));
    const key = `${real.name}@${real.version}`;
    if (found.has(key)) return;
    found.set(key, {
      name: real.name,
      version: real.version,
      license: real.license,
      authors: [real.author?.name ?? real.author].filter(Boolean),
      repository: real.repository?.url ?? real.repository,
      folder,
    });
    Object.keys(real.dependencies ?? {}).forEach((it) => visit(it, realpathSync(folder)));
  };
  for (const name of [...Object.keys(dependencies), COMPILER]) visit(name, join(modulesFolder, ".."));
  return found;
}

/** The texts that a package carries about its license. If it lets choose, Kryv takes the one of MIT. */
export function licenseTexts({ folder, license }) {
  const files = readdirSync(folder, { withFileTypes: true }).filter((it) => it.isFile() && LICENSE_FILE.test(it.name));
  const mit = files.filter((it) => /\bmit\b/i.test(it.name));
  return (/\bMIT OR\b|\bOR MIT\b/.test(license) && mit.length ? mit : files)
    .map((it) => readFileSync(join(folder, it.name), "utf8").replace(/\r\n?/g, "\n").trim())
    .filter(Boolean);
}
