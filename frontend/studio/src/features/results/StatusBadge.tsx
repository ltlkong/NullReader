import { statusOf, type Task } from "@/api";
import { duration } from "@/shared/lib";
import { Pill } from "@/shared/ui";

/** Where the task stands, and how long it took. */
export function StatusBadge({ task }: { task: Task }) {
  const { label, tone } = statusOf(task.status);
  return (
    <Pill tone={tone}>
      {label}
      {task.total_ms != null ? ` · ${duration(task.total_ms)}` : null}
    </Pill>
  );
}
