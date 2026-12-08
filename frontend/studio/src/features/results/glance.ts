import { parse } from "yaml";

/** The glance a page's Markdown opens with (its YAML front matter), and the Markdown after it. */
export type Glance = Record<string, unknown>;

const FRONT_MATTER = /^---\r?\n([\s\S]*?)\r?\n---[ \t]*(?:\r?\n|$)/;

export function splitGlance(markdown: string): {
  glance?: Glance;
  body: string;
} {
  const match = FRONT_MATTER.exec(markdown);
  if (!match) return { body: markdown };
  const body = markdown.slice(match[0].length);
  try {
    const read: unknown = parse(match[1] ?? "");
    return typeof read === "object" && read !== null && !Array.isArray(read)
      ? { glance: read as Glance, body }
      : { body };
  } catch {
    // A glance that is not YAML is shown as the Markdown it came in.
    return { body: markdown };
  }
}
