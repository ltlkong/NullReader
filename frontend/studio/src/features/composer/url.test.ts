import { expect, test } from "vitest";
import { toUrl, withoutScheme } from "./url";

test("a pasted scheme is dropped from the field", () => {
  expect(withoutScheme(" https://news.ycombinator.com ")).toBe(
    "news.ycombinator.com",
  );
  expect(withoutScheme("HTTP://a.b")).toBe("a.b");
});

test("the request's URL is absolute, and empty when the field is", () => {
  expect(toUrl("example.com/a?b=1")).toBe("https://example.com/a?b=1");
  expect(toUrl("")).toBe("");
});
