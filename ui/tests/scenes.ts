import type { Page } from "playwright-core";
import { account as signedIn, type Answers } from "./backend";

/** A screen or a dialog, and how a user gets there. */
export interface Scene {
  name: string;
  answers?: Answers;
  /** The welcome tour appears once. */
  isNew?: boolean;
  go?: (page: Page) => Promise<unknown>;
}

const button = (page: Page, name: string | RegExp) => page.getByRole("button", { name });
const press = (page: Page, name: string | RegExp) => button(page, name).first().click();

const locked = { vault_state: { exists: true, unlocked: false, remaining: 0 } };
const missing = { vault_state: { exists: false, unlocked: false, remaining: 0 } };

async function detail(page: Page) {
  await page.locator("button.project").first().click();
  await page.locator(".hero").waitFor();
}

async function account(page: Page) {
  await press(page, /^Account/);
  await page.getByRole("heading", { name: "Ways to sign in" }).waitFor();
}

async function ask(page: Page, name: string | RegExp) {
  await account(page);
  await press(page, name);
}

async function recoveryKey(page: Page) {
  await page.getByLabel("Master password").fill("fake plum tractor umbrella");
  await page.getByLabel("Repeat it").fill("fake plum tractor umbrella");
  await press(page, "Create vault");
  await page.getByRole("heading", { name: "Save your recovery key" }).waitFor();
}

export const scenes: Scene[] = [
  { name: "unlock", answers: locked },
  { name: "unlock-recovery", answers: locked, go: (page) => press(page, /Forgot/) },
  { name: "create", answers: missing, go: (page) => page.getByLabel("Master password").fill("fake words here") },
  { name: "recovery-key", answers: missing, go: recoveryKey },
  { name: "sign-in", answers: missing, go: (page) => press(page, /Bring the vault/) },
  { name: "restore-backup", answers: missing, go: async (page) => {
    await press(page, /Restore a backup/);
    await press(page, /Choose a/);
  } },
  { name: "newer-vault", answers: { vault_state: { failure: { kind: "newerVault", message: "", details: [] } } } },
  { name: "tour", isNew: true },
  { name: "tour-end", isNew: true, go: (page) => press(page, /^Go to 6/) },
  { name: "projects" },
  { name: "projects-empty", answers: { list_projects: [], detections: [] } },
  { name: "projects-search", go: (page) => page.getByRole("searchbox").fill("nothing has this name") },
  { name: "link-folder", go: (page) => press(page, "Add folder") },
  { name: "detail", go: detail },
  { name: "detail-revealed", go: async (page) => {
    await detail(page);
    await press(page, /^Reveal DATABASE_URL/);
  } },
  { name: "edit", go: async (page) => {
    await detail(page);
    await page.getByRole("button", { name: /^Edit / }).nth(1).click();
    await press(page, "Reveal to edit");
  } },
  { name: "history", go: async (page) => {
    await detail(page);
    await page.getByRole("button", { name: /^Edit / }).nth(1).click();
    await press(page, /^History/);
    await press(page, /^Reveal the value/);
  } },
  { name: "delete", go: async (page) => {
    await detail(page);
    await page.getByRole("button", { name: /^Edit / }).nth(1).click();
    await press(page, /^Delete/);
  } },
  { name: "add-variable", go: async (page) => {
    await detail(page);
    await press(page, "Add variable");
  } },
  { name: "compare", go: async (page) => {
    await detail(page);
    await press(page, /^Compare/);
    await press(page, "Compare the values");
    await page.getByRole("button", { name: /^Reveal/ }).last().click();
  } },
  { name: "save", answers: {}, go: async (page) => {
    await page.evaluate(() => {
      const { answers } = window as unknown as { answers: { project_detail: { project: { status: string } } } };
      answers.project_detail.project.status = "different";
    });
    await detail(page);
    await press(page, /^Save to vault/);
  } },
  { name: "conflict", go: async (page) => {
    await detail(page);
    await press(page, "Write files now");
  } },
  { name: "leaks", go: async (page) => {
    await detail(page);
    await press(page, "Search the repository");
  } },
  { name: "security", go: (page) => press(page, /^Security/) },
  { name: "update", go: async (page) => {
    await press(page, /^Security/);
    await press(page, /^See Kryv/);
  } },
  { name: "report", go: async (page) => {
    await press(page, /^Security/);
    await press(page, "Show the report…");
    await page.getByRole("region", { name: "Diagnostic report" }).waitFor();
  } },
  { name: "account", go: async (page) => {
    await account(page);
    await press(page, /^Reveal .* of this PC/);
  } },
  { name: "account-signed-out", answers: { account: null }, go: (page) => press(page, /^Account/) },
  { name: "remove-device", go: (page) => ask(page, /^Remove fake/) },
  { name: "add-passkey", go: (page) => ask(page, /^Add a passkey/) },
  { name: "recovery-codes", go: async (page) => {
    await ask(page, /^Create new ones/);
    await button(page, "Create").last().click();
    await page.getByRole("heading", { name: "Your recovery codes" }).waitFor();
  } },
  { name: "secret-key", go: async (page) => {
    await ask(page, /^Create a new one/);
    await page.getByLabel("Master password").fill("fake plum tractor umbrella");
    await button(page, "Create").last().click();
    await page.getByRole("heading", { name: "Save your Secret Key" }).waitFor();
  } },
  { name: "new-key", go: async (page) => {
    await ask(page, /^Change the vault key/);
    await page.getByLabel("Master password").fill("fake plum tractor umbrella");
    await button(page, "Continue").last().click();
    await page.getByRole("heading", { name: "Save your new keys" }).waitFor();
  } },
  { name: "finish-key", go: async (page) => {
    await ask(page, /^Change the vault key/);
    await page.getByLabel("Master password").fill("fake plum tractor umbrella");
    await button(page, "Continue").last().click();
    await page.getByLabel(/last group of the Secret Key/).fill("one");
    await page.getByLabel(/last group of the recovery key/).fill("two");
    await press(page, "I saved both, continue");
    await page.getByRole("heading", { name: "Change the vault key now?" }).waitFor();
  } },
  { name: "new-key-elsewhere", answers: { account: { ...signedIn, isPasswordElsewhere: true } }, go: async (page) => {
    await ask(page, /^Change the vault key/);
    await page.getByText(/the account will have the password of this PC/).waitFor();
  } },
  { name: "accept-key", answers: { account: { ...signedIn, isKeyChanged: true } }, go: (page) =>
    ask(page, /^Enter the new Secret Key/) },
  { name: "restore", go: (page) => press(page, /^Restore/) },
];
