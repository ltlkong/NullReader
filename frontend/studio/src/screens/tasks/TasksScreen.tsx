import { RefreshCw } from "lucide-react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router";
import { useTasks } from "@/api";
import { TaskTable } from "@/features/tasks";
import { Button, IconButton, PageHeader, Panel } from "@/shared/ui";

export function TasksScreen() {
  const { t } = useTranslation("tasksScreen");
  const tasks = useTasks();
  const navigate = useNavigate();
  const rows = tasks.data?.pages.flatMap((page) => page.items) ?? [];
  return (
    <div className="mx-auto grid max-w-6xl grid-cols-[minmax(0,1fr)] gap-6 p-8">
      <PageHeader
        title={t("title")}
        about={t("about")}
        actions={
          <IconButton
            icon={RefreshCw}
            label={t("refresh")}
            onClick={() => tasks.refetch()}
            disabled={tasks.isFetching}
          />
        }
      />
      <Panel>
        {tasks.isPending ? (
          <p className="animate-pulse px-6 py-10 text-center text-line">
            {t("loading")}
          </p>
        ) : null}
        {tasks.error ? (
          <p className="px-6 py-10 text-center text-fail">
            {tasks.error.message}
          </p>
        ) : null}
        {tasks.data ? (
          <TaskTable
            tasks={rows}
            nowMs={Date.now()}
            onOpen={(task) => navigate(`/tasks/${task.task_id}`)}
          />
        ) : null}
      </Panel>
      {tasks.hasNextPage ? (
        <Button
          onClick={() => tasks.fetchNextPage()}
          disabled={tasks.isFetchingNextPage}
          className="justify-self-center"
        >
          {tasks.isFetchingNextPage ? t("loading") : t("loadMore")}
        </Button>
      ) : null}
    </div>
  );
}
