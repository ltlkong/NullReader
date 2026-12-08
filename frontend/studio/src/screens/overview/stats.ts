import type { TaskSummary } from "@/api";

/** How a run of tasks went: how many ended, how many of them completed, the median time of those. */
export function taskStats(tasks: readonly TaskSummary[]) {
  const ended = tasks.filter(
    (task) => task.status === "success" || task.status === "failed",
  );
  const times = tasks
    .filter((task) => task.status === "success" && task.total_ms != null)
    .map((task) => task.total_ms as number)
    .sort((a, b) => a - b);
  const complete = ended.filter((task) => task.status === "success").length;
  const middle = Math.floor(times.length / 2);
  const median =
    times.length === 0
      ? undefined
      : times.length % 2
        ? times[middle]
        : ((times[middle - 1] as number) + (times[middle] as number)) / 2;
  return {
    ended: ended.length,
    complete,
    failed: ended.length - complete,
    medianMs: median,
  };
}
