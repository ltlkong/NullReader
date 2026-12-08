import { useTranslation } from "react-i18next";
import { statusOf, type TaskSummary } from "@/api";
import { ago, dateTime, duration } from "@/shared/lib";
import { type Column, Favicon, Pill, Table } from "@/shared/ui";

/** Tasks in rows: where each stands, what it is, its address with its site's icon, when it came and how long it took. */
export function TaskTable({
  tasks,
  nowMs,
  onOpen,
}: {
  tasks: readonly TaskSummary[];
  nowMs: number;
  onOpen: (task: TaskSummary) => void;
}) {
  const { t } = useTranslation("tasks");
  const columns: Column<TaskSummary>[] = [
    {
      header: t("columns.status"),
      className: "w-28",
      cell: (task) => {
        const { label, tone } = statusOf(task.status);
        return <Pill tone={tone}>{label}</Pill>;
      },
    },
    {
      header: t("columns.type"),
      className: "w-24",
      cell: (task) => <span className="font-medium">{task.type}</span>,
    },
    {
      header: t("columns.address"),
      cell: (task) => (
        <div className="flex min-w-0 items-start gap-2">
          {/* The icon's place is kept, so that every address starts at one line. */}
          <span className="mt-px size-4 shrink-0">
            <Favicon address={task.url ?? null} />
          </span>
          <div className="grid min-w-0">
            <span className="truncate font-mono text-note">
              {task.url ?? t("uploadedFile")}
            </span>
            {task.parent_id ? (
              <span className="text-note text-line">
                {t("pageOf", { parent: task.parent_id.slice(0, 8) })}
              </span>
            ) : null}
            {task.error ? (
              <span className="truncate text-note text-fail">
                {task.error.message}
              </span>
            ) : null}
          </div>
        </div>
      ),
    },
    {
      header: t("columns.accepted"),
      className: "w-36 whitespace-nowrap",
      cell: (task) => (
        <span title={dateTime(task.created_at_ms)}>
          {ago(task.created_at_ms, nowMs)}
        </span>
      ),
    },
    {
      header: t("columns.time"),
      className: "w-24 whitespace-nowrap text-right",
      cell: (task) => (task.total_ms != null ? duration(task.total_ms) : "—"),
    },
  ];
  return (
    <Table
      rows={tasks}
      columns={columns}
      rowKey={(task) => task.task_id}
      onOpen={onOpen}
      empty={t("noTask")}
      fixed
    />
  );
}
