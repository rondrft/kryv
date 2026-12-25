import { expect, test } from "vitest";
import type { Project } from "./api";
import { ago, count, countdown, list, megabytes, status, untilNextTick } from "./text";

test("counts and lists read naturally", () => {
  expect(count(1, "file")).toBe("1 file");
  expect(count(0, "file")).toBe("0 files");
  expect(list([])).toBe("");
  expect(list([".env"])).toBe(".env");
  expect(list([".env", ".env.local", ".env.test"])).toBe(".env, .env.local and .env.test");
  expect([megabytes(12_400_000), megabytes(1)]).toEqual(["12 MB", "1 MB"]);
});

test("times are relative", () => {
  const now = 1_000_000_000_000;
  expect(ago(now, now)).toBe("just now");
  expect(ago(now + 5000, now)).toBe("just now");
  expect(ago(now - 120_000, now)).toBe("2 minutes ago");
  expect(ago(now - 86_400_000, now)).toBe("yesterday");
  expect(ago(now - 21 * 86_400_000, now)).toBe("3 weeks ago");
});

test("the countdown shows seconds only in the last minute", () => {
  expect(countdown(900)).toBe("15 min");
  expect(countdown(840)).toBe("14 min");
  expect(countdown(61)).toBe("2 min");
  expect(countdown(60)).toBe("60 s");
  expect(countdown(0.2)).toBe("1 s");
  expect(countdown(-3)).toBe("0 s");
});

test("the countdown wakes up only when the text changes", () => {
  for (const seconds of [900, 850.5, 61, 60, 59.5, 1]) {
    const wait = untilNextTick(seconds);
    const before = countdown(seconds - wait / 1000 + 0.002);
    const after = countdown(seconds - wait / 1000 - 0.002);
    expect(before).toBe(countdown(seconds));
    expect(after).not.toBe(before);
  }
});

test("a status says what needs attention", () => {
  const project = { status: "different", affected: [".env"], changedAt: 0 } as unknown as Project;
  expect(status(project, 0).text).toBe("File on disk differs from vault");
  project.affected = [".env", ".env.local"];
  expect(status(project, 0).text).toBe("2 files on disk differ from vault");
  project.status = "missing";
  expect(status(project, 0)).toEqual({
    tone: "warning",
    text: "2 variables missing vs .env.example",
  });
});
