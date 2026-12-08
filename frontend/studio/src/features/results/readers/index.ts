import { createElement, type ReactNode } from "react";
import type {
  BrandingPart,
  FeedsPart,
  LinksPart,
  MediaPart,
  RecordsPart,
  SelectedPart,
  SitemapPart,
  TablesPart,
} from "@/api";
import { linksOf } from "../views";
import { BrandingReader } from "./BrandingReader";
import {
  FeedsReader,
  LinksReader,
  SelectedReader,
  SitemapReader,
} from "./ListsReaders";
import { MediaReader } from "./MediaReader";
import { RecordsReader } from "./RecordsReader";
import { TablesReader } from "./TablesReader";

/** Whether the JSON is an object holding `keys`: an artifact read as its format says only then. */
function holds(json: unknown, ...keys: string[]): boolean {
  return (
    typeof json === "object" &&
    json !== null &&
    !Array.isArray(json) &&
    keys.every((key) => key in json)
  );
}

/** A JSON artifact drawn as what its format is; none for one that has no reader (Source alone). */
export function readerOf(format: string, json: unknown): ReactNode | undefined {
  switch (format) {
    case "branding":
      return holds(json, "names", "logos", "style")
        ? createElement(BrandingReader, { part: json as BrandingPart })
        : undefined;
    case "tables":
      return holds(json, "tables")
        ? createElement(TablesReader, { part: json as TablesPart })
        : undefined;
    case "records":
      return holds(json, "lists")
        ? createElement(RecordsReader, { part: json as RecordsPart })
        : undefined;
    case "media":
      return holds(json, "images", "videos", "audios")
        ? createElement(MediaReader, { part: json as MediaPart })
        : undefined;
    case "feeds":
      return holds(json, "feeds", "sitemaps")
        ? createElement(FeedsReader, { part: json as FeedsPart })
        : undefined;
    case "sitemap":
      return holds(json, "sitemaps", "urls")
        ? createElement(SitemapReader, { part: json as SitemapPart })
        : undefined;
    case "selected":
      return holds(json, "values", "refound", "failed")
        ? createElement(SelectedReader, { part: json as SelectedPart })
        : undefined;
  }
  // A page's links, a map's pages, a search's results: a list of addresses.
  const links = linksOf(json);
  if (!links) return undefined;
  const paging = holds(json, "next") ? (json as LinksPart) : undefined;
  return createElement(LinksReader, {
    links,
    next: paging?.next,
    previous: paging?.previous,
  });
}
