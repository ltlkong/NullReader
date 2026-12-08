import { useTranslation } from "react-i18next";
import { useNavigate, useParams } from "react-router";
import { type TaskDetail, useTask, useTaskDetail } from "@/api";
import { TaskDetailView } from "@/features/detail";
import { ResultView } from "@/features/results";

/** One task: its result as the Playground shows it, then everything known of how it went. */
export function TaskScreen() {
  const { t } = useTranslation("taskScreen");
  const { id = "" } = useParams();
  const navigate = useNavigate();
  const task = useTask(id);
  const detail = useTaskDetail(id);
  const error = task.error ?? detail.error;
  return (
    <div className="mx-auto grid max-w-6xl grid-cols-[minmax(0,1fr)] gap-8 p-8">
      {error ? (
        <p className="rounded-lg bg-fail/10 px-4 py-3 text-fail">
          {error.message}
        </p>
      ) : null}
      {task.isPending || detail.isPending ? (
        <p className="animate-pulse text-line">{t("loading")}</p>
      ) : null}
      {task.data && detail.data ? (
        <>
          {/* The result as tall as the screen, its content scrolling inside; the detail follows it. */}
          <div className="flex h-[calc(100vh-4rem)] flex-col">
            <ResultView
              task={task.data}
              addresses={addressesOf(detail.data, t("uploadedFile"))}
              onBack={() => navigate("/tasks")}
            />
          </div>
          <TaskDetailView detail={detail.data} />
        </>
      ) : null}
    </div>
  );
}

/** What the task's request named: a batch's addresses, a parse's file by its name, else its address. */
function addressesOf(detail: TaskDetail, unnamed: string): string[] {
  const { kind, url } = detail.request;
  if (kind.type === "batch") return kind.urls.map((each) => each.sent);
  if (kind.type === "parse") return [kind.name ?? unnamed];
  return [url ?? unnamed];
}
