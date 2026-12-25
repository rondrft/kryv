import { afterEach, beforeEach, expect, test, vi } from "vitest";

const calls: boolean[] = [];
let answer: Promise<string>;
vi.mock("@tauri-apps/api/core", () => ({
  invoke: (command: string, input?: { hasSecret: boolean }) => {
    if (command !== "cover_screen") return answer;
    calls.push(input!.hasSecret);
    return Promise.resolve();
  },
}));

import { invokeSecret, secret } from "./shield";

beforeEach(() => {
  vi.useFakeTimers();
  calls.length = 0;
});
afterEach(() => void vi.useRealTimers());

test("the window comes back only after the last secret is gone", () => {
  const first = secret();
  const second = secret();
  first();
  vi.runAllTimers();
  expect(calls).toEqual([true]);
  second();
  const third = secret();
  vi.runAllTimers();
  expect(calls).toEqual([true, true]);
  third();
  vi.runAllTimers();
  expect(calls).toEqual([true, true, false]);
});

test("the window comes back if the secret never arrives", async () => {
  answer = Promise.reject(new Error("locked"));
  await expect(invokeSecret("reveal_value")).rejects.toThrow("locked");
  vi.runAllTimers();
  expect(calls).toEqual([false]);
});

test("a secret that is on its way keeps the window hidden", async () => {
  const hide = secret();
  let arrive = (_: string) => {};
  answer = new Promise<string>((resolve) => (arrive = resolve));
  const value = invokeSecret("reveal_value");
  hide();
  vi.runAllTimers();
  expect(calls).toEqual([true]);
  arrive("fake-value-1");
  await value;
  vi.runAllTimers();
  expect(calls).toEqual([true, false]);
});
