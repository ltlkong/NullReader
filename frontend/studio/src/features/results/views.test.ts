import { expect, test } from "vitest";
import { languageOf, linksOf, viewOf, withBase } from "./views";

const artifact = (content_type: string) => ({
  format: "x",
  storage_key: "a/1/x",
  size: 1,
  content_type,
});

test("an artifact is shown by its content type", () => {
  expect(viewOf(artifact("text/markdown; charset=utf-8"))).toBe("markdown");
  expect(viewOf(artifact("image/png"))).toBe("image");
  expect(viewOf(artifact("application/json"))).toBe("json");
  expect(viewOf(artifact("text/html; charset=utf-8"))).toBe("page");
  expect(viewOf(artifact("text/plain"))).toBe("text");
  expect(viewOf(artifact("application/octet-stream"))).toBe("binary");
});

test("a map's links and a search's results read as a list of addresses", () => {
  expect(linksOf({ links: [{ url: "https://a.b", title: "A" }] })).toHaveLength(
    1,
  );
  expect(
    linksOf({ results: [{ url: "https://a.b", snippet: "s" }] }),
  ).toHaveLength(1);
  expect(linksOf({ links: [{ href: "x" }] })).toBeUndefined();
  expect(linksOf([1, 2])).toBeUndefined();
});

test("an artifact's source is coloured by its content type", () => {
  expect(languageOf(artifact("text/html; charset=utf-8"))).toBe("html");
  expect(languageOf(artifact("application/rss+xml"))).toBe("xml");
  expect(languageOf(artifact("text/plain"))).toBe("text");
});

test("a page drawn apart resolves its addresses against its own", () => {
  expect(
    withBase('<html><head lang="en"><title>A</title>', "https://a.b/c/d"),
  ).toBe(
    '<html><head lang="en"><base href="https://a.b/c/d" target="_blank"><title>A</title>',
  );
  expect(withBase("<p>x</p>", "https://a.b/")).toBe(
    '<base href="https://a.b/" target="_blank"><p>x</p>',
  );
  // Its own base comes first, resolved against its address; an address that is no web address adds none.
  expect(withBase('<head><base href="/x/"></head>', "https://a.b/c")).toBe(
    '<head><base href="https://a.b/x/" target="_blank"><base href="/x/"></head>',
  );
  // A frame's own base, in its srcdoc, is not the page's.
  const framed =
    '<head></head><iframe srcdoc="<head><base href=&quot;https://f.b/&quot;>"></iframe>';
  expect(withBase(framed, "https://a.b/c")).toBe(
    `<head><base href="https://a.b/c" target="_blank"></head>${framed.slice(13)}`,
  );
  expect(withBase("<p>x</p>", "an uploaded file")).toBe("<p>x</p>");
});
