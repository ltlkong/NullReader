import { useTranslation } from "react-i18next";
import { statusOf, type TaskSummary } from "@/api";
import { ago, cn, dateTime } from "@/shared/lib";
import { Favicon } from "@/shared/ui";

const DOT = { ok: "bg-ok", fail: "bg-fail", busy: "bg-brand animate-pulse" };

/** The newest tasks in short rows: where each stands (a dot), its address with its site's icon, what it is, when it came. */
export function RecentTasks({
  tasks,
  nowMs,
  onOpen,
}: {
  tasks: readonly TaskSummary[];
  nowMs: number;
  onOpen: (task: TaskSummary) => void;
}) {
  const { t } = useTranslation("tasks");
  if (tasks.length === 0) {
    return (
      <p className="px-6 py-10 text-center text-line">{t("noTaskRecent")}</p>
    );
  }
  return (
    <ul className="divide-y divide-line/10">
      {tasks.map((task) => {
        const { label, tone } = statusOf(task.status);
        return (
          <li key={task.task_id}>
            <button
              type="button"
              onClick={() => onOpen(task)}
              className="grid h-10 w-full grid-cols-[auto_1rem_minmax(0,1fr)_4rem_6.5rem] items-center gap-3 px-6 text-left outline-none transition-colors hover:bg-paper focus-visible:bg-paper"
            >
              <span
                title={label}
                className={cn("size-2 rounded-full", DOT[tone])}
              />
              {/* The icon's place is kept, so that every address starts at one line. */}
              <span className="size-4">
                <Favicon address={task.url ?? null} />
              </span>
              <span className="truncate font-mono text-note text-band">
                {task.url ?? t("uploadedFile")}
              </span>
              <span className="text-note text-line">{task.type}</span>
              <span
                className="text-right text-note whitespace-nowrap text-line"
                title={dateTime(task.created_at_ms)}
              >
                {ago(task.created_at_ms, nowMs)}
              </span>
            </button>
          </li>
        );
      })}
    </ul>
  );
}
