import type { Account, Failure, SyncedProject } from "./api";
import { ago, count, list, type Tone } from "./text";

/** What the user reads about the last synchronization. */
export function syncStatus(account: Account, isBusy: boolean, now: number): { tone: Tone; text: string } {
  if (isBusy) return { tone: "new", text: "Synchronizing…" };
  if (account.problem) return { tone: "warning", text: `Not synchronized: ${account.problem}` };
  if (account.conflicts > 0) {
    return { tone: "warning", text: `${count(account.conflicts, "variable")} to decide` };
  }
  if (account.lastSync === null) return { tone: "new", text: "Not synchronized yet" };
  if (account.pending > 0) return { tone: "new", text: "Changes waiting to be sent" };
  return { tone: "good", text: `Synchronized ${ago(account.lastSync, now)}` };
}

export function lastChange(account: Account, now: number): string {
  if (!account.lastChange) return "Nothing sent or received yet";
  const { at, isHere } = account.lastChange;
  return `Last change ${ago(at, now)}, from ${isHere ? "this computer" : "another computer"}`;
}

export function projectState(project: SyncedProject, leftOut: string[]): { tone: Tone; text: string } {
  switch (project.state) {
    case "synced":
      return { tone: "good", text: "Synchronized" };
    case "pending":
      return { tone: "new", text: "Has changes to send" };
    case "excluded":
      return { tone: "quiet", text: "Only on this PC, because you chose it" };
    case "new":
      return leftOut.includes(project.name)
        ? { tone: "warning", text: "Only on this PC: your plan has no room for it" }
        : { tone: "new", text: "Only on this PC, not sent yet" };
  }
}

/** Projects that take a place in the plan. */
export function used(account: Account): number {
  return account.projects.filter(({ state }) => state === "synced" || state === "pending").length;
}

export function usage(amount: number, most: number | null, noun: string): string {
  return most === null ? count(amount, noun) : `${amount} of ${count(most, noun)}`;
}

/** What stays only here without the user having chosen it, or that needs the user. */
export function warnings(account: Account): string[] {
  const texts = [];
  if (account.keyChange === "sent") {
    texts.push("The change of the vault key was cut before the server answered. Synchronize to continue it.");
  } else if (account.isKeyChanged) {
    texts.push(
      "Another computer changed the vault key. To go on synchronizing, enter the new Secret Key below. If it was not you, somebody else may be using your account.",
    );
  } else if (account.keyChange) {
    texts.push("You started to change the vault key and did not finish. Continue or forget it below.");
  } else if (account.isRotationDue) {
    texts.push(
      "A computer that was removed still has the vault key. Change it below, so that it cannot read anything new.",
    );
  }
  if (account.leftOut.length > 0) {
    const them = account.leftOut.length === 1 ? "it stays" : "they stay";
    texts.push(
      `Your plan has no room for ${list(account.leftOut)}, so ${them} only on this PC. Turn off another project to make room.`,
    );
  }
  if (account.replaced > 0) {
    const them = account.replaced === 1 ? "1 name or setting" : `${account.replaced} names or settings`;
    texts.push(`${them} changed here and on another computer. What the other computer wrote stays.`);
  }
  if (account.notRestored.length > 0) {
    const them = account.notRestored.length === 1 ? "it stays" : "they stay";
    texts.push(
      `A change on another computer brought back something that was deleted, but the last value of ${list(account.notRestored)} is not known for sure, so ${them} deleted. See the previous values with kryv history.`,
    );
  }
  if (account.isFull) {
    texts.push("The account has no space left, so some changes stay only on this PC.");
  }
  for (const { project, what } of account.tooLarge) {
    texts.push(`${what} in ${project} is too large to synchronize, so it stays only on this PC.`);
  }
  if (account.isKeyUnsaved) {
    texts.push(
      "You have not confirmed that you saved the Secret Key of this account. If you do not have it, create a new one.",
    );
  }
  if (account.isPasswordElsewhere) {
    texts.push(
      "Another computer changed the password or the Secret Key of the account first, so your new password only opens the vault here, and a Secret Key that you have just created here does not work. To use the password for the account too, create a new Secret Key.",
    );
  } else if (account.isPasswordPending) {
    texts.push("Your new password has not reached the server yet. Until then, the account opens with the old one.");
  }
  return texts;
}

/** What to say below the form when the account does not open, if it is about what was written. */
export function openingError(failure: Failure, usesRecovery: boolean, needsSecretKey: boolean): string | null {
  if (failure.kind === "credentials") return "That password is not right";
  if (failure.kind === "needsSecretKey") {
    return "This password is not strong enough on its own. Keep the Secret Key, or choose a stronger password first.";
  }
  if (failure.kind !== "accountSecret") return null;
  if (usesRecovery) return "That recovery key does not open the vault of this account";
  return needsSecretKey
    ? "The password or the Secret Key is not the one of this account"
    : "That is not the password of this account";
}
