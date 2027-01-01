import { mkdirSync } from "node:fs";
import { afterAll, beforeAll, expect, test } from "vitest";
import { faults } from "./faults";
import { scenes } from "./scenes";
import { Stage } from "./stage";

/** Logical pixels. A zoom or a text size of 200 % halves what a window has. */
const SIZES: [number, number][] = [
  [320, 300],
  [480, 360],
  [640, 420],
  [900, 560],
  [960, 640],
  [1280, 720],
  [1600, 1000],
  [3440, 1392],
];

/** Set it to a folder to keep a picture of everything. */
const { KRYV_PICTURES: pictures } = process.env;

let stage: Stage;
beforeAll(async () => {
  stage = await Stage.open();
  if (pictures) mkdirSync(pictures, { recursive: true });
}, 60_000);
afterAll(() => stage.close(), 60_000);

test.concurrent.for(scenes)("$name fits in every window", { timeout: 60_000 }, async (scene) => {
  const page = await stage.show(scene, { viewport: { width: 1280, height: 720 } });
  const problems: string[] = [];
  for (const [width, height] of SIZES) {
    await page.setViewportSize({ width, height });
    // A frame for the media queries that scripts follow.
    await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => setTimeout(done))));
    const found = await page.evaluate(faults);
    problems.push(...found.map((fault) => `${width}x${height} ${fault}`));
    if (pictures) await page.screenshot({ path: `${pictures}/${scene.name}-${width}x${height}.png` });
  }
  await page.context().close();
  expect(problems).toEqual([]);
});
