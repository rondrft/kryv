import type {
  Account,
  Comparison,
  Conflict,
  Detail,
  Detection,
  Device,
  Leaks,
  Match,
  Project,
  Version,
  WaysIn,
} from "../src/lib/api";

// Names as awkward as the vault accepts. None of them is real.
export const LONG_NAME = `fake-${"extraordinarily-long-project-name-".repeat(3)}end`;
const LONG_WORD = `fake_${"UnbrokenName".repeat(8)}`;
const LONG_KEY = `NEXT_PUBLIC_${"VERY_LONG_VARIABLE_NAME_".repeat(4)}END`;
export const LONG_VALUE = `fake-${"0123456789abcdef".repeat(60)}\nsecond line ${"word ".repeat(80)}`;

const now = Date.now();
const DAY = 86_400_000;

function project(id: string, more: Partial<Project> = {}): Project {
  return {
    id,
    name: `project-${id}`,
    remote: `github.com/example/project-${id}`,
    folder: `C:\\Users\\me\\code\\project-${id}`,
    files: [".env", ".env.local"],
    variables: 12,
    status: "upToDate",
    affected: [],
    changedAt: now - DAY,
    delivery: "files",
    ...more,
  };
}

export const projects: Project[] = [
  project("a", {
    name: LONG_NAME,
    remote: `github.com/example/${LONG_NAME}`,
    folder: `C:\\Users\\me\\code\\${LONG_NAME}\\packages\\${LONG_WORD}`,
    files: [".env", ".env.production.local", `apps/${LONG_WORD}/.env`],
    status: "missing",
    affected: [LONG_KEY, "SMTP_HOST"],
  }),
  project("b", { name: LONG_WORD, remote: null, status: "different", affected: [".env"] }),
  project("c", { status: "noFolder", folder: null }),
  project("d", { status: "notStored", affected: [".env"], files: [] }),
  ...["e", "f", "g", "h", "i", "j"].map((id) => project(id)),
];

const detail: Detail = {
  project: projects[0] as Project,
  stack: "Next.js",
  setting: null,
  runCommand: "kryv run -- pnpm dev",
  signal: "remote",
  files: [".env", ".env.production.local", `apps/${LONG_WORD}/.env`].map((name, file) => ({
    id: `file${file}`,
    name,
    state: file ? "same" : "diskChanged",
    changedKeys: ["DATABASE_URL"],
    variables: ["DATABASE_URL", LONG_KEY, "PORT", "LOG_LEVEL"].map((key, at) => ({
      id: `${file}-${at}`,
      rev: 1,
      key,
      description: at % 2 ? `What it is for: ${"a long explanation ".repeat(6)}` : null,
    })),
  })),
  examples: [
    {
      example: ".env.example",
      missing: [LONG_KEY],
      extra: ["PORT", LONG_KEY],
      undocumented: ["PORT"],
      invalid: [{ key: LONG_KEY, file: ".env", issue: "is not a number" }],
    },
  ],
  lastChange: { key: LONG_KEY, at: now - DAY },
  lastEdit: { key: LONG_KEY, kind: "changed" },
};

const devices: Device[] = [
  { id: "1", name: "DESKTOP-FAKE", seen: now, isCurrent: true },
  { id: "2", name: LONG_WORD, seen: now - 3 * DAY, isCurrent: false },
];

export const account: Account = {
  server: "https://sync.example.com",
  login: "example-user",
  isSignedIn: true,
  hasSecretKey: true,
  isKeyUnsaved: true,
  isPasswordPending: true,
  isPasswordElsewhere: false,
  isKeyChanged: false,
  isRotationDue: true,
  keyChange: null,
  lastSync: now - 60_000,
  lastChange: { at: now - DAY, isHere: false },
  isFree: true,
  mostProjects: 5,
  mostDevices: 2,
  historyDays: 30,
  projects: projects.slice(0, 4).map(({ id, name }, at) => ({
    id,
    name,
    state: (["synced", "pending", "new", "excluded"] as const)[at] ?? "synced",
  })),
  pending: 1,
  conflicts: 1,
  leftOut: [LONG_NAME],
  replaced: 0,
  notRestored: [LONG_KEY],
  isFull: true,
  tooLarge: [{ project: LONG_NAME, what: LONG_KEY }],
  problem: null,
};

const conflicts: Conflict[] = [
  { id: "c1", project: LONG_NAME, file: ".env", key: LONG_KEY, otherKey: "OLD_NAME", foundAt: now },
];

const ways: WaysIn = {
  hasGithub: true,
  recoveryCodes: 7,
  passkeys: [{ id: "p", name: LONG_WORD }],
};

const detections: Detection[] = [
  {
    project: "e",
    name: LONG_NAME,
    files: [".env", ".env.local"],
    folder: { token: 1, folder: `C:\\code\\${LONG_NAME}`, remote: `github.com/${LONG_NAME}`, signal: "remote" },
  },
];

const matches: Match[] = [
  { project: "a", name: LONG_NAME, remote: null, linked: `C:\\code\\${LONG_NAME}`, folders: [] },
  {
    project: "b",
    name: "project-b",
    remote: "github.com/example/b",
    linked: null,
    folders: [3, 4].map((token) => ({
      token,
      folder: `C:\\code\\${LONG_WORD}\\${token}`,
      remote: null,
      signal: "rootCommit",
    })),
  },
  { project: "c", name: LONG_WORD, remote: `github.com/${LONG_NAME}`, linked: null, folders: [] },
  {
    project: "d",
    name: "project-d",
    remote: null,
    linked: null,
    folders: [{ token: 9, folder: "C:\\code\\d", remote: null, signal: "remote" }],
  },
];

const comparison: Comparison = {
  same: ["PORT", LONG_KEY],
  differences: [
    { key: LONG_KEY, left: "x", right: "y" },
    { key: "ONLY_HERE", left: "x", right: null },
  ],
};

const leaks: Leaks = {
  leaks: [
    { key: LONG_KEY, file: ".env", path: `src/${LONG_WORD}.ts`, isTracked: true, commit: "abc1234" },
    { key: "PORT", file: ".env", path: "old.txt", isTracked: false, commit: null },
  ],
  skipped: ["LOG_LEVEL"],
  versions: 42,
  isIncomplete: true,
};

const versions: Version[] = [1, 5, 40].map((days) => ({ id: `v${days}`, until: now - days * DAY }));

/** What each command answers. A `Failure` is given as `{ failure }`. */
export type Answers = Record<string, unknown>;

export const answers: Answers = {
  vault_state: { exists: true, unlocked: true, remaining: 840 },
  touch: 900,
  list_projects: projects,
  detections,
  account,
  project_detail: detail,
  password_strength: { score: 2, isLong: true, isEnough: true, hint: "Add another word or two, less common" },
  create_vault: "FAKE-1111-2222-3333-4444-5555-6666-LAST",
  reveal_value: LONG_VALUE,
  reveal_version: LONG_VALUE,
  reveal_conflict: LONG_VALUE,
  variable_history: versions,
  compare: comparison,
  find_leaks: leaks,
  preview_save: [
    {
      file: `apps/${LONG_WORD}/.env`,
      isNew: true,
      added: [LONG_KEY, "PORT"],
      changed: ["DATABASE_URL"],
      removed: ["OLD"],
      duplicates: [LONG_KEY],
      tracked: true,
      unchanged: false,
    },
  ],
  write_files: { failure: { kind: "diskChanged", message: "changed", details: [`.env: ${LONG_KEY}`] } },
  restore_matches: matches,
  conflicts,
  devices,
  ways_in: ways,
  create_recovery_codes: Array.from({ length: 8 }, (_, at) => `fake-code-${at}${at}${at}${at}`),
  choose_backup: `${LONG_WORD}.kryv`,
  add_folder: {
    kind: "looksKnown",
    token: 1,
    folder: `C:\\code\\${LONG_NAME}`,
    projects: [
      { id: "a", name: LONG_NAME },
      { id: "e", name: "project-e" },
    ],
  },
  hides_secrets: true,
  diagnostic_report: "Kryv diagnostic report\n\nVersion: 1.2.3\nVault: ok\n",
  updates: {
    isSupported: true,
    isAutomatic: false,
    version: "0.1.0",
    lastCheck: now - DAY,
    found: {
      version: "10.20.30",
      published: now,
      size: 12_400_000,
      notes: ["- Fixes", "", `- ${LONG_WORD}`, ...Array.from({ length: 20 }, (_, at) => `- Change ${at}`)],
    },
    problem: null,
  },
  change_secret_key: "FAKE-1111-2222-3333-4444-5555-6666-LAST",
  prepare_new_key: {
    secretKey: "FAKE-1111-2222-3333-4444-5555-6666-ONE",
    recoveryKey: "FAKE-1111-2222-3333-4444-5555-6666-TWO",
  },
};

/** Runs in the page before its own scripts, in the place of the application. */
export function install({ answers, isDark }: { answers: Answers; isDark: boolean }) {
  const page = window as unknown as Record<string, unknown>;
  page.answers = answers;
  page.kryvAppearance = {
    theme: isDark ? "dark" : "light",
    translucent: false,
    material: "acrylic",
    isSupported: true,
  };
  let next = 0;
  page.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main", windowLabel: "main" } },
    transformCallback: () => ++next,
    invoke: async (command: string) => {
      const answer = (page.answers as Answers)[command] ?? null;
      if (typeof answer === "object" && answer !== null && "failure" in answer) throw answer.failure;
      return structuredClone(answer);
    },
  };
  page.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => {} };
}
