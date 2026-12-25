/** What the welcome tour says, kept together so that it can be translated in one place. */
export const SLIDES = [
  {
    art: "vault",
    title: "Your vault stays here",
    text: "Everything you store is encrypted on this computer. Only your master password or your recovery key opens it.",
  },
  {
    art: "folder",
    title: "Add a folder",
    text: "Kryv looks through it and finds your projects and their .env files, so you do not have to list them.",
  },
  {
    art: "ways",
    title: "Two ways to use your variables",
    text: "Write the .env files into the project, or run your program with the variables without writing anything to disk.",
  },
  {
    art: "move",
    title: "Moving to a new PC",
    text: "Export a backup from Security now and then. With the backup and your recovery key, everything comes back.",
  },
  {
    art: "lock",
    title: "It locks itself",
    text: "After 15 minutes without use, the vault locks. Nothing leaves this PC unless you sign in to an account, and then only encrypted.",
  },
  {
    art: "ready",
    title: "You are ready",
    text: "Start with the folder where you keep your projects.",
  },
] as const;

export type Art = (typeof SLIDES)[number]["art"];

export const LABELS = {
  tour: "Welcome to Kryv",
  next: "Next",
  back: "Back",
  skip: "Skip",
  finish: "Get started",
  addFolder: "Add your first folder",
  replay: "Replay the tour",
  replayTitle: "Welcome tour",
  replayText: "The short tour from when you set up Kryv: how the vault, folders and backups work.",
  position: (index: number, count: number) => `${index + 1} of ${count}`,
  dot: (index: number, title: string) => `Go to ${index + 1}: ${title}`,
};

/** What a key does in the tour, if anything. */
/** `forward` is the arrow key: unlike Next, it stops at the last slide instead of ending the tour. */
export type Move = "next" | "forward" | "back" | "close";

export function moveFor(key: string): Move | null {
  switch (key) {
    case "ArrowRight":
      return "forward";
    case "Enter":
      return "next";
    case "ArrowLeft":
      return "back";
    case "Escape":
      return "close";
    default:
      return null;
  }
}

/** The slide after a move, or `null` when the tour ends. Back on the first slide stays there. */
export function step(index: number, move: Move, count = SLIDES.length): number | null {
  if (move === "close") return null;
  if (move === "back") return Math.max(0, index - 1);
  if (move === "forward") return Math.min(count - 1, index + 1);
  return index + 1 < count ? index + 1 : null;
}

const KEY = "kryv.tour";

/** Remembers on this computer whether the tour is still to be shown. Nothing here is secret. */
export class TourMemory {
  constructor(private readonly storage: Pick<Storage, "getItem" | "setItem">) {}

  /** A new vault was set up: show the tour once, unless it was already seen here. */
  offer() {
    if (this.read() !== "seen") this.write("pending");
  }

  get isPending(): boolean {
    return this.read() === "pending";
  }

  seen() {
    this.write("seen");
  }

  private read(): string | null {
    try {
      return this.storage.getItem(KEY);
    } catch {
      return null;
    }
  }

  private write(value: string) {
    // Without storage, the tour only shows again next time, which does no harm.
    try {
      this.storage.setItem(KEY, value);
    } catch {}
  }
}
