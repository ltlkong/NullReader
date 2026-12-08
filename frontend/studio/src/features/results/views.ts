import type { Artifact } from "@/api";
import type { Language } from "@/shared/ui";

/** How an artifact is shown, from what it is. */
export type View = "markdown" | "page" | "json" | "image" | "text" | "binary";

export function viewOf(artifact: Artifact): View {
  const type = artifact.content_type.split(";")[0]?.trim() ?? "";
  if (type.startsWith("image/")) return "image";
  if (type === "text/markdown") return "markdown";
  if (type === "text/html") return "page";
  if (type === "application/json") return "json";
  if (
    type.startsWith("text/") ||
    type.endsWith("+xml") ||
    type === "application/xml"
  )
    return "text";
  return "binary";
}

/** The language an artifact's source is coloured as. */
export function languageOf(artifact: Artifact): Language {
  const type = artifact.content_type.split(";")[0]?.trim() ?? "";
  if (type === "application/json") return "json";
  if (type === "text/markdown") return "markdown";
  if (type === "text/html") return "html";
  if (type.endsWith("xml")) return "xml";
  return "text";
}

/** Whether an artifact's content is read as text (not an image, not a binary file). */
export function isText(artifact: Artifact): boolean {
  const view = viewOf(artifact);
  return view !== "image" && view !== "binary";
}

/** JSON text read, or undefined when it is not JSON. */
export function parseJson(text: string): unknown {
  try {
    return JSON.parse(text);
  } catch {
    return undefined;
  }
}

/** A list of addresses (a page's `links`, a map's `links`, a search's `results`), when the JSON is one. */
export type Link = {
  url: string;
  title?: string | null;
  /** A page's link: its text, the site it goes to, where on the page it stands. */
  text?: string | null;
  site?: string | null;
  places?: string[];
  snippet?: string | null;
};

export function linksOf(json: unknown): Link[] | undefined {
  if (typeof json !== "object" || json === null) return undefined;
  const list =
    (json as { links?: unknown; results?: unknown }).links ??
    (json as { results?: unknown }).results;
  if (
    !Array.isArray(list) ||
    !list.every((item) => typeof item?.url === "string")
  )
    return undefined;
  return list as Link[];
}

/** Formats whose name is written otherwise than with a capital first letter. */
const TITLES: Readonly<Record<string, string>> = { html: "HTML" };

/** The name a tab gives a format: `markdown` is Markdown, `html` HTML. */
export function titleOf(format: string): string {
  return TITLES[format] ?? format.charAt(0).toUpperCase() + format.slice(1);
}

/** The file name an artifact downloads as: the end of its storage key. */
export function fileNameOf(artifact: Artifact): string {
  return artifact.storage_key.split("/").pop() ?? artifact.format;
}

/**
 * A page's HTML with a `<base>` first in its head, so that its relative addresses resolve where
 * they did on the web when it is drawn apart from it; its links open in a new tab. The base is the
 * page's own, resolved against its address (a browser takes the first), else its address. The
 * page's own is read from its parsed document: a frame's `srcdoc` holding a `<base>` of its own is
 * an attribute, not the page's. A page whose address is no web address is left as it is.
 */
export function withBase(html: string, address: string): string {
  let url: URL;
  try {
    url = new URL(address);
  } catch {
    return html;
  }
  if (url.protocol !== "http:" && url.protocol !== "https:") return html;
  const own = new DOMParser()
    .parseFromString(html, "text/html")
    .querySelector("base[href]")
    ?.getAttribute("href");
  const href = own === undefined || own === null ? url : new URL(own, url);
  const base = `<base href="${href.href.replaceAll('"', "&quot;")}" target="_blank">`;
  const head = /<head(\s[^>]*)?>/i.exec(html);
  if (!head) return base + html;
  const at = head.index + head[0].length;
  return html.slice(0, at) + base + html.slice(at);
}
