import type { Run } from "@/api";
import type { Mode } from "./modes";
import { type Options, optionsBody } from "./options";
import { toUrl } from "./url";

/** A batch's addresses as typed: one a line, blank lines left out, each made a full address. */
export function addressesOf(field: string): string[] {
  return field
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => line !== "")
    .map(toUrl);
}

/** What the composer holds. */
export type Draft = {
  mode: Mode;
  field: string;
  /** A parse's file. */
  file: File | null;
  country: string;
  options: Options;
  formats: string[];
};

/**
 * The request the draft makes. Settings left empty are not sent: the gateway's defaults apply. A
 * parse is made only with its file chosen (the run button waits for it).
 */
export function toRun(draft: Draft): Run {
  const common = {
    ...(draft.country ? { country: draft.country } : {}),
    ...optionsBody(draft.mode, draft.options),
  };
  const url = toUrl(draft.field);
  switch (draft.mode) {
    case "scrape":
      return {
        mode: "scrape",
        body: { url, formats: draft.formats, ...common },
      };
    case "crawl":
      return {
        mode: "crawl",
        body: { url, formats: draft.formats, ...common },
      };
    case "map":
      return { mode: "map", body: { url, ...common } };
    case "search":
      return { mode: "search", body: { query: draft.field.trim(), ...common } };
    case "batch":
      return {
        mode: "batch",
        body: {
          urls: addressesOf(draft.field),
          formats: draft.formats,
          ...common,
        },
      };
    case "parse":
      // A file has no address, so no country: only its formats and its time.
      return {
        mode: "parse",
        body: {
          file: draft.file as File,
          formats: draft.formats,
          ...optionsBody(draft.mode, draft.options),
        },
      };
  }
}
