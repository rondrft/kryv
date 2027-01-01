// Writes what the programs are made of, in the format of CycloneDX.
//
//   node scripts/sbom.mjs FOLDER

import { execSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { crates, platform, root } from "./packages.mjs";

const purl = ({ name, version }) => `pkg:cargo/${name}@${version}`;

/** The crates of the programs, for a build of the given moment. */
export function rustSbom(packages, version, timestamp) {
  const reference = (id) => purl(packages.get(id));
  const main = { type: "application", name: "kryv", version, "bom-ref": "kryv" };
  const programs = [...packages].filter(([, it]) => it.name === "kryv-app" || it.name === "kryv-cli");
  const sorted = [...packages].sort(([, a], [, b]) => (purl(a) < purl(b) ? -1 : 1));
  return {
    $schema: "http://cyclonedx.org/schema/bom-1.6.schema.json",
    bomFormat: "CycloneDX",
    specVersion: "1.6",
    version: 1,
    metadata: { timestamp, component: main },
    components: sorted.map(([, it]) => ({
      type: "library",
      name: it.name,
      version: it.version,
      purl: purl(it),
      "bom-ref": purl(it),
      ...(it.license && { licenses: [{ expression: it.license }] }),
      ...(it.checksum && { hashes: [{ alg: "SHA-256", content: it.checksum }] }),
      ...(it.repository && { externalReferences: [{ type: "vcs", url: it.repository }] }),
    })),
    dependencies: [
      { ref: "kryv", dependsOn: programs.map(([id]) => reference(id)) },
      ...sorted.map(([id, it]) => ({ ref: reference(id), dependsOn: [...new Set(it.uses.map(reference))].sort() })),
    ],
  };
}

/** The list of pnpm changes each time, so what is only of that moment goes away. */
export function steady(sbom, timestamp) {
  const { serialNumber: _, ...rest } = sbom;
  return { ...rest, metadata: { ...rest.metadata, timestamp } };
}

export function writeSboms(folder, version, timestamp) {
  const write = (name, sbom) => writeFileSync(join(folder, name), `${JSON.stringify(sbom, null, 2)}\n`);
  write(`kryv-${version}-rust-${platform.label}.cdx.json`, rustSbom(crates(), version, timestamp));
  const pnpm = execSync("pnpm sbom --sbom-format cyclonedx --sbom-spec-version 1.6", {
    cwd: join(root, "ui"),
    encoding: "utf8",
    maxBuffer: 1 << 28,
  });
  write(`kryv-${version}-interface-${platform.label}.cdx.json`, steady(JSON.parse(pnpm), timestamp));
}

if (import.meta.main) {
  const [folder] = process.argv.slice(2);
  if (!folder) throw new Error("say where to write the lists");
  const { version } = JSON.parse(readFileSync(join(root, "ui", "package.json"), "utf8"));
  writeSboms(folder, version, new Date(0).toISOString());
}
