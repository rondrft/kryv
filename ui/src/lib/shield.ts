import { type InvokeArgs, invoke } from "@tauri-apps/api/core";

/** How long the page may take to draw a secret after it arrives, or to replace one with another. */
const SETTLING = 400;

let shown = 0;
let asking = 0;

function cover(hasSecret: boolean) {
  void invoke("cover_screen", { hasSecret }).catch(() => {});
}

/** A page that loads again does not know what the previous one was showing. */
export const startWithoutSecrets = () => cover(false);

function settle() {
  setTimeout(() => {
    if (shown === 0 && asking === 0) cover(false);
  }, SETTLING);
}

/**
 * Goes on whatever shows a secret: `{@attach secret}`. The window stays out of screenshots while there is one.
 */
export function secret() {
  shown += 1;
  if (shown === 1) cover(true);
  return () => {
    shown -= 1;
    settle();
  };
}

/**
 * Runs a command that brings a secret. The command hides the window before the page has it, so if it fails, or the
 * page does not show it, somebody has to bring the window back.
 */
export async function invokeSecret<T>(command: string, input?: InvokeArgs): Promise<T> {
  asking += 1;
  try {
    return await invoke<T>(command, input);
  } finally {
    asking -= 1;
    settle();
  }
}
