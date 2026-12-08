import { useMutation } from "@tanstack/react-query";
import { type ApiError, client, type Schemas, unwrap } from "./client";

export type Task = Schemas["TaskView"];
export type Artifact = Schemas["ArtifactView"];

/** A request of one of the kinds the studio runs, waited for (`sync`). */
export type Run =
  | { mode: "scrape"; body: Schemas["ScrapeRequest"] }
  | { mode: "crawl"; body: Schemas["CrawlRequest"] }
  | { mode: "map"; body: Schemas["MapRequest"] }
  | { mode: "search"; body: Schemas["SearchRequest"] }
  | { mode: "batch"; body: Schemas["BatchScrapeRequest"] }
  | { mode: "parse"; body: Upload };

/** A parse's form as the studio holds it: the file itself, its formats and its time. */
export type Upload = { file: File; formats?: string[]; timeout_ms?: number };

/** A parse's `multipart/form-data` form: the file, then a `formats` part a format. */
function formOf(upload: Upload): FormData {
  const form = new FormData();
  form.append("file", upload.file, upload.file.name);
  for (const format of upload.formats ?? []) form.append("formats", format);
  if (upload.timeout_ms !== undefined)
    form.append("timeout_ms", String(upload.timeout_ms));
  return form;
}

function isTask(value: unknown): value is Task {
  return (
    typeof value === "object" &&
    value !== null &&
    "task_id" in value &&
    "status" in value
  );
}

async function post(run: Run) {
  switch (run.mode) {
    case "scrape":
      return client.POST("/v1/scrape", { body: run.body });
    case "crawl":
      return client.POST("/v1/crawl", { body: run.body });
    case "map":
      return client.POST("/v1/map", { body: run.body });
    case "search":
      return client.POST("/v1/search", { body: run.body });
    case "batch":
      return client.POST("/v1/batch/scrape", { body: run.body });
    case "parse":
      return client.POST("/v1/parse", {
        // The generated type writes the file as its binary string; the form carries the file itself.
        body: run.body as unknown as Schemas["ParseForm"],
        bodySerializer: () => formOf(run.body),
      });
  }
}

/** Runs a request and answers its task: finished, failed (a failed task is an
 * answer, shown with its reason) or still running. A refused request throws. */
export async function runTask(run: Run): Promise<Task> {
  const result = await post(run);
  if (isTask(result.error)) return result.error;
  return unwrap(result);
}

export function useRun() {
  return useMutation<Task, ApiError, Run>({ mutationFn: runTask });
}
