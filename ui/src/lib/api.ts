import { invoke } from "@tauri-apps/api/core";

export type Proof =
  | { kind: "password" | "recovery"; secret: string }
  | { kind: "recentRecovery" };

export type Mode = "files" | "run";

export type Status =
  | "noFolder"
  | "empty"
  | "different"
  | "notWritten"
  | "notStored"
  | "missing"
  | "upToDate";

export type Signal = "remote" | "rootCommit";

export type Theme = "dark" | "light";

export type Material = "acrylic" | "mica";

export interface Appearance {
  theme: Theme;
  translucent: boolean;
  material: Material;
}

export interface VaultState {
  exists: boolean;
  unlocked: boolean;
  remaining: number;
}

export interface Strength {
  score: number;
  isLong: boolean;
  isEnough: boolean;
  hint: string | null;
}

export interface Project {
  id: string;
  name: string;
  remote: string | null;
  folder: string | null;
  files: string[];
  variables: number;
  status: Status;
  affected: string[];
  changedAt: number;
  delivery: Mode;
}

export interface Variable {
  id: string;
  /** Grows with every change. An edit names the one that the user saw. */
  rev: number;
  key: string;
  description: string | null;
}

export interface EnvFile {
  id: string;
  name: string;
  state: "same" | "onlyInVault" | "diskChanged" | "vaultChanged" | null;
  changedKeys: string[];
  variables: Variable[];
}

export interface Detail {
  project: Project;
  stack: string | null;
  setting: string | null;
  runCommand: string;
  signal: Signal | null;
  files: EnvFile[];
  examples: Example[];
  lastChange: { key: string; at: number } | null;
  /** The edit that can be undone. */
  lastEdit: { key: string; kind: "added" | "changed" | "deleted" } | null;
}

/** How the variables of a folder compare with its example file. */
export interface Example {
  example: string;
  missing: string[];
  extra: string[];
  undocumented: string[];
  /** `issue` is a sentence that starts after the name. */
  invalid: { key: string; file: string | null; issue: string }[];
}

export interface Comparison {
  same: string[];
  /** Ids of the variable in each file that has it. */
  differences: { key: string; left: string | null; right: string | null }[];
}

/** A value that a variable had until a moment. */
export interface Version {
  id: string;
  until: number;
}

export interface Leaks {
  leaks: { key: string; file: string; path: string; isTracked: boolean; commit: string | null }[];
  /** Variables that were not searched for. */
  skipped: string[];
  versions: number;
  /** The clone lacks part of the history, which was not searched. */
  isIncomplete: boolean;
}

export interface Change {
  file: string;
  isNew: boolean;
  added: string[];
  changed: string[];
  removed: string[];
  duplicates: string[];
  tracked: boolean;
  unchanged: boolean;
}

export interface Folder {
  token: number;
  folder: string;
  remote: string | null;
  signal: Signal;
}

export interface Detection {
  project: string;
  name: string;
  files: string[];
  folder: Folder;
}

export interface Match {
  project: string;
  name: string;
  remote: string | null;
  linked: string | null;
  folders: Folder[];
}

export type Added =
  | { kind: "project"; id: string }
  | { kind: "looksKnown"; token: number; folder: string; projects: { id: string; name: string }[] }
  | { kind: "container"; token: number; folder: string; count: number };

export interface Loaded {
  token: number;
  error: string | null;
}

export interface Failure {
  kind:
    | "locked"
    | "credentials"
    | "weakPassword"
    | "invalid"
    | "duplicate"
    | "notFound"
    | "diskChanged"
    | "vaultChanged"
    | "stale"
    | "newerVault"
    | "notAVault"
    | "tracked"
    | "other";
  message: string;
  details: string[];
}

/** Tauri reports malformed arguments as text and the commands report a `Failure`. */
export function asFailure(error: unknown): Failure {
  if (typeof error === "object" && error !== null && "kind" in error) {
    return error as Failure;
  }
  return { kind: "other", message: String(error), details: [] };
}

export const api = {
  setAppearance: (appearance: Appearance) => invoke<void>("set_appearance", { appearance }),
  vaultState: () => invoke<VaultState>("vault_state"),
  passwordStrength: (password: string) => invoke<Strength>("password_strength", { password }),
  createVault: (password: string) => invoke<string>("create_vault", { password }),
  unlock: (proof: Proof) => invoke<void>("unlock", { proof }),
  lock: () => invoke<void>("lock"),
  touch: () => invoke<number>("touch"),
  /** Whether nothing that the old password opens is left in the files of the vault. */
  changePassword: (proof: Proof, password: string) =>
    invoke<boolean>("change_password", { proof, password }),

  listProjects: () => invoke<Project[]>("list_projects"),
  projectDetail: (project: string) => invoke<Detail>("project_detail", { project }),
  addFolder: (asNew?: number) => invoke<Added | null>("add_folder", { asNew }),
  linkFolder: (project: string) => invoke<boolean>("link_folder", { project }),
  previewSave: (project: string, replace: boolean) =>
    invoke<Change[]>("preview_save", { project, replace }),
  saveToVault: (project: string) => invoke<void>("save_to_vault", { project }),
  writeFiles: (project: string, overwrite: boolean) =>
    invoke<number>("write_files", { project, overwrite }),
  setDelivery: (project: string, mode: Mode) => invoke<void>("set_delivery", { project, mode }),

  addVariable: (file: string, key: string, value: string, description: string) =>
    invoke<void>("add_variable", { file, key, value, description }),
  /** `null` leaves the value or the description as it is. */
  editVariable: (variable: string, rev: number, value: string | null, description: string | null) =>
    invoke<void>("edit_variable", { variable, rev, value, description }),
  deleteVariable: (variable: string, rev: number) =>
    invoke<void>("delete_variable", { variable, rev }),
  undoEdit: (project: string) => invoke<void>("undo_edit", { project }),
  revealValue: (variable: string) => invoke<string>("reveal_value", { variable }),
  variableHistory: (variable: string) => invoke<Version[]>("variable_history", { variable }),
  revealVersion: (variable: string, version: string) =>
    invoke<string>("reveal_version", { variable, version }),
  /** Whether the value was another one. */
  restoreVersion: (variable: string, rev: number, version: string) =>
    invoke<boolean>("restore_version", { variable, rev, version }),
  /** Both are files, of one project or of two. */
  compare: (left: string, right: string) => invoke<Comparison>("compare", { left, right }),
  findLeaks: (project: string) => invoke<Leaks>("find_leaks", { project }),
  copyValue: (variable: string) => invoke<void>("copy_value", { variable }),
  copyRunCommand: (project: string) => invoke<void>("copy_run_command", { project }),

  detections: () => invoke<Detection[]>("detections"),
  acceptDetection: (project: string, token: number) =>
    invoke<number>("accept_detection", { project, token }),
  dismissDetection: (token: number) => invoke<void>("dismiss_detection", { token }),
  addWatchFolder: (token?: number) => invoke<boolean>("add_watch_folder", { token }),

  chooseBackup: () => invoke<string | null>("choose_backup"),
  restoreBackup: (proof: Proof, replace: boolean) =>
    invoke<number>("restore_backup", { proof, replace }),
  restoreMatches: () => invoke<Match[]>("restore_matches"),
  loadProjects: (choices: [string, number][]) => invoke<Loaded[]>("load_projects", { choices }),
  exportBackup: () => invoke<boolean>("export_backup"),
};
