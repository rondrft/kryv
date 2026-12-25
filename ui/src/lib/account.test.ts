import { expect, test } from "vitest";
import { lastChange, openingError, projectState, syncStatus, usage, used, warnings } from "./account";
import type { Account } from "./api";

const NOW = 1_700_000_000_000;

const account: Account = {
  server: "https://sync.example",
  login: "octo",
  isSignedIn: true,
  hasSecretKey: true,
  isKeyUnsaved: false,
  isPasswordPending: false,
  isPasswordElsewhere: false,
  isKeyChanged: false,
  isRotationDue: false,
  keyChange: null,
  lastSync: NOW - 120_000,
  lastChange: { at: NOW - 3_600_000, isHere: false },
  isFree: true,
  mostProjects: 5,
  mostDevices: 2,
  historyDays: 30,
  projects: [
    { id: "1", name: "shop", state: "synced" },
    { id: "2", name: "blog", state: "pending" },
    { id: "3", name: "notes", state: "excluded" },
    { id: "4", name: "extra", state: "new" },
  ],
  pending: 0,
  conflicts: 0,
  leftOut: ["extra"],
  replaced: 0,
  notRestored: [],
  isFull: false,
  tooLarge: [],
  problem: null,
};

test("the most urgent thing about the synchronization comes first", () => {
  const text = (change: Partial<Account>, isBusy = false) =>
    syncStatus({ ...account, ...change }, isBusy, NOW).text;
  expect(text({})).toBe("Synchronized 2 minutes ago");
  expect(text({ pending: 2 })).toBe("Changes waiting to be sent");
  expect(text({ lastSync: null, pending: 2 })).toBe("Not synchronized yet");
  expect(text({ conflicts: 1, pending: 2 })).toBe("1 variable to decide");
  const problem = "the server cannot be reached";
  expect(text({ problem, conflicts: 1 })).toBe(`Not synchronized: ${problem}`);
  expect(text({ problem }, true)).toBe("Synchronizing…");
  expect(lastChange(account, NOW)).toBe("Last change 1 hour ago, from another computer");
  expect(lastChange({ ...account, lastChange: null }, NOW)).toBe("Nothing sent or received yet");
});

test("only the next step about the vault key is said", () => {
  const texts = (change: Partial<Account>) =>
    warnings({ ...account, leftOut: [], isRotationDue: true, ...change });
  expect(texts({})).toHaveLength(1);
  expect(texts({})[0]).toContain("still has the vault key");
  expect(texts({ keyChange: "saved" })[0]).toContain("did not finish");
  expect(texts({ keyChange: "saved", isKeyChanged: true })[0]).toContain("Another computer");
  expect(texts({ keyChange: "sent", isKeyChanged: true })[0]).toContain("Synchronize to continue");
});

test("only what the server has takes a place in the plan", () => {
  expect(used(account)).toBe(2);
  expect(usage(2, 5, "project")).toBe("2 of 5 projects");
  expect(usage(1, null, "computer")).toBe("1 computer");
});

test("a project without room says so", () => {
  const states = account.projects.map((project) => projectState(project, account.leftOut));
  expect(states.map(({ tone }) => tone)).toEqual(["good", "new", "quiet", "warning"]);
  expect(projectState({ id: "4", name: "extra", state: "new" }, []).tone).toBe("new");
});

test("nothing that stays only here goes unnoticed", () => {
  expect(warnings({ ...account, leftOut: [] })).toEqual([]);
  expect(warnings(account)[0]).toContain("no room for extra, so it stays only");
  expect(warnings({ ...account, leftOut: ["a", "b"] })[0]).toContain("a and b, so they stay");
  expect(warnings({ ...account, leftOut: [], replaced: 2 })[0]).toContain("2 names or settings");
  const notRestored = ["KEY of shop"];
  expect(warnings({ ...account, leftOut: [], notRestored })[0]).toContain("KEY of shop is not known for sure, so it stays");
  const tooLarge = [{ project: "shop", what: "CERT" }];
  const all = warnings({ ...account, isFull: true, tooLarge, isPasswordElsewhere: true, isPasswordPending: true });
  expect(all).toHaveLength(4);
  expect(warnings({ ...account, isKeyUnsaved: true }).join()).toContain("create a new one");
  // The kit that the user has just saved would not open anything.
  expect(all.join()).toContain("a Secret Key that you have just created here does not work");
});

test("an account that does not open explains why, and other failures are left alone", () => {
  const failure = (kind: "credentials" | "accountSecret" | "needsSecretKey" | "other") => ({
    kind,
    message: "",
    details: [],
  });
  expect(openingError(failure("accountSecret"), false, true)).toContain("Secret Key");
  expect(openingError(failure("accountSecret"), false, false)).not.toContain("Secret Key");
  expect(openingError(failure("accountSecret"), true, true)).toContain("recovery key");
  expect(openingError(failure("credentials"), false, true)).toBe("That password is not right");
  expect(openingError(failure("needsSecretKey"), false, true)).toContain("stronger");
  expect(openingError(failure("other"), false, true)).toBeNull();
});
