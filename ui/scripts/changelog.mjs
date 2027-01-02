// Writes what changed from the messages of the commits.

const TITLES = [
  ["breaking", "Changes that need attention"],
  ["feat", "Added"],
  ["fix", "Fixed"],
  ["perf", "Faster"],
];

/** Reads `git log --format=%s%x00%b%x01`. Only what a user notices is in the list. */
export function entries(log) {
  const found = new Map(TITLES.map(([kind]) => [kind, []]));
  for (const commit of log.split("\x01")) {
    const [subject, body = ""] = commit.trim().split("\x00");
    const match = /^(\w+)(?:\(([^)]+)\))?(!)?: (.+)$/.exec(subject);
    if (!match) continue;
    const [, type, scope, mark, text] = match;
    const breaking = /^BREAKING[ -]CHANGE: ([\s\S]+)/m.exec(body)?.[1].trim();
    const kind = mark || breaking ? "breaking" : type;
    const sentence = (breaking ?? text).replace(/\s+/g, " ").replace(/\.$/, "");
    const capital = sentence.charAt(0).toUpperCase() + sentence.slice(1);
    found.get(kind)?.push(scope ? `${capital} (${scope})` : capital);
  }
  return found;
}

export function section(version, date, log) {
  const found = entries(log);
  const parts = TITLES.filter(([kind]) => found.get(kind).length).map(
    ([kind, title]) => `### ${title}\n\n${[...new Set(found.get(kind))].map((it) => `- ${it}`).join("\n")}`,
  );
  return `## ${version} - ${date}\n\n${parts.join("\n\n") || "Only internal changes."}\n`;
}

const HEADER = "# Changelog\n\nWhat a user notices in each version.\n";

/** Puts a section before the others. */
export function add(changelog, text) {
  const version = /^## (\S+)/.exec(text)[1];
  const old = changelog || HEADER;
  if (sectionOf(old, version)) throw new Error(`the changelog already has ${version}`);
  const at = old.search(/^## /m);
  return at < 0 ? `${old.trimEnd()}\n\n${text}` : `${old.slice(0, at)}${text}\n${old.slice(at)}`;
}

/** The title of what is written before its version exists. */
const PENDING = /^## \S+ - not released yet$/m;

/** Gives its version to what was already written by hand, or puts a section before the others. */
export function start(changelog, text) {
  const title = text.slice(0, text.indexOf("\n"));
  if (!PENDING.test(changelog)) return add(changelog, text);
  const named = changelog.replace(PENDING, "");
  if (sectionOf(named, /^## (\S+)/.exec(title)[1])) throw new Error("the changelog already has that version");
  return changelog.replace(PENDING, () => title);
}

export const isPending = (changelog, version) => changelog.includes(`\n## ${version} - not released yet\n`);

/** One line for each paragraph, because the page of a release breaks the line where the file does. */
export const unwrap = (text) => text.replace(/([^\n])\n(?![\n#]|- )[ ]*/g, "$1 ");

/** The text of a version, without its title. */
export function sectionOf(changelog, version) {
  const parts = changelog.split(/^## /m).slice(1);
  const part = parts.find((it) => it.split(/\s/, 1)[0] === version);
  return part?.slice(part.indexOf("\n")).trim();
}
