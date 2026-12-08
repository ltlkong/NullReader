import { useTranslation } from "react-i18next";
import type { Task } from "@/api";
import { Code } from "@/shared/ui";

/** The task as the gateway answered it: its failure and what was not made said first. */
export function TaskPane({ task }: { task: Task }) {
  const { t } = useTranslation("results");
  return (
    <div className="flex h-full min-w-0 flex-col gap-4">
      {task.error ? (
        <p className="rounded-lg bg-fail/10 px-4 py-3 text-fail">
          {task.error.message}{" "}
          <span className="font-mono text-ui">
            {t("task.blamed", {
              reason: task.error.reason,
              blame: task.error.blame,
            })}
          </span>
        </p>
      ) : null}
      {task.not_made?.map((missing) => (
        <p key={missing.format} className="rounded-lg bg-paper px-4 py-3">
          <span className="font-medium">{missing.format}</span>{" "}
          {t("task.notMade")} {missing.why}
        </p>
      ))}
      <Code code={JSON.stringify(task, null, 2)} language="json" fill />
    </div>
  );
}
