import { render } from "svelte/server";
import { expect, test } from "vitest";
import { Draft } from "../lib/draft.svelte";
import LeaksDialog from "./LeaksDialog.svelte";
import ValueEditor from "./ValueEditor.svelte";
import VariableDialog from "./VariableDialog.svelte";

const file = { id: "f", name: ".env", state: null, changedKeys: [], variables: [] };
const variable = { id: "v", rev: 3, key: "API_TOKEN", description: "What it is" };
const ignore = () => {};

test("editing starts with the value hidden and the description filled in", () => {
  const props = { file, variable, onclose: ignore, ondone: ignore };
  const { body } = render(VariableDialog, { props });
  expect(body).toContain("Edit API_TOKEN");
  expect(body).toContain("Hidden");
  expect(body).toContain("Reveal to edit");
  expect(body).toContain('value="What it is"');
  expect(body).toContain("Delete…");
  expect(body).not.toContain("<textarea");
});

test("a new variable asks for a name and its value", () => {
  const { body } = render(VariableDialog, { props: { file, onclose: ignore, ondone: ignore } });
  expect(body).toContain("Add a variable to .env");
  expect(body).toContain("<span>Name</span>");
  expect(body).toContain("<textarea");
  expect(body).not.toContain("Delete…");
});

test("the value is never part of the markup", () => {
  const draft: Draft = new Draft(ignore);
  draft.reveal("fake-value");
  draft.input("fake-new");
  const props = { draft, onsubmit: ignore, onreveal: async () => "fake-value" };
  for (const isShown of [true, false]) {
    if (!isShown) draft.hide();
    const { body } = render(ValueEditor, { props });
    expect(body.includes("<textarea")).toBe(isShown);
    expect(body).not.toContain("fake");
  }
  draft.clear();
});

test("leaks say where the values are and what to do", () => {
  const leak = { key: "A", file: ".env", path: "a.js", isTracked: false, commit: "abc of 2026-01-01" };
  const report = { leaks: [leak], skipped: ["B"], versions: 3, isIncomplete: true };
  const { body } = render(LeaksDialog, { props: { report, onclose: ignore } });
  expect(body).toContain("only in the history, since abc of 2026-01-01");
  expect(body).toContain("Change these values");
  expect(body).toContain("in the example file: B");
  expect(body).toContain("does not have the whole history");
  const clean = { leaks: [], skipped: [], versions: 3, isIncomplete: false };
  const { body: other } = render(LeaksDialog, { props: { report: clean, onclose: ignore } });
  expect(other).toContain("None of them is in 3 versions");
  expect(other).toContain(">Close</button>");
});
