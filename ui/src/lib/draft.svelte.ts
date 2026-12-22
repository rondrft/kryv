/** How long a value stays on the screen. */
export const VISIBLE = 15_000;

/** Names that an env file can hold. The application checks them again. */
export function isName(text: string): boolean {
  return /^[A-Za-z0-9_.-]+$/.test(text);
}

/**
 * The value that the user is writing. The page only holds it while `isShown`; what the user wrote
 * stays here until the editor closes, so that hiding it loses nothing.
 */
export class Draft {
  isShown = $state(false);
  isChanged = $state(false);

  #text = "";
  /** What the text was before the user touched it. */
  #start = "";
  #hasWindowsLines = false;
  #timer = 0;
  #onexpire: () => void;

  /** `onexpire` has to call `hide`. */
  constructor(onexpire: () => void) {
    this.#onexpire = onexpire;
  }

  /** The text for the editor, whose lines always end in `\n`. */
  get text(): string {
    return this.#text;
  }

  /** The new value, or `null` if the user did not change it. */
  get value(): string | null {
    if (!this.isChanged) return null;
    return this.#hasWindowsLines ? this.#text.replaceAll("\n", "\r\n") : this.#text;
  }

  /** Shows the stored value to edit it. */
  reveal(value: string) {
    const text = value.replaceAll("\r\n", "\n");
    // Without this, an edit would change the line ends of the whole value.
    this.#hasWindowsLines = text !== value && !/(^|[^\r])\n/.test(value);
    this.#begin(text.replaceAll("\r", "\n"));
  }

  /** Starts from nothing, without showing the stored value. */
  replace() {
    this.#hasWindowsLines = false;
    this.#begin("");
  }

  /** Shows again what the user wrote. */
  show() {
    this.isShown = true;
    this.#wait();
  }

  input(text: string) {
    this.#text = text;
    this.isChanged = text !== this.#start;
    this.#wait();
  }

  hide() {
    clearTimeout(this.#timer);
    this.isShown = false;
    if (!this.isChanged) this.#text = this.#start = "";
  }

  clear() {
    this.isChanged = false;
    this.hide();
  }

  #begin(text: string) {
    this.#text = this.#start = text;
    this.isChanged = false;
    this.show();
  }

  /** Typing keeps the value on the screen. An empty editor shows nothing to hide. */
  #wait() {
    clearTimeout(this.#timer);
    if (this.#text !== "") this.#timer = setTimeout(this.#onexpire, VISIBLE) as unknown as number;
  }
}
