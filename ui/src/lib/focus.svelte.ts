import { tick, untrack } from "svelte";

/** Dialogs on the screen. The page behind them is inert, and so are its messages. */
class Dialogs {
  open = $state(0);

  /** Whoever counts does not depend on the count. */
  count(change: number) {
    this.open = untrack(() => this.open) + change;
  }
}

export const dialogs = new Dialogs();

/** Whether the focus is on nothing, so that moving it takes it from nobody. */
function isLost(): boolean {
  const { activeElement } = document;
  return activeElement === null || activeElement === document.body;
}

/**
 * Puts a focus that was lost at the start of the screen, or on what the user opened last there.
 * Otherwise the keyboard starts over from the window buttons, and a screen reader says nothing.
 */
export async function focusScreen() {
  await tick();
  if (!isLost()) return;
  const opened = document.querySelector<HTMLElement>("main [data-opened]");
  if (opened) return opened.focus();
  const find = (selector: string) => document.querySelector<HTMLElement>(selector);
  const start = find("main h1") ?? find("main");
  if (!start) return;
  start.tabIndex = -1;
  start.focus({ preventScroll: true });
}

/** Opens a dialog, and gives the focus back when it leaves. */
export function modal(dialog: HTMLDialogElement): () => void {
  const before = document.activeElement;
  dialog.showModal();
  // In a short window the browser starts with the part that scrolls, which is only right if there is
  // nothing to use in it.
  const scrolling = document.activeElement;
  if (scrolling?.matches(".body")) {
    scrolling.querySelector<HTMLElement>(":is(input, textarea, select, button):enabled")?.focus();
  }
  dialogs.count(1);
  return async () => {
    dialogs.count(-1);
    // Until the dialog leaves the page, nothing behind it can have the focus.
    await tick();
    if (before instanceof HTMLElement && before.isConnected) before.focus();
    // What opened it may be gone, such as a computer that was removed.
    if (dialogs.open === 0) await focusScreen();
  };
}
