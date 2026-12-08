import { readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "vitest";
import { addressesInFile, addressesInText, isAddress } from "./upload";

test("an address is an http(s) URL, or one without its scheme", () => {
  expect(isAddress("https://a.example/x?y=1")).toBe(true);
  expect(isAddress(" example.com/page ")).toBe(true);
  expect(isAddress("url")).toBe(false);
  expect(isAddress("John Smith")).toBe(false);
  expect(isAddress("3.5")).toBe(false);
  expect(isAddress("mailto:a@b.example")).toBe(false);
  expect(isAddress("ftp://a.example")).toBe(false);
});

test("a table's addresses are its cells that are one, row by row", () => {
  const csv = 'name,url,notes\nA,https://a.example,"x, y"\nB,b.example/p,\n\n';
  expect(addressesInText(csv)).toEqual(["https://a.example", "b.example/p"]);
  expect(addressesInText("site\tother\nc.example\td.example\n")).toEqual([
    "c.example",
    "d.example",
  ]);
  expect(addressesInText("e.example\nhttps://f.example\n")).toEqual([
    "e.example",
    "https://f.example",
  ]);
});

test("a workbook's addresses are its cells that are one, sheet by sheet", async () => {
  const bytes = readFileSync(join(import.meta.dirname, "upload.fixture.xlsx"));
  const file = new File([bytes], "sites.xlsx");
  expect(await addressesInFile(file)).toEqual([
    "https://en.wikipedia.org/wiki/Web_scraping",
    "serper.dev",
    "example.com/page",
  ]);
});
