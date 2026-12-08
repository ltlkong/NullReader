import { useQuery } from "@tanstack/react-query";
import { client, unwrap } from "./client";

/** Where an artifact's content is served, on the page's own origin. */
export function blobUrl(key: string): string {
  return new URL(`/v1/blobs/${key}`, window.location.origin).href;
}

/** A text artifact's content; stored content never changes, so it is read once. */
export function useBlobText(key: string | undefined) {
  return useQuery({
    queryKey: ["blob", key],
    enabled: key !== undefined,
    staleTime: Number.POSITIVE_INFINITY,
    queryFn: async () =>
      unwrap(
        await client.GET("/v1/blobs/{key}", {
          params: { path: { key: key ?? "" } },
          parseAs: "text",
        }),
      ) as string,
  });
}
