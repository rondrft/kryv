import { flushSync } from "svelte";
import { listen } from "@tauri-apps/api/event";
import { api, asFailure, type Account, type Detection, type Failure, type Project } from "./api";
import { transition } from "./motion";

/** Why the vault file cannot be opened at all. */
type Refusal = "newerVault" | "notAVault";

export type Screen =
  | { name: "loading" | "create" | "unlock" | Refusal | "projects" | "security" | "signIn" }
  /** `isKeySaved` goes on with the change of the vault key. */
  | { name: "account"; isKeySaved?: boolean }
  | { name: "newKey"; secretKey: string; recoveryKey: string }
  | { name: "recoveryKey"; key: string }
  | { name: "secretKey"; key: string; next: Screen }
  | { name: "detail"; project: string }
  | { name: "restore"; step: "backup" | "match"; isFresh: boolean };

/** Activity closer together than this renews the session once. */
const TOUCH_INTERVAL = 30_000;

/** A long message needs longer to be read. */
export function noticeTime(text: string, isError: boolean): number {
  return Math.max(isError ? 8000 : 4000, text.length * 70);
}

class Vault {
  /** What the page shows, which follows `screen` with a transition. */
  shown = $state.raw<Screen>({ name: "loading" });
  /** Hides every revealed value at once, before any transition starts. */
  isConcealed = $state(false);
  projects = $state.raw<Project[]>([]);
  detections = $state.raw<Detection[]>([]);
  account = $state.raw<Account | null>(null);
  notice = $state.raw<{ text: string; isError: boolean } | null>(null);
  /** When the vault locks itself, on the clock of `performance.now()`. */
  deadline = $state(0);
  /** The recovery key has just been used, so the password can be replaced without it. */
  canResetPassword = $state(false);
  /** The project that the user opened last, where the focus goes on the way back. */
  lastProject = $state("");
  /** Grows when the folders change, for the screens that show them. */
  version = $state(0);

  #screen: Screen = { name: "loading" };
  #touchedAt = 0;
  #noticeTimer = 0;

  get screen() {
    return this.#screen;
  }

  set screen(next) {
    this.#show(next);
  }

  get isOpen() {
    const { name } = this.screen;
    return (
      name === "projects" ||
      name === "detail" ||
      name === "security" ||
      name === "account" ||
      name === "secretKey" ||
      name === "newKey" ||
      (this.screen.name === "restore" && this.screen.step === "match")
    );
  }

  async start() {
    await Promise.all([
      listen("vault-locked", () => this.locked()),
      listen("projects-changed", () => this.refresh()),
      listen("detection", () => this.refresh()),
      listen("synchronized", () => this.refresh()),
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
    const state = await this.attempt(
      () => api.vaultState(),
      (failure) => {
        const { kind } = failure;
        if (kind !== "newerVault" && kind !== "notAVault") return false;
        if (this.screen.name !== kind) this.locked(kind);
        return true;
      },
    );
    if (!state) return;
    if (state.unlocked) {
      this.deadline = performance.now() + state.remaining * 1000;
      if (["loading", "unlock", "newerVault", "notAVault"].includes(this.screen.name)) {
        this.screen = { name: "projects" };
      }
      if (this.isOpen) await this.refresh();
    } else if (this.isOpen || ["loading", "newerVault", "notAVault"].includes(this.screen.name)) {
      this.locked(state.exists ? "unlock" : "create");
    }
  }

  async refresh() {
    if (!this.isOpen || document.hidden) return;
    await this.attempt(async () => {
      [this.projects, this.account] = await Promise.all([api.listProjects(), api.account()]);
      this.version += 1;
    });
    // Not waited for: with many repositories in the watched folders it takes longer.
    void this.#detect();
  }

  async #detect() {
    if (!this.isOpen) return;
    const { version } = this;
    await this.attempt(async () => {
      const detections = await api.detections();
      // A later refresh brings its own, and a locked vault shows none.
      if (this.isOpen && this.version === version) this.detections = detections;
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

  locked(name: "unlock" | "create" | Refusal = "unlock") {
    this.isConcealed = true;
    this.notice = null;
    this.canResetPassword = false;
    flushSync();
    this.#show({ name }, () => {
      this.projects = [];
      this.detections = [];
      this.account = null;
      this.lastProject = "";
      this.isConcealed = false;
    });
  }

  say(text: string, isError = false) {
    clearTimeout(this.#noticeTimer);
    this.notice = { text, isError };
    this.#noticeTimer = window.setTimeout(() => (this.notice = null), noticeTime(text, isError));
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
      if (handle(failure) || failure.kind === "cancelled") return undefined;
      if (failure.kind === "locked") {
        this.locked();
      } else {
        const text = [failure.message, ...failure.details].join(" · ");
        this.say(text.charAt(0).toUpperCase() + text.slice(1), true);
      }
      return undefined;
    }
  }

  #show(next: Screen, alongside = () => {}) {
    this.#screen = next;
    const update = () => {
      this.shown = next;
      alongside();
      flushSync();
    };
    // The first screen fades in with the page.
    if (this.shown.name === "loading") update();
    else transition(update);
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
