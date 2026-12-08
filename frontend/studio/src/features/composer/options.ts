import type { Mode } from "./modes";

/** How a crawl or a map uses the site's sitemaps; empty: the gateway's default (`include`). */
export type SitemapUse = "" | "include" | "only" | "skip";

/** A request's settings beyond its address, as typed; one left empty is not sent. */
export type Options = {
  timeoutSeconds: string;
  /** The oldest stored page a scrape takes; 0 takes none. */
  maxAgeSeconds: string;
  limit: string;
  maxDepth: string;
  under: string;
  includeSubdomains: boolean;
  sitemap: SitemapUse;
  /** Regular expressions, one a line. */
  include: string;
  exclude: string;
  ignoreRobots: boolean;
  search: string;
  engine: string;
};

export const NO_OPTIONS: Options = {
  timeoutSeconds: "",
  maxAgeSeconds: "",
  limit: "",
  maxDepth: "",
  under: "",
  includeSubdomains: false,
  sitemap: "",
  include: "",
  exclude: "",
  ignoreRobots: false,
  search: "",
  engine: "",
};

/** The settings each mode's request takes, in the order they are shown (the API's request types). */
export const OPTIONS_OF: Record<Mode, readonly (keyof Options)[]> = {
  scrape: ["maxAgeSeconds", "timeoutSeconds"],
  crawl: [
    "limit",
    "maxDepth",
    "under",
    "includeSubdomains",
    "sitemap",
    "include",
    "exclude",
    "ignoreRobots",
    "timeoutSeconds",
  ],
  map: [
    "limit",
    "search",
    "under",
    "includeSubdomains",
    "sitemap",
    "timeoutSeconds",
  ],
  // A search takes no time of its own.
  search: ["engine", "limit"],
  batch: ["timeoutSeconds"],
  parse: ["timeoutSeconds"],
};

/** A mode's `limit`: what the gateway takes when none is given, and the most it allows. */
export const LIMITS: Partial<Record<Mode, { default: number; most: number }>> =
  {
    crawl: { default: 10, most: 1_000 },
    map: { default: 5_000, most: 100_000 },
    search: { default: 10, most: 50 },
  };

/** A crawl's `max_depth` when it gives none. */
export const DEPTH_DEFAULT = 2;

/** The search engines the deployment reads natively; a registered search API is named as typed. */
export const ENGINES = ["bing", "duckduckgo"] as const;

/** How many of the mode's settings are set. */
export function optionsSet(mode: Mode, options: Options): number {
  return OPTIONS_OF[mode].filter((key) => isSet(options[key])).length;
}

/** The mode's settings that are set, as the request's fields. */
export function optionsBody(
  mode: Mode,
  options: Options,
): Record<string, unknown> {
  const body: Record<string, unknown> = {};
  for (const key of OPTIONS_OF[mode]) {
    const value = options[key];
    if (!isSet(value)) continue;
    switch (key) {
      case "timeoutSeconds":
        body.timeout_ms = Number(value) * 1000;
        break;
      case "maxAgeSeconds":
        body.max_age_ms = Number(value) * 1000;
        break;
      case "limit":
        body.limit = Number(value);
        break;
      case "maxDepth":
        body.max_depth = Number(value);
        break;
      case "includeSubdomains":
        body.include_subdomains = true;
        break;
      case "ignoreRobots":
        body.ignore_robots = true;
        break;
      case "include":
      case "exclude":
        body[key] = lines(value as string);
        break;
      default:
        body[key] = (value as string).trim();
    }
  }
  return body;
}

function isSet(value: string | boolean): boolean {
  return typeof value === "boolean" ? value : value.trim() !== "";
}

function lines(text: string): string[] {
  return text
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => line !== "");
}
