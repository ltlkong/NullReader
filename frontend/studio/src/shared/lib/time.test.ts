import { expect, test } from "vitest";
import { ago, duration } from "./time";

test("a past time reads as how long ago it was", () => {
  const now = 1_000_000_000;
  expect(ago(now - 30_000, now)).toBe("30 seconds ago");
  expect(ago(now - 3 * 60_000, now)).toBe("3 minutes ago");
  expect(ago(now - 2 * 3_600_000, now)).toBe("2 hours ago");
});

test("a duration reads in its own unit", () => {
  expect(duration(840)).toBe("840 ms");
  expect(duration(2_693)).toBe("2.7 s");
  expect(duration(184_000)).toBe("3 min 4 s");
});
