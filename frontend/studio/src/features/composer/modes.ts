/** The requests the composer makes; each is named in the language shown (`modes.<mode>`). */
export const MODES = [
  "scrape",
  "crawl",
  "map",
  "search",
  "batch",
  "parse",
] as const;

export type Mode = (typeof MODES)[number];

/** The mode a text names, if it names one. */
export function modeOf(value: string | null): Mode | undefined {
  return MODES.find((mode) => mode === value);
}
