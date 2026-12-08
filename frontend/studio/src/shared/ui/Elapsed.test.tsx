import { act, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { Elapsed } from "./Elapsed";

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

test("the seconds since it was drawn count up by tenths", () => {
  render(<Elapsed />);
  expect(screen.getByText("0.0s")).toBeTruthy();
  act(() => vi.advanceTimersByTime(1500));
  expect(screen.getByText("1.5s")).toBeTruthy();
});
