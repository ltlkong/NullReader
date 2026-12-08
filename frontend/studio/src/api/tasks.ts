import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import i18next from "i18next";
import { client, type Schemas, unwrap } from "./client";

export type TaskSummary = Schemas["TaskSummary"];
export type TaskDetail = Schemas["TaskDetail"];
export type TaskStatus = Schemas["TaskStatus"];

const TONES: Record<TaskStatus, "ok" | "fail" | "busy"> = {
  success: "ok",
  failed: "fail",
  running: "busy",
  todo: "busy",
};

/** How a status reads, the same in every view, in the language shown. */
export function statusOf(status: TaskStatus): {
  label: string;
  tone: "ok" | "fail" | "busy";
} {
  return {
    label: i18next.t(`status.${status}`, { ns: "api" }),
    tone: TONES[status],
  };
}

const PAGE = 50;

/** Every task, newest first, a page at a time (`after` the `next` of the page before). */
export function useTasks() {
  return useInfiniteQuery({
    queryKey: ["tasks"],
    initialPageParam: undefined as string | undefined,
    queryFn: async ({ pageParam }) =>
      unwrap(
        await client.GET("/v1/tasks", {
          params: {
            query: { limit: PAGE, ...(pageParam ? { after: pageParam } : {}) },
          },
        }),
      ),
    getNextPageParam: (page) => page.next ?? undefined,
  });
}

/** A task as `GET /v1/tasks/{id}` answers it: its status and its artifacts. */
export function useTask(id: string) {
  return useQuery({
    queryKey: ["task", id],
    queryFn: async () =>
      unwrap(await client.GET("/v1/tasks/{id}", { params: { path: { id } } })),
  });
}

/** Everything known of a task: its plan, every step, their timings and verdicts. */
export function useTaskDetail(id: string) {
  return useQuery({
    queryKey: ["task", id, "detail"],
    queryFn: async () =>
      unwrap(
        await client.GET("/v1/tasks/{id}/detail", { params: { path: { id } } }),
      ),
  });
}
