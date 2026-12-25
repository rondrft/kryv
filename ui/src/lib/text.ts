import type { Project, Signal } from "./api";

export function count(amount: number, noun: string): string {
  return `${amount} ${noun}${amount === 1 ? "" : "s"}`;
}

export function megabytes(bytes: number): string {
  return `${Math.max(1, Math.round(bytes / 1_000_000))} MB`;
}

export function list(names: string[]): string {
  const last = names.at(-1) ?? "";
  return names.length < 2 ? last : `${names.slice(0, -1).join(", ")} and ${last}`;
}

const UNITS: [Intl.RelativeTimeFormatUnit, number][] = [
  ["year", 365 * 86_400],
  ["month", 30 * 86_400],
  ["week", 7 * 86_400],
  ["day", 86_400],
  ["hour", 3600],
  ["minute", 60],
];

const relative = new Intl.RelativeTimeFormat("en", { numeric: "auto" });

/** Both times are Unix milliseconds. */
export function ago(at: number, now: number): string {
  const seconds = Math.max(0, (now - at) / 1000);
  for (const [unit, length] of UNITS) {
    if (seconds >= length) return relative.format(-Math.floor(seconds / length), unit);
  }
  return "just now";
}

/** Shows minutes, and seconds only during the last one. */
export function countdown(seconds: number): string {
  return seconds > 60 ? `${Math.ceil(seconds / 60)} min` : `${Math.max(0, Math.ceil(seconds))} s`;
}

/** Milliseconds until `countdown` shows something else. */
export function untilNextTick(seconds: number): number {
  const step = seconds > 60 ? seconds - (Math.ceil(seconds / 60) - 1) * 60 : seconds % 1 || 1;
  return Math.max(50, Math.ceil(step * 1000));
}

export type Tone = "good" | "warning" | "new" | "quiet";

export function status(project: Project, now: number): { tone: Tone; text: string } {
  const { affected } = project;
  const files = affected.length === 1 ? "File" : `${affected.length} files`;
  switch (project.status) {
    case "upToDate":
      return { tone: "good", text: `Up to date · changed ${ago(project.changedAt, now)}` };
    case "missing":
      return {
        tone: "warning",
        text: `${count(affected.length, "variable")} missing vs .env.example`,
      };
    case "different":
      return {
        tone: "warning",
        text: `${files} on disk ${affected.length === 1 ? "differs" : "differ"} from vault`,
      };
    case "notWritten":
      return { tone: "new", text: "Variables ready to load" };
    case "notStored":
      return { tone: "new", text: `${files} not in the vault yet` };
    case "empty":
      return { tone: "quiet", text: "No variable files yet" };
    case "noFolder":
      return { tone: "quiet", text: "No folder on this PC" };
  }
}

export function matchedBy(signal: Signal): string {
  return signal === "remote" ? "Matched by git remote" : "Matched by first commit";
}
