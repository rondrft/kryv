import { flushSync } from "svelte";
import { MediaQuery } from "svelte/reactivity";
import { api, type Appearance } from "./api";
import { transition } from "./motion";
import { vault } from "./vault.svelte";

declare global {
  interface Window {
    /** Written by the application before the page loads. */
    kryvAppearance?: Appearance & {
      isSupported: boolean;
      system: "windows" | "linux" | "macos";
      hidesSecrets: boolean;
    };
  }
}

const initial = window.kryvAppearance;

/** What the system under the window is, and whether it can keep the window out of screenshots. */
export const system = {
  isWindows: (initial?.system ?? "windows") === "windows",
  hidesSecrets: initial?.hidesSecrets ?? true,
};

let current = $state.raw<Appearance>({
  theme: initial?.theme ?? null,
  translucent: initial?.translucent ?? false,
  material: initial?.material ?? "acrylic",
});

const NO_TRANSPARENCY = "(prefers-reduced-transparency: reduce)";
const noTransparency = new MediaQuery(NO_TRANSPARENCY, false);

const prefersDark = new MediaQuery("(prefers-color-scheme: dark)", true);

matchMedia("(prefers-color-scheme: dark)").addEventListener("change", applyAppearance);
// The page learns that the system setting changed, and the window does not.
matchMedia(NO_TRANSPARENCY).addEventListener("change", () => save(current));

export const appearance = {
  get current() {
    return current;
  },
  /** Whether the text is light, which the system decides if the user did not. */
  get isDark(): boolean {
    return current.theme === null ? prefersDark.current : current.theme === "dark";
  },
  /** Why the window cannot be translucent, if it cannot. */
  get obstacle(): "system" | "setting" | null {
    if (!initial?.isSupported) return "system";
    return noTransparency.current ? "setting" : null;
  },
};

export function applyAppearance() {
  const root = document.documentElement;
  root.dataset.theme = appearance.isDark ? "dark" : "light";
  root.classList.toggle("glass", current.translucent && initial?.isSupported === true);
}

export function setAppearance(change: Partial<Appearance>) {
  const next = { ...current, ...change };
  transition(() => {
    current = next;
    applyAppearance();
    flushSync();
  });
  save(next);
}

function save(next: Appearance) {
  void vault.attempt(() => api.setAppearance(next));
}
