import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import type { AxeResults } from "axe-core";
import type { Page } from "playwright-core";
import { afterAll, beforeAll, expect, test } from "vitest";
import { scenes, type Scene } from "./scenes";
import { settled, Stage } from "./stage";

const axe = readFileSync(createRequire(import.meta.url).resolve("axe-core/axe.min.js"), "utf8");
const RULES = ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa", "best-practice"];

const WIDE = { width: 1280, height: 720 };
const NARROW = { width: 640, height: 420 };

let stage: Stage;
beforeAll(async () => {
  stage = await Stage.open();
}, 60_000);
afterAll(() => stage.close(), 60_000);

const scene = (name: string): Scene => {
  const found = scenes.find((it) => it.name === name);
  if (!found) throw new Error(`there is no scene ${name}`);
  return found;
};

/** What a screen reader would say of the focus. */
const focused = (page: Page) =>
  page.evaluate(() => {
    const { activeElement: element } = document;
    const label = element?.getAttribute("aria-label") ?? element?.textContent ?? "";
    return `${element?.localName} ${label.trim().replace(/\s+/g, " ")}`;
  });

test.concurrent.for(
  scenes.flatMap((scene) => [
    { scene, isDark: true, viewport: WIDE },
    { scene, isDark: false, viewport: NARROW },
  ]),
)("$scene.name follows WCAG AA, dark: $isDark", { timeout: 60_000 }, async (it) => {
  const page = await stage.show(it.scene, it);
  await page.evaluate(axe);
  const problems = await page.evaluate(async (rules) => {
    const { axe } = window as unknown as {
      axe: { run: (options: object) => Promise<AxeResults> };
    };
    // Edge lets the keyboard into what scrolls by itself, which another test checks.
    const scrolling = { "scrollable-region-focusable": { enabled: false } };
    const { violations } = await axe.run({ runOnly: rules, rules: scrolling });
    return violations.flatMap(({ id, nodes }) =>
      nodes.map(({ html, any }) => `${id}: ${html.slice(0, 160)} ${any[0]?.message ?? ""}`),
    );
  }, RULES);
  await page.context().close();
  expect(problems).toEqual([]);
});

test("every control shows the focus, in the order of the screen", { timeout: 30_000 }, async () => {
  const page = await stage.show(scene("projects"), { viewport: WIDE });
  // The screen has the focus when it opens, so the window buttons are behind it.
  expect(await focused(page)).toBe("h1 Projects");
  await page.getByRole("button", { name: "Close" }).focus();
  const order: string[] = [];
  for (let at = 0; at < 11; at++) {
    await page.keyboard.press("Tab");
    order.push(await focused(page));
    const outline = await page.evaluate(() => {
      const element = document.activeElement;
      // The field has it around its icon too.
      const box = element?.closest(".search") ?? element;
      return box ? getComputedStyle(box).outlineStyle : "none";
    });
    expect(outline, order.at(-1)).not.toBe("none");
  }
  expect(order).toEqual([
    "button Minimize",
    "button Maximize",
    "button Projects",
    "button Restore",
    "button Security There is a new version of Kryv",
    "button Account There are variables to decide",
    "button Lock now",
    "input Search projects",
    "button Change theme",
    "button Add folder",
    "button Write 2 files",
  ]);
  await page.context().close();
});

test("the narrow sidebar keeps its names", async () => {
  const page = await stage.show(scene("projects"), { viewport: NARROW });
  for (const name of ["Projects", "Restore", "Security", "Lock now"]) {
    const button = page.getByRole("complementary").getByRole("button", { name });
    expect(await button.getAttribute("title")).toBe(name);
    expect((await button.boundingBox())?.width).toBeLessThan(60);
  }
  await page.context().close();
});

test("a new screen takes the focus, and the way back returns it", { timeout: 30_000 }, async () => {
  const page = await stage.show(scene("projects"), { viewport: WIDE });
  await page.locator("button.project").nth(2).focus();
  await page.keyboard.press("Enter");
  await page.locator(".hero").waitFor();
  await settled(page);
  expect(await focused(page)).toMatch(/^(main|h1)/);
  await page.locator(".path button").focus();
  await page.keyboard.press("Enter");
  await expect.poll(() => focused(page)).toMatch(/^button project-c/);
  await page.context().close();
});

test("Escape closes each dialog, and the focus returns to what opened it", { timeout: 60_000 }, async () => {
  const page = await stage.show(scene("detail"), { viewport: NARROW });
  const dialog = page.locator("dialog[open]");
  for (const name of [/^Compare/, "Add variable", /^Edit PORT/, "Search the repository"]) {
    const opener = page.getByRole("button", { name });
    const label = await opener.evaluate((it) => it.getAttribute("aria-label") ?? it.textContent?.trim());
    await opener.focus();
    await page.keyboard.press("Enter");
    await dialog.waitFor();
    expect(await page.evaluate(() => !!document.activeElement?.closest("dialog"))).toBe(true);
    await page.keyboard.press("Escape");
    await dialog.waitFor({ state: "detached" });
    await expect.poll(() => focused(page)).toBe(`button ${label}`);
  }
  await page.context().close();
});

test("the keyboard scrolls a dialog without controls", async () => {
  const page = await stage.show(scene("leaks"), { viewport: NARROW });
  await page.keyboard.press("End");
  const isAtEnd = () =>
    page.locator("dialog[open] .body").evaluate((it) => it.scrollTop > 0 && it.scrollTop + it.clientHeight >= it.scrollHeight - 1);
  await expect.poll(isAtEnd).toBe(true);
  await page.context().close();
});

test("the arrow keys move between the files", async () => {
  const page = await stage.show(scene("detail"), { viewport: WIDE });
  await page.getByRole("tab", { selected: true }).focus();
  for (const [key, name] of [
    ["ArrowRight", ".env.production.local"],
    ["End", "apps/"],
    ["ArrowRight", ".env"],
    ["ArrowLeft", "apps/"],
    ["Home", ".env"],
  ] as const) {
    await page.keyboard.press(key);
    expect(await focused(page)).toContain(name);
    expect(await page.getByRole("tab", { selected: true }).textContent()).toContain(name);
    expect(await page.locator("[role=tab][tabindex='0']").count()).toBe(1);
  }
  await page.context().close();
});

test("a message is announced in front of the dialog that is open", async () => {
  const page = await stage.show(scene("compare"), { viewport: WIDE });
  await page.evaluate(() => {
    const { answers } = window as unknown as { answers: Record<string, unknown> };
    answers.compare = { failure: { kind: "other", message: "it failed", details: [] } };
  });
  await page.getByLabel("File").last().selectOption({ index: 1 });
  await page.locator("dialog[open]").getByRole("status").getByText("It failed").waitFor();
  expect(await page.getByText("It failed").count()).toBe(1);
  await page.context().close();
});

test("without a theme, the page follows the system", async () => {
  const page = await stage.show(scene("projects"), { viewport: WIDE, colorScheme: "light" });
  await page.getByRole("button", { name: /^Security/ }).click();
  await page.getByRole("button", { name: "Like Windows" }).click();
  const theme = () => page.evaluate(() => document.documentElement.dataset.theme);
  await expect.poll(theme).toBe("light");
  await page.emulateMedia({ colorScheme: "dark" });
  await expect.poll(theme).toBe("dark");
  await page.context().close();
});

test("nothing moves if the user asked for less motion", async () => {
  const page = await stage.show(scene("projects"), { viewport: WIDE });
  await page.locator("button.project").first().click();
  const moving = await page.evaluate(() =>
    document.getAnimations().flatMap((animation) => {
      const frames = (animation.effect as KeyframeEffect | null)?.getKeyframes() ?? [];
      return frames.map(({ transform }) => String(transform ?? "none"));
    }),
  );
  expect(moving.filter((it) => !/^(none|translateY\(0px\)|matrix\(1, 0, 0, 1, 0, 0\))$/.test(it))).toEqual([]);
  await page.context().close();
});

test("a dialog that scrolls starts at its first field", async () => {
  const page = await stage.show(scene("add-variable"), { viewport: { width: 960, height: 420 } });
  const isScrolling = await page.locator("dialog[open] .body").evaluate((it) => it.scrollHeight > it.clientHeight);
  expect(isScrolling).toBe(true);
  expect(await focused(page)).toMatch(/^input/);
  await page.context().close();
});

test.concurrent.for(scenes)(
  "the keyboard reaches everything in $name, and shows where it is",
  { timeout: 60_000 },
  async (it) => {
    const page = await stage.show(it, { viewport: NARROW });
    const expected = await page.evaluate(() => {
      const inside = document.querySelector("dialog[open]") ?? document;
      const all = inside.querySelectorAll<HTMLElement>("button, input, select, textarea, a[href], [tabindex='0']");
      const usable = [...all].filter(
        (element) =>
          element.checkVisibility({ visibilityProperty: true }) &&
          !element.matches(":disabled, [tabindex='-1']") &&
          !element.closest("[inert]") &&
          !(element instanceof HTMLInputElement && element.type === "radio" && !element.checked),
      );
      usable.forEach((element, index) => (element.dataset.stop = String(index)));
      return usable.length;
    });
    const seen = new Set<string>();
    const unseen: string[] = [];
    for (let at = 0; at < expected + 6 && seen.size < expected; at++) {
      await page.keyboard.press("Tab");
      const { stop, isShown, html } = await page.evaluate(() => {
        const element = document.activeElement as HTMLElement;
        const boxes = [element, element.closest("label"), element.parentElement, element.nextElementSibling];
        const isShown = boxes.some((box) => box && getComputedStyle(box).outlineStyle !== "none");
        return { stop: element.dataset.stop, isShown, html: element.outerHTML.slice(0, 120) };
      });
      if (stop === undefined) continue;
      seen.add(stop);
      if (!isShown) unseen.push(html);
    }
    const missed = await page.evaluate(
      (seen) =>
        [...document.querySelectorAll<HTMLElement>("[data-stop]")]
          .filter((element) => !seen.includes(element.dataset.stop ?? ""))
          .map((element) => element.outerHTML.slice(0, 120)),
      [...seen],
    );
    await page.context().close();
    expect({ missed, unseen }).toEqual({ missed: [], unseen: [] });
  },
);
