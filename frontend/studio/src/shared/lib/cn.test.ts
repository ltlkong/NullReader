import { expect, test } from "vitest";
import { cn } from "./cn";

test("a theme's type size stands beside a colour, and a later size wins", () => {
  expect(cn("text-note", "text-line")).toBe("text-note text-line");
  expect(cn("text-title font-semibold text-band")).toBe(
    "text-title font-semibold text-band",
  );
  expect(cn("text-note", "text-ui")).toBe("text-ui");
  expect(cn("text-line", "text-band")).toBe("text-band");
});
