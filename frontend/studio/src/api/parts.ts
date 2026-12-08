/**
 * The JSON an artifact of each parser format holds, as `nr-parser` writes it
 * (`crates/nr-parser/src/parsers/<format>/outputs`). The OpenAPI document does not describe an
 * artifact's content, so these are written here, once; change them with the parser's output.
 */

/** A value with every place the page declares it. */
export type Declared<Source extends string = string> = {
  value: string;
  sources: Source[];
};

export type Logo = {
  source: "header" | "home-link" | "json-ld" | "link-icon" | "og:image";
  evidence: string;
  url: string | null;
  /** An inline svg's markup, as the page writes it. */
  markup: string | null;
  alt: string | null;
  width: number | null;
  height: number | null;
  sizes: string | null;
  type: string | null;
  color: string | null;
};

/** How one kind of element looks, as the browser computed it. */
export type Look = {
  color: string | null;
  background: string | null;
  font_families: string[];
  font_size_px: number | null;
  font_weight: number | null;
};

export type BrandingPart = {
  names: Declared[];
  taglines: Declared[];
  logos: Logo[];
  declared_colors: { color: string; source: string }[];
  style: {
    page: Look;
    link: Look | null;
    button: Look | null;
    headings: Record<"h1" | "h2" | "h3" | "h4" | "h5" | "h6", Look | null>;
    palette: { color: string; share: number }[];
    fonts: { families: string[]; share: number }[];
  };
};

export type PageLink = {
  url: string;
  text: string;
  rel: string[];
  site: string;
  places: string[];
  paging: string | null;
};

export type LinksPart = {
  links: PageLink[];
  next: string | null;
  previous: string | null;
};

export type MediaPart = {
  images: {
    url: string | null;
    alt: string | null;
    title: string | null;
    width: number | null;
    height: number | null;
    link: string | null;
  }[];
  videos: {
    url: string | null;
    poster: string | null;
    title: string | null;
    sources: { url: string }[];
  }[];
  audios: {
    url: string | null;
    title: string | null;
    sources: { url: string }[];
  }[];
};

export type FeedsPart = {
  feeds: { url: string; format: string; title: string | null }[];
  sitemaps: { url: string }[];
};

export type TableCell = {
  text: string;
  header: boolean;
  links: { text: string; url: string }[];
  tables: number[];
};

/** A place on a table's grid: the cell starting there, or one spanning into it from `[row, column]`. */
export type TableSlot = TableCell | { spanned_from: [number, number] };

export type TablesPart = {
  tables: {
    kind: "html" | "aria";
    caption: string | null;
    heading: string | null;
    columns: number;
    header_rows: number;
    header_columns: number;
    in: { table: number; row: number; column: number } | null;
    rows: (TableSlot | null)[][];
  }[];
};

export type RecordsPart = {
  lists: {
    path: string;
    kind: string;
    fields: { name: string; kind: string; named_by: string; present: number }[];
    records: Record<string, unknown>[];
  }[];
};

export type SitemapPart = {
  sitemaps: string[];
  urls: string[];
  robots?: string;
};

/** A selector's value: of the first element, of all, or a value a turn of a loop. */
export type SelectedValue = string | null | string[] | SelectedValue[];

export type SelectedPart = {
  values: Record<string, SelectedValue>;
  refound: Record<string, number>;
  failed: Record<string, string>;
};
