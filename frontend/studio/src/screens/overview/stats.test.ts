import { describe, expect, it } from "vitest";
import type { TaskSummary } from "@/api";
import { taskStats } from "./stats";

const task = (status: TaskSummary["status"], total_ms?: number) =>
  ({ status, total_ms }) as TaskSummary;

describe("taskStats", () => {
  it("counts the ended tasks and the median time of the completed", () => {
    expect(
      taskStats([
        task("success", 300),
        task("success", 100),
        task("failed", 50),
        task("running"),
        task("success", 200),
      ]),
    ).toEqual({ ended: 4, complete: 3, failed: 1, medianMs: 200 });
  });

  it("takes the mean of the middle two of an even count", () => {
    expect(
      taskStats([task("success", 100), task("success", 400)]).medianMs,
    ).toBe(250);
  });

  it("has no median without a completed task", () => {
    expect(taskStats([task("failed", 10)]).medianMs).toBeUndefined();
  });
});
