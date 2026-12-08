import { expect, test } from "vitest";
import { nameOf } from "./countries";

test("a country's code gives its English name", () => {
  expect(nameOf("DE")).toBe("Germany");
  expect(nameOf("US")).toBe("United States of America");
  expect(nameOf("ZZ")).toBeUndefined();
});
