import { expect, test } from "vitest";
import { NO_OPTIONS } from "./options";
import { type Draft, toRun } from "./request";

const draft: Draft = {
  mode: "scrape",
  field: "example.com",
  file: null,
  country: "",
  options: NO_OPTIONS,
  formats: ["markdown"],
};

test("a scrape sends its address and formats, and no empty setting", () => {
  expect(toRun(draft)).toEqual({
    mode: "scrape",
    body: { url: "https://example.com", formats: ["markdown"] },
  });
});

test("a scrape sends its max age in milliseconds, 0 included", () => {
  expect(
    toRun({ ...draft, options: { ...NO_OPTIONS, maxAgeSeconds: "0" } }),
  ).toEqual({
    mode: "scrape",
    body: { url: "https://example.com", formats: ["markdown"], max_age_ms: 0 },
  });
  expect(
    toRun({ ...draft, options: { ...NO_OPTIONS, maxAgeSeconds: "3600" } }),
  ).toEqual({
    mode: "scrape",
    body: {
      url: "https://example.com",
      formats: ["markdown"],
      max_age_ms: 3600000,
    },
  });
});

test("a crawl sends each of its settings given, in the API's names", () => {
  expect(
    toRun({
      ...draft,
      mode: "crawl",
      options: {
        ...NO_OPTIONS,
        limit: "50",
        maxDepth: "3",
        under: " https://example.com/docs ",
        includeSubdomains: true,
        sitemap: "only",
        include: "^/docs/\n\n /api/ \n",
        ignoreRobots: true,
        timeoutSeconds: "60",
        // A map's own, which a crawl does not take.
        search: "x",
      },
    }),
  ).toEqual({
    mode: "crawl",
    body: {
      url: "https://example.com",
      formats: ["markdown"],
      limit: 50,
      max_depth: 3,
      under: "https://example.com/docs",
      include_subdomains: true,
      sitemap: "only",
      include: ["^/docs/", "/api/"],
      ignore_robots: true,
      timeout_ms: 60000,
    },
  });
});

test("a map sends its search, and no formats", () => {
  expect(
    toRun({
      ...draft,
      mode: "map",
      options: { ...NO_OPTIONS, search: "blog", limit: "100" },
    }),
  ).toEqual({
    mode: "map",
    body: { url: "https://example.com", limit: 100, search: "blog" },
  });
});

test("a search sends the query as typed, and no time, which it does not take", () => {
  expect(
    toRun({
      ...draft,
      mode: "search",
      field: " web scraping ",
      country: "DE",
      options: {
        ...NO_OPTIONS,
        engine: "duckduckgo",
        limit: "5",
        timeoutSeconds: "30",
      },
    }),
  ).toEqual({
    mode: "search",
    body: {
      query: "web scraping",
      country: "DE",
      engine: "duckduckgo",
      limit: 5,
    },
  });
});

test("a batch sends its addresses, one a line, with its formats and time", () => {
  expect(
    toRun({
      ...draft,
      mode: "batch",
      field: "a.example\n\n https://b.example/x \n",
      options: { ...NO_OPTIONS, timeoutSeconds: "90", limit: "5" },
    }),
  ).toEqual({
    mode: "batch",
    body: {
      urls: ["https://a.example", "https://b.example/x"],
      formats: ["markdown"],
      timeout_ms: 90000,
    },
  });
});

test("a parse sends its file, formats and time, and no country", () => {
  const file = new File(["<p>hi</p>"], "page.html", { type: "text/html" });
  expect(
    toRun({
      ...draft,
      mode: "parse",
      file,
      country: "us",
      options: { ...NO_OPTIONS, timeoutSeconds: "30" },
    }),
  ).toEqual({
    mode: "parse",
    body: { file, formats: ["markdown"], timeout_ms: 30_000 },
  });
});
