import { existsSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { chromium, type Browser } from "playwright-core";

/** The commands of Linux. The application uses WebKit there, which these tests do not replace. */
const COMMANDS = ["microsoft-edge", "google-chrome", "chromium"].map((name) => `/usr/bin/${name}`);

/** Edge has the engine that Windows gives to the application. The parts of WebView2 include it. */
function findBrowser(): string {
  const { KRYV_BROWSER: chosen } = process.env;
  if (chosen) return chosen;
  const root = join(process.env["ProgramFiles(x86)"] ?? "C:/Program Files (x86)", "Microsoft");
  const core = join(root, "EdgeCore");
  const versions = existsSync(core) ? readdirSync(core).filter((name) => /^[\d.]+$/.test(name)) : [];
  versions.sort((a, b) => b.localeCompare(a, "en", { numeric: true }));
  const found = [
    join(root, "Edge/Application/msedge.exe"),
    ...versions.map((version) => join(core, version, "msedge.exe")),
    ...COMMANDS,
  ].find(existsSync);
  if (!found) throw new Error("no browser is here. Set KRYV_BROWSER to one based on Chromium");
  return found;
}

export function launch(): Promise<Browser> {
  return chromium.launch({ executablePath: findBrowser() });
}
