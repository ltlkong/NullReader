import { afterEach, expect, test, vi } from "vitest";
import { runTask } from "./run";

afterEach(() => vi.unstubAllGlobals());

const answer = (body: unknown, status: number) =>
  vi.stubGlobal(
    "fetch",
    vi.fn(async () => Response.json(body, { status })),
  );

test("a finished task is answered", async () => {
  answer({ task_id: "t", status: "success", artifacts: [] }, 200);
  await expect(
    runTask({ mode: "scrape", body: { url: "https://a.b" } }),
  ).resolves.toMatchObject({ status: "success" });
});

test("a failed task is an answer, not a thrown error", async () => {
  const failed = {
    task_id: "t",
    status: "failed",
    artifacts: [],
    error: { message: "gone", reason: "not_found", blame: "request" },
  };
  answer(failed, 422);
  await expect(
    runTask({ mode: "scrape", body: { url: "https://a.b" } }),
  ).resolves.toMatchObject({ status: "failed" });
});

test("a refused request throws with its code", async () => {
  answer({ error: { code: "invalid_url", message: "no absolute url" } }, 400);
  await expect(
    runTask({ mode: "map", body: { url: "nope" } }),
  ).rejects.toMatchObject({ code: "invalid_url" });
});
