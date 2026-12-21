import { expect, test } from "vitest";
import { LABELS, moveFor, SLIDES, step, TourMemory } from "./tour";

class MemoryStorage {
  values = new Map<string, string>();
  getItem(key: string) {
    return this.values.get(key) ?? null;
  }
  setItem(key: string, value: string) {
    this.values.set(key, value);
  }
}

test("the tour moves one slide at a time and ends after the last", () => {
  const count = SLIDES.length;
  expect(step(0, "next")).toBe(1);
  expect(step(0, "back")).toBe(0);
  expect(step(3, "back")).toBe(2);
  expect(step(count - 2, "next")).toBe(count - 1);
  expect(step(count - 1, "next")).toBeNull();
  expect(step(2, "close")).toBeNull();
  expect(step(0, "forward")).toBe(1);
  expect(step(count - 1, "forward")).toBe(count - 1);
});

test("keys map to moves and others are left alone", () => {
  expect(moveFor("ArrowRight")).toBe("forward");
  expect(moveFor("Enter")).toBe("next");
  expect(moveFor("ArrowLeft")).toBe("back");
  expect(moveFor("Escape")).toBe("close");
  for (const key of ["Tab", " ", "ArrowUp", "a", "Home"]) expect(moveFor(key)).toBeNull();
});

test("the tour is offered once per computer", () => {
  const storage = new MemoryStorage();
  const memory = new TourMemory(storage);
  expect(memory.isPending).toBe(false);
  memory.offer();
  expect(memory.isPending).toBe(true);
  memory.seen();
  expect(memory.isPending).toBe(false);
  memory.offer();
  expect(memory.isPending).toBe(false);
});

test("a storage that fails never breaks the tour", () => {
  const broken = {
    getItem: () => {
      throw new Error("denied");
    },
    setItem: () => {
      throw new Error("denied");
    },
  };
  const memory = new TourMemory(broken);
  expect(() => memory.offer()).not.toThrow();
  expect(memory.isPending).toBe(false);
  expect(() => memory.seen()).not.toThrow();
});

test("every slide has a short title, one or two sentences and a label for its dot", () => {
  expect(SLIDES.length).toBeGreaterThanOrEqual(5);
  expect(SLIDES.length).toBeLessThanOrEqual(6);
  for (const [index, slide] of SLIDES.entries()) {
    expect(slide.title.split(" ").length).toBeLessThanOrEqual(6);
    const sentences = slide.text.split(/[.!?](\s|$)/).filter((part) => part.trim().length > 1);
    expect(sentences.length).toBeGreaterThanOrEqual(1);
    expect(sentences.length).toBeLessThanOrEqual(2);
    expect(LABELS.dot(index, slide.title)).toContain(slide.title);
  }
  expect(new Set(SLIDES.map((slide) => slide.art)).size).toBe(SLIDES.length);
});
