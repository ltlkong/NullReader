// The notices of the npm packages Studio's build may bundle: its dependencies
// (not its devDependencies) and theirs, as installed from bun.lock, each with
// its version, its declared license and the license files it ships.
//
//   bun deploy/studio/notices.ts <studio folder with node_modules> <output file>
//
// A dependency that is not installed fails the run: no package is left out
// unnoticed. An optional or peer dependency not installed is not bundled.
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";

type Manifest = {
  name: string;
  version: string;
  license?: string | { type?: string };
  licenses?: { type?: string }[];
  dependencies?: Record<string, string>;
  optionalDependencies?: Record<string, string>;
  peerDependencies?: Record<string, string>;
};

const [rootArg, out] = process.argv.slice(2);
if (!rootArg || !out) throw new Error("usage: notices.ts <studio folder> <output file>");
const root = resolve(rootArg);

const manifest = (dir: string): Manifest =>
  JSON.parse(readFileSync(join(dir, "package.json"), "utf8"));

/** Where `name` is installed as seen from `from`, as Node resolves it. */
function installed(from: string, name: string): string | undefined {
  for (let dir = from; ; dir = dirname(dir)) {
    const candidate = join(dir, "node_modules", name);
    if (existsSync(join(candidate, "package.json"))) return candidate;
    if (dir === root || dirname(dir) === dir) return undefined;
  }
}

function license(m: Manifest): string {
  if (typeof m.license === "string") return m.license;
  if (m.license?.type) return m.license.type;
  const listed = (m.licenses ?? []).map((l) => l.type).filter(Boolean);
  return listed.length > 0 ? listed.join(" OR ") : "not declared";
}

const found = new Map<string, Manifest>();
const queue: string[] = [root];
while (queue.length > 0) {
  const dir = queue.shift() as string;
  const m = manifest(dir);
  const wanted: [string, boolean][] = [
    ...Object.keys(m.dependencies ?? {}).map((n): [string, boolean] => [n, true]),
    ...Object.keys(m.optionalDependencies ?? {}).map((n): [string, boolean] => [n, false]),
    ...Object.keys(m.peerDependencies ?? {}).map((n): [string, boolean] => [n, false]),
  ];
  for (const [name, required] of wanted) {
    const at = installed(dir, name);
    if (!at) {
      if (required) throw new Error(`${m.name}: its dependency ${name} is not installed`);
      continue;
    }
    if (!found.has(at)) {
      found.set(at, manifest(at));
      queue.push(at);
    }
  }
}

const sections = [...found.entries()]
  .sort(([, a], [, b]) => `${a.name}@${a.version}`.localeCompare(`${b.name}@${b.version}`))
  .filter(([, m], i, all) => i === 0 || `${all[i - 1][1].name}@${all[i - 1][1].version}` !== `${m.name}@${m.version}`)
  .map(([dir, m]) => {
    const files = readdirSync(dir)
      .filter((f) => /^(licen[cs]e|copying|notice)/i.test(f))
      .sort();
    const texts = files.map((f) => readFileSync(join(dir, f), "utf8").trim());
    const body = texts.length > 0 ? texts.join("\n\n") : "(the package ships no license file)";
    return `${m.name}@${m.version}\nLicense: ${license(m)}\n\n${body}`;
  });

writeFileSync(
  out,
  `Third-party notices of NullReader Studio: the npm packages its build may bundle, ${sections.length} of them.\n\n` +
    sections.join(`\n\n${"-".repeat(72)}\n\n`) +
    "\n",
);
console.log(`notices of ${sections.length} packages written to ${out}`);
