import { listen } from "@tauri-apps/api/event";
import { api, asFailure, type Detection, type Failure, type Project } from "./api";

export type Screen =
  | { name: "loading" | "create" | "unlock" | "projects" | "security" }
  | { name: "recoveryKey"; key: string }
  | { name: "detail"; project: string }
  | { name: "restore"; step: "backup" | "match"; isFresh: boolean };

/** Activity closer together than this renews the session once. */
const TOUCH_INTERVAL = 30_000;

class Vault {
  screen = $state.raw<Screen>({ name: "loading" });
  projects = $state.raw<Project[]>([]);
  detections = $state.raw<Detection[]>([]);
  notice = $state.raw<{ text: string; isError: boolean } | null>(null);
  /** When the vault locks itself, on the clock of `performance.now()`. */
  deadline = $state(0);
  /** The recovery key has just been used, so the password can be replaced without it. */
  canResetPassword = $state(false);
  /** Grows when the folders change, for the screens that show them. */
  version = $state(0);

  #touchedAt = 0;
  #noticeTimer = 0;

  get isOpen() {
    const { name } = this.screen;
    return (
      name === "projects" ||
      name === "detail" ||
      name === "security" ||
      (this.screen.name === "restore" && this.screen.step === "match")
    );
  }

  async start() {
    await Promise.all([
      listen("vault-locked", () => this.locked()),
      listen("projects-changed", () => this.refresh()),
      listen("detection", () => this.refresh()),
    ]);
    for (const type of ["pointerdown", "keydown", "wheel"]) {
      addEventListener(type, () => this.#touch(), { passive: true });
    }
    document.addEventListener("visibilitychange", () => {
      if (!document.hidden) void this.check();
    });
    addEventListener("focus", () => void this.check());
    await this.check();
  }

  /** Asks whether the vault is still unlocked, which another program may have changed. */
  async check() {
    const state = await this.attempt(() => api.vaultState());
    if (!state) return;
    document.documentElement.classList.toggle("glass", state.glass);
    if (state.unlocked) {
      this.deadline = performance.now() + state.remaining * 1000;
      if (this.screen.name === "loading" || this.screen.name === "unlock") {
        this.screen = { name: "projects" };
      }
      if (this.isOpen) await this.refresh();
    } else if (this.isOpen || this.screen.name === "loading") {
      this.locked();
      if (!state.exists) this.screen = { name: "create" };
    }
  }

  async refresh() {
    if (!this.isOpen || document.hidden) return;
    await this.attempt(async () => {
      [this.projects, this.detections] = await Promise.all([api.listProjects(), api.detections()]);
      this.version += 1;
    });
  }

  async unlocked(next: Screen = { name: "projects" }) {
    this.screen = next;
    await this.check();
  }

  async lock() {
    await this.attempt(() => api.lock());
    this.locked();
  }

  locked() {
    this.projects = [];
    this.detections = [];
    this.notice = null;
    this.canResetPassword = false;
    this.screen = { name: "unlock" };
  }

  say(text: string, isError = false) {
    clearTimeout(this.#noticeTimer);
    this.notice = { text, isError };
    this.#noticeTimer = window.setTimeout(() => (this.notice = null), isError ? 8000 : 4000);
  }

  /** Runs something and reports its failure, unless `handle` takes care of it. */
  async attempt<T>(
    action: () => Promise<T>,
    handle: (failure: Failure) => boolean = () => false,
  ): Promise<T | undefined> {
    try {
      return await action();
    } catch (error) {
      const failure = asFailure(error);
      if (handle(failure)) return undefined;
      if (failure.kind === "locked") {
        this.locked();
      } else {
        const text = [failure.message, ...failure.details].join(" · ");
        this.say(text.charAt(0).toUpperCase() + text.slice(1), true);
      }
      return undefined;
    }
  }

  #touch() {
    const now = performance.now();
    const isUrgent = this.deadline - now < 60_000;
    if (!this.isOpen || now - this.#touchedAt < (isUrgent ? 1000 : TOUCH_INTERVAL)) return;
    this.#touchedAt = now;
    void this.attempt(async () => {
      this.deadline = performance.now() + (await api.touch()) * 1000;
    });
  }
}

export const vault = new Vault();
