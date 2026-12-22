import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { Draft, isName, VISIBLE } from "./draft.svelte";

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

function open(): Draft {
  const draft: Draft = new Draft(() => draft.hide());
  return draft;
}

test("a revealed value is hidden and forgotten after a while", () => {
  const draft = open();
  draft.reveal("fake-value");
  expect(draft.text).toBe("fake-value");
  vi.advanceTimersByTime(VISIBLE - 1);
  expect(draft.isShown).toBe(true);
  vi.advanceTimersByTime(1);
  expect(draft.isShown).toBe(false);
  expect(draft.text).toBe("");
  expect(draft.value).toBeNull();
});

test("typing keeps the value on the screen, and hiding it does not lose it", () => {
  const draft = open();
  draft.reveal("fake-value");
  vi.advanceTimersByTime(VISIBLE - 1);
  draft.input("fake-new");
  vi.advanceTimersByTime(VISIBLE - 1);
  expect(draft.isShown).toBe(true);
  vi.advanceTimersByTime(1);
  expect(draft.isShown).toBe(false);
  expect(draft.value).toBe("fake-new");
  draft.show();
  expect(draft.text).toBe("fake-new");
  draft.clear();
  expect([draft.text, draft.value, draft.isShown]).toEqual(["", null, false]);
});

test("a value that ends as it was is not a change", () => {
  const draft = open();
  draft.reveal("fake");
  draft.input("fake-new");
  expect(draft.isChanged).toBe(true);
  draft.input("fake");
  expect(draft.value).toBeNull();
  draft.replace();
  expect(draft.value).toBeNull();
  draft.input("other");
  expect(draft.value).toBe("other");
});

test("a value can be emptied", () => {
  const draft = open();
  draft.reveal("fake");
  draft.input("");
  expect(draft.value).toBe("");
});

test("an editor without text stays open", () => {
  const draft = open();
  draft.replace();
  vi.advanceTimersByTime(10 * VISIBLE);
  expect(draft.isShown).toBe(true);
});

test("line ends survive an edit", () => {
  const cases: [string, string, string][] = [
    ["a\r\nb\r\n", "a\nb\n", "a\r\nb\r\nx"],
    ["a\nb\n", "a\nb\n", "a\nb\nx"],
    // Mixed ends cannot be told apart after an edit.
    ["a\r\nb\n", "a\nb\n", "a\nb\nx"],
  ];
  for (const [value, text, edited] of cases) {
    const draft = open();
    draft.reveal(value);
    expect(draft.text).toBe(text);
    expect(draft.value).toBeNull();
    draft.input(`${text}x`);
    expect(draft.value).toBe(edited);
  }
});

test("quotes and other marks are part of the value", () => {
  const draft = open();
  draft.replace();
  const value = `"it's" \`#\` \\n $A = `;
  draft.input(value);
  expect(draft.value).toBe(value);
});

test("names follow the rules of the env files", () => {
  for (const name of ["A", "db.host", "MY-KEY", "_1", "9"]) expect(isName(name)).toBe(true);
  for (const name of ["", " A", "A B", "A=1", "#A", "Ñ", "A\n"]) expect(isName(name)).toBe(false);
});
