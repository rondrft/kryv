import { prefersReducedMotion } from "svelte/motion";
import { crossfade, type TransitionConfig } from "svelte/transition";

/** The `--ease` curve, cubic-bezier(0.2, 0.8, 0.2, 1), for transitions that run from scripts. */
export function ease(time: number): number {
  let low = 0;
  let high = 1;
  for (let step = 0; step < 16; step++) {
    const middle = (low + high) / 2;
    if (0.6 * middle * (1 - middle) + middle ** 3 < time) low = middle;
    else high = middle;
  }
  return 1 - (1 - low) ** 2 * (1 - 0.4 * low);
}

/** Fades and settles into place. Without motion, it only fades. */
export function settle(
  _: Element,
  { y = 0, scale = 1, duration = 180 }: { y?: number; scale?: number; duration?: number },
): TransitionConfig {
  const isStill = prefersReducedMotion.current;
  return {
    duration,
    easing: ease,
    css: (t, u) =>
      isStill
        ? `opacity: ${t}`
        : `opacity: ${t}; transform: translateY(${u * y}px) scale(${1 - u * (1 - scale)})`,
  };
}

/** Slides a marker from one option to the next. */
export function slider() {
  return crossfade({ duration: () => (prefersReducedMotion.current ? 0 : 200), easing: ease });
}

/** Changes the page with a crossfade. A hidden page has nothing to animate. */
export function transition(update: () => void) {
  if (document.hidden) {
    update();
    return;
  }
  // It rejects when the window hides halfway, and by then the page has changed anyway.
  document.startViewTransition(update).ready.catch(() => {});
}
