import { createServer, type ViteDevServer } from "vite";
import type { Browser, BrowserContextOptions, Page } from "playwright-core";
import { answers, install } from "./backend";
import { launch } from "./browser";
import type { Scene } from "./scenes";

export type Options = BrowserContextOptions & { isDark?: boolean };

/** The interface in a real browser, with invented data in the place of the application. */
export class Stage {
  /** What went wrong in the pages, which no check of one scene would notice. */
  readonly errors: string[] = [];

  private constructor(
    private readonly server: ViteDevServer,
    private readonly browser: Browser,
    private readonly url: string,
  ) {}

  static async open(): Promise<Stage> {
    const server = await createServer({
      server: { port: 0, strictPort: false, host: "127.0.0.1", hmr: false, watch: null },
      logLevel: "error",
    });
    await server.listen();
    const url = server.resolvedUrls?.local[0];
    if (!url) throw new Error("the pages are not being served");
    const browser = await launch();
    // The server compiles the interface for the first page, which in a slow computer takes longer than a test waits.
    const first = await browser.newPage();
    await first.goto(url, { timeout: 50_000 });
    await first.close();
    return new Stage(server, browser, url);
  }

  async close() {
    await this.browser.close();
    await this.server.close();
    if (this.errors.length) throw new Error(this.errors.join("\n"));
  }

  /** Opens a scene in a window of its own, without waiting for the animations. */
  async show(scene: Scene, { isDark = true, ...options }: Options): Promise<Page> {
    const context = await this.browser.newContext({ reducedMotion: "reduce", ...options });
    const page = await context.newPage();
    page.setDefaultTimeout(30_000);
    page.on("pageerror", (error) => this.errors.push(`${scene.name}: ${error.message}`));
    page.on("console", (message) => {
      if (message.type() === "error") this.errors.push(`${scene.name}: ${message.text()}`);
    });
    await page.addInitScript(install, { answers: { ...answers, ...scene.answers }, isDark });
    if (scene.isNew) await page.addInitScript(() => localStorage.setItem("kryv.tour", "pending"));
    await page.route("**/favicon.ico", (route) => route.fulfill({ status: 204 }));
    await page.goto(this.url);
    await page.locator("body.ready").waitFor();
    await scene.go?.(page);
    await settled(page);
    return page;
  }
}

/** Waits for the transitions that are left. */
export async function settled(page: Page) {
  await page.waitForTimeout(50);
  await page.waitForFunction(() =>
    document.getAnimations().every(({ playState }) => playState !== "running"),
  );
}
