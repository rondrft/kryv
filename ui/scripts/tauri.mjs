// Runs the Tauri CLI. A release build gets no path of this computer.
//
//   node scripts/tauri.mjs ARGUMENTS...   the same arguments as `tauri`
//   node scripts/tauri.mjs --command      builds the `kryv` command, for the installer

import { execFileSync, spawnSync } from "node:child_process";
import { homedir } from "node:os";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dirname, "../..");
const cargoHome = process.env.CARGO_HOME ?? join(homedir(), ".cargo");
const output = (program, ...args) => execFileSync(program, args, { cwd: root, encoding: "utf8" }).trim();

function run(program, args, cwd) {
  const { status, error } = spawnSync(program, args, { cwd, stdio: "inherit" });
  if (error) throw error;
  if (status !== 0) process.exit(status ?? 1);
}

/** Cargo cannot expand these folders in `.cargo/config.toml`, and adds this to the flags there. */
function remap() {
  const flags = [
    [root, "/kryv"],
    [cargoHome, "/cargo"],
    [output("rustc", "--print", "sysroot"), "/rust"],
  ].map(([from, to]) => `--remap-path-prefix=${from}=${to}`);
  return ["--config", `target.'cfg(all())'.rustflags=${JSON.stringify(flags)}`];
}

const args = process.argv.slice(2);
if (args[0] === "--command") {
  run("cargo", ["build", "--release", "--locked", "-p", "kryv-cli", ...remap()], root);
} else {
  const release = args[0] === "build" && !args.some((arg) => ["--debug", "-d", "--help", "-h"].includes(arg));
  if (release) {
    if (!args.includes("--")) args.push("--");
    args.push(...remap());
  }
  run(process.execPath, [join(root, "ui/node_modules/@tauri-apps/cli/tauri.js"), ...args], join(root, "app"));
}
