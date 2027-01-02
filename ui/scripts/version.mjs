// The versions that Kryv can have: three numbers, and `-alpha.N`, `-beta.N` or `-rc.N` if it is a preview.
// `crates/kryv-update/src/version.rs` accepts the same ones.

const STAGES = ["alpha", "beta", "rc"];
const NUMBER = "(0|[1-9]\\d{0,8})";
const FORM = new RegExp(`^${NUMBER}\\.${NUMBER}\\.${NUMBER}(?:-(${STAGES.join("|")})\\.${NUMBER})?$`);

function parts(version) {
  const match = FORM.exec(version);
  if (!match) throw new Error("the version has to be as 1.2.3 or 1.2.3-beta.1");
  const [, major, minor, patch, stage, number] = match;
  // The final version comes after all of its previews.
  return [major, minor, patch, stage ? STAGES.indexOf(stage) : STAGES.length, number ?? 0].map(Number);
}

/** Fails if it is not a version of Kryv. */
export const checkVersion = (version) => void parts(version);

/** Whether it comes before the final version with the same numbers. */
export const isPreview = (version) => parts(version)[3] < STAGES.length;

/** Whether the first one is later than the second one. */
export function isLater(version, other) {
  const [a, b] = [parts(version), parts(other)];
  const at = a.findIndex((it, i) => it !== b[i]);
  return at >= 0 && a[at] > b[at];
}
