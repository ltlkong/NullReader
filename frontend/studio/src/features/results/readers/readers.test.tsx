import { render, screen } from "@testing-library/react";
import { expect, test } from "vitest";
import { readerOf } from ".";
import { TablesReader } from "./TablesReader";

test("an artifact is read as its format only when its JSON holds that format's shape", () => {
  expect(readerOf("tables", { tables: [] })).toBeDefined();
  expect(readerOf("tables", { rows: [] })).toBeUndefined();
  expect(readerOf("branding", { names: [] })).toBeUndefined();
  expect(
    readerOf("links", { links: [{ url: "https://a.b", text: "A" }] }),
  ).toBeDefined();
  expect(readerOf("html", "<p>")).toBeUndefined();
});

test("a table's cell spans the places that name it", () => {
  const cell = (text: string, header = false) => ({
    text,
    header,
    links: [],
    tables: [],
  });
  render(
    <TablesReader
      part={{
        tables: [
          {
            kind: "html",
            caption: "Prices",
            heading: null,
            columns: 2,
            header_rows: 1,
            header_columns: 0,
            in: null,
            rows: [
              [cell("Plan", true), { spanned_from: [0, 0] }],
              [cell("Free"), cell("$0")],
            ],
          },
        ],
      }}
    />,
  );
  const head = screen.getByRole("columnheader", { name: "Plan" });
  expect(head.getAttribute("colspan")).toBe("2");
  expect(screen.getByRole("cell", { name: "$0" })).toBeTruthy();
  expect(screen.getByText("Table 1: Prices")).toBeTruthy();
});
