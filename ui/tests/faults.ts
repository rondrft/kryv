/**
 * Looks in the page for what a user would see broken. Runs inside the browser, so it cannot use
 * anything from outside.
 */
export function faults(): string[] {
  const found: string[] = [];
  const dialogs = [...document.querySelectorAll<HTMLElement>("dialog[open]")];
  const root = dialogs.at(-1) ?? document.body;
  const width = document.documentElement.clientWidth;
  const height = document.documentElement.clientHeight;
  const describe = (element: Element) => {
    const text = (element.getAttribute("aria-label") ?? element.textContent ?? "").trim();
    return `<${element.localName} class="${element.getAttribute("class") ?? ""}"> ${text.slice(0, 40)}`;
  };
  /** Whether it is there only for screen readers. */
  const isOnlyRead = (element: Element | null): boolean =>
    element !== null &&
    (getComputedStyle(element).clipPath !== "none" || isOnlyRead(element.parentElement));
  const isShown = (element: Element) =>
    element.checkVisibility({ opacityProperty: true, visibilityProperty: true }) &&
    !element.closest("[inert], svg") &&
    !isOnlyRead(element) &&
    // The slides of the tour wait side by side.
    !element.matches(".track, .viewport");
  /** The closest ancestor that scrolls up and down, which is how the user reaches the element. */
  const scroller = (element: Element | null): Element | null => {
    for (let at = element?.parentElement ?? null; at; at = at.parentElement) {
      if (/auto|scroll/.test(getComputedStyle(at).overflowY)) return at;
    }
    return null;
  };

  const elements = [root, ...root.querySelectorAll<HTMLElement>("*")].filter(isShown);
  for (const element of elements) {
    const box = element.getBoundingClientRect();
    if (box.width === 0 || box.height === 0) continue;
    const style = getComputedStyle(element);
    if (box.left < -1 || box.right > width + 1) found.push(`outside: ${describe(element)}`);
    const isCut = element.scrollWidth > element.clientWidth + 1 && element.clientWidth > 0;
    if (isCut && style.display !== "inline" && !/input|textarea|select/.test(element.localName)) {
      const hasEllipsis = style.textOverflow === "ellipsis" && style.overflowX !== "visible";
      if (!hasEllipsis) found.push(`too wide by ${element.scrollWidth - element.clientWidth}: ${describe(element)}`);
    }
    const isTall = element.scrollHeight > element.clientHeight + 2 && element.clientHeight > 0;
    const isClamped = style.webkitLineClamp !== "none";
    if (isTall && style.overflowY === "hidden" && !isClamped && element !== document.body && style.textOverflow !== "ellipsis") {
      found.push(`cut below: ${describe(element)}`);
    }
  }

  const controls = elements.filter((it) => it.matches("button, input, select, textarea"));
  for (const control of controls) {
    const box = control.getBoundingClientRect();
    if (box.width < 23.5 || box.height < 22.5) found.push(`hard to hit: ${describe(control)}`);
    const isReachable = box.top >= -1 && box.bottom <= height + 1;
    if (!isReachable && !scroller(control)) found.push(`out of reach: ${describe(control)}`);
  }
  for (const [at, one] of controls.entries()) {
    const a = one.getBoundingClientRect();
    for (const other of controls.slice(at + 1)) {
      if (one.contains(other) || other.contains(one) || scroller(one) !== scroller(other)) continue;
      const b = other.getBoundingClientRect();
      const across = Math.min(a.right, b.right) - Math.max(a.left, b.left);
      const down = Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top);
      // The button to show a password is inside its field.
      const isInField = one.localName === "input" && one.parentElement === other.parentElement;
      if (across > 2 && down > 2 && !isInField) {
        found.push(`overlap: ${describe(one)} and ${describe(other)}`);
      }
    }
  }
  return [...new Set(found)];
}
