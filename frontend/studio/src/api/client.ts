import createClient from "openapi-fetch";
import type { components, paths } from "./generated/schema";

/** The gateway's types, by the names its OpenAPI document gives them. */
export type Schemas = components["schemas"];

/** The one HTTP client. The base is the page's own origin: the dev server and the
 * production proxy both forward `/v1` to the gateway. `fetch` is read at each call. */
export const client = createClient<paths>({
  baseUrl: window.location.origin,
  fetch: (request) => globalThis.fetch(request),
});

/** A failure the gateway reported (`{"error": {"code", "message"}}`) or a lost connection. */
export class ApiError extends Error {
  constructor(
    readonly code: string,
    message: string,
  ) {
    super(message);
    this.name = "ApiError";
  }
}

/** The data of a response, or the failure it carries thrown as an `ApiError`. */
export function unwrap<T>(result: { data?: T; error?: unknown }): T {
  if (result.data !== undefined) return result.data;
  const detail = (result.error as Schemas["ErrorBody"] | undefined)?.error;
  throw new ApiError(
    detail?.code ?? "unknown",
    detail?.message ?? "the gateway gave no answer",
  );
}
