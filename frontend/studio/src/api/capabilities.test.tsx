import { renderHook, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { useCapabilities } from "./capabilities";
import { ApiProvider } from "./provider";

afterEach(() => vi.unstubAllGlobals());

test("capabilities are read from the gateway", async () => {
  const view = { formats: [], scrapers: [], parsers: [], limits: {} };
  vi.stubGlobal(
    "fetch",
    vi.fn(async () => Response.json(view)),
  );
  const { result } = renderHook(() => useCapabilities(), {
    wrapper: ApiProvider,
  });
  await waitFor(() => expect(result.current.isSuccess).toBe(true));
  expect(result.current.data).toEqual(view);
});

test("a failure the gateway reports carries its code", async () => {
  const error = {
    error: { code: "upstream_unavailable", message: "the planner is down" },
  };
  vi.stubGlobal(
    "fetch",
    vi.fn(async () => Response.json(error, { status: 502 })),
  );
  const { result } = renderHook(() => useCapabilities(), {
    wrapper: ApiProvider,
  });
  await waitFor(() => expect(result.current.isError).toBe(true));
  expect(result.current.error).toMatchObject({ code: "upstream_unavailable" });
});
