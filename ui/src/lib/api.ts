import { invoke } from "@tauri-apps/api/core";

import { invokeSecret } from "./shield";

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
  /** `null` follows the system. */
  theme: Theme | null;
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

export type Method = "github" | "passkey" | "recoveryCode";

/** The account of the vault. Moments are Unix milliseconds. */
export interface Account {
  server: string;
  login: string;
  isSignedIn: boolean;
  hasSecretKey: boolean;
  /** The user has not said yet that the Secret Key is saved. */
  isKeyUnsaved: boolean;
  /** A new password has not reached the server yet. */
  isPasswordPending: boolean;
  /** Another computer changed the password first. */
  isPasswordElsewhere: boolean;
  /** Another computer changed the vault key, which this one needs to go on. */
  isKeyChanged: boolean;
  /** A computer was removed and still has the vault key. */
  isRotationDue: boolean;
  /** Where a change of the vault key that has not ended is. */
  keyChange: "prepared" | "saved" | "sent" | null;
  lastSync: number | null;
  lastChange: { at: number; isHere: boolean } | null;
  isFree: boolean;
  /** `null` means that there is no limit. */
  mostProjects: number | null;
  mostDevices: number | null;
  historyDays: number | null;
  projects: SyncedProject[];
  pending: number;
  conflicts: number;
  leftOut: string[];
  replaced: number;
  /** Variables that stay deleted although their project or file came back. */
  notRestored: string[];
  isFull: boolean;
  tooLarge: { project: string; what: string }[];
  problem: string | null;
}

/** What is known about new versions of Kryv. */
export interface Updates {
  /** Whether this build can look for them. */
  isSupported: boolean;
  isAutomatic: boolean;
  version: string;
  lastCheck: number | null;
  found: { version: string; published: number; size: number; notes: string[] } | null;
  problem: string | null;
}

export interface SyncedProject {
  id: string;
  name: string;
  state: "synced" | "pending" | "new" | "excluded";
}

export interface Device {
  id: string;
  name: string;
  seen: number;
  isCurrent: boolean;
}

export interface WaysIn {
  hasGithub: boolean;
  recoveryCodes: number;
  passkeys: { id: string; name: string }[];
}

/** What to do after signing in. */
export type Next =
  | { kind: "connected" }
  | { kind: "full"; most: number; devices: Device[] }
  | { kind: "turnOn"; server: string; login: string }
  | { kind: "join"; server: string; login: string; needsSecretKey: boolean; replaces: boolean };

export type JoinProof =
  | { kind: "password"; password: string; secretKey: string | null; isWithoutSecretKey: boolean }
  | { kind: "recovery"; recovery: string; newPassword: string };

export interface Conflict {
  id: string;
  project: string;
  file: string;
  key: string;
  /** Its name on this computer, if it is another one. */
  otherKey: string | null;
  foundAt: number;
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
    | "accountSecret"
    | "needsSecretKey"
    | "signInAgain"
    | "signedOut"
    | "cancelled"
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
  createVault: (password: string) => invokeSecret<string>("create_vault", { password }),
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
  revealValue: (variable: string) => invokeSecret<string>("reveal_value", { variable }),
  variableHistory: (variable: string) => invoke<Version[]>("variable_history", { variable }),
  revealVersion: (variable: string, version: string) =>
    invokeSecret<string>("reveal_version", { variable, version }),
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

  /** Never has anything of the user. */
  diagnosticReport: () => invoke<string>("diagnostic_report"),
  copyReport: () => invoke<void>("copy_report"),

  hidesSecrets: () => invoke<boolean>("hides_secrets"),
  setHidesSecrets: (isOn: boolean) => invoke<void>("set_hides_secrets", { isOn }),

  /** Does not use the network. */
  updates: () => invoke<Updates>("updates"),
  checkUpdates: () => invoke<void>("check_updates"),
  setAutomaticUpdates: (automatic: boolean) => invoke<void>("set_automatic_updates", { automatic }),
  /** Only the version that the user saw. */
  installUpdate: (version: string) => invoke<void>("install_update", { version }),

  /** Does not use the network. */
  account: () => invoke<Account | null>("account"),
  /** Waits for the user in the browser. `again` is only to prove who the user is. */
  signIn: (server: string, method: Method, again: boolean) =>
    invoke<Next>("sign_in", { server, method, again }),
  cancelSignIn: () => invoke<void>("cancel_sign_in"),
  replaceDevice: (device: string) => invoke<Next>("replace_device", { device }),
  /** Returns the Secret Key, if it uses one. */
  turnOnSync: (password: string, usesSecretKey: boolean) =>
    invokeSecret<string | null>("turn_on_sync", { password, usesSecretKey }),
  joinAccount: (proof: JoinProof, replace: boolean) =>
    invokeSecret<{ previous: string | null; secretKey: string | null }>("join_account", {
      proof,
      replace,
    }),
  saveKit: () => invoke<boolean>("save_kit"),
  forgetNewKey: () => invoke<void>("forget_new_key"),
  changeSecretKey: (password: string, isUsed: boolean) =>
    invokeSecret<string | null>("change_secret_key", { password, isUsed }),
  /** Changes nothing until the user confirms that both are saved. */
  prepareNewKey: (password: string) =>
    invokeSecret<{ secretKey: string; recoveryKey: string }>("prepare_new_key", { password }),
  confirmNewKey: () => invoke<void>("confirm_new_key"),
  cancelNewKey: () => invoke<void>("cancel_new_key"),
  finishNewKey: () => invoke<void>("finish_new_key"),
  acceptNewKey: (password: string, secretKey: string | null) =>
    invoke<void>("accept_new_key", { password, secretKey }),
  synchronize: () => invoke<void>("synchronize"),
  devices: () => invoke<Device[]>("devices"),
  revokeDevice: (device: string) => invoke<void>("revoke_device", { device }),
  waysIn: () => invoke<WaysIn>("ways_in"),
  /** Continues in the browser. */
  addPasskey: (name: string) => invoke<void>("add_passkey", { name }),
  removePasskey: (passkey: string) => invoke<void>("remove_passkey", { passkey }),
  /** They are not shown again. */
  createRecoveryCodes: () => invokeSecret<string[]>("create_recovery_codes"),
  disconnectGithub: () => invoke<void>("disconnect_github"),
  /** Whether the server knows. */
  signOut: () => invoke<boolean>("sign_out"),
  deleteAccount: () => invoke<void>("delete_account"),
  setSynchronized: (project: string, isSynced: boolean) =>
    invoke<void>("set_synchronized", { project, isSynced }),
  conflicts: () => invoke<Conflict[]>("conflicts"),
  revealConflict: (variable: string, isMine: boolean) =>
    invokeSecret<string>("reveal_conflict", { variable, isMine }),
  resolveConflict: (variable: string, keepMine: boolean) =>
    invoke<void>("resolve_conflict", { variable, keepMine }),
};
