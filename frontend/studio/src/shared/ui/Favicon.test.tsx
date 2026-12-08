import { render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { Favicon, faviconGuesses, findFavicon } from "./Favicon";

/** The addresses asked for, and those that load. */
let asked: string[] = [];
let present = new Set<string>();

/** A stand-in for the browser's image: it loads when its address is present, else fails. */
class FakeImage {
  onload: (() => void) | null = null;
  onerror: (() => void) | null = null;
  referrerPolicy = "";
  set src(source: string) {
    asked.push(source);
    queueMicrotask(() =>
      present.has(source) ? this.onload?.() : this.onerror?.(),
    );
  }
}

beforeEach(() => {
  asked = [];
  present = new Set();
  vi.stubGlobal("Image", FakeImage);
});
afterEach(() => vi.unstubAllGlobals());

test("the guesses are the usual places at the address's origin", () => {
  expect(faviconGuesses("https://serper.dev/pricing?x=1")).toEqual([
    "https://serper.dev/favicon.ico",
    "https://serper.dev/favicon.png",
    "https://serper.dev/apple-touch-icon.png",
  ]);
  expect(faviconGuesses("data:text/html,hi")).toEqual([]);
  expect(faviconGuesses("not an address")).toEqual([]);
});

test("the first guess that loads is kept, and an origin is asked once", async () => {
  present.add("https://one.test/favicon.png");
  const [first, second] = await Promise.all([
    findFavicon("https://one.test/a"),
    findFavicon("https://one.test/b"),
  ]);
  expect(first).toBe("https://one.test/favicon.png");
  expect(second).toBe(first);
  expect(await findFavicon("https://one.test/c")).toBe(first);
  expect(asked).toEqual([
    "https://one.test/favicon.ico",
    "https://one.test/favicon.png",
  ]);
});

test("an origin whose guesses all fail draws nothing and is not asked again", async () => {
  expect(await findFavicon("https://none.test")).toBeNull();
  expect(await findFavicon("https://none.test/other")).toBeNull();
  expect(asked).toHaveLength(3);
});

test("the icon found is drawn", async () => {
  present.add("https://drawn.test/favicon.ico");
  const { container } = render(<Favicon address="https://drawn.test/page" />);
  await screen.findByRole("presentation");
  expect(container.querySelector("img")?.getAttribute("src")).toBe(
    "https://drawn.test/favicon.ico",
  );
});

test("a globe stands in its place while none is found", async () => {
  const { container } = render(<Favicon address="https://bare.test/page" />);
  expect(container.querySelector("svg")).not.toBeNull();
  await findFavicon("https://bare.test/page");
  expect(container.querySelector("img")).toBeNull();
  expect(container.querySelector("svg")).not.toBeNull();
});
