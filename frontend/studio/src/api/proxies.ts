import {
  useInfiniteQuery,
  useMutation,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query";
import { client, type Schemas, unwrap } from "./client";

export type ProxySeed = Schemas["ProxySeed"];
export type ProxyStatus = Schemas["ProxyStatus"];

/** The proxy seeds with their health and marks, a page at a time. */
export function useProxies() {
  return useInfiniteQuery({
    queryKey: ["proxies"],
    initialPageParam: undefined as string | undefined,
    queryFn: async ({ pageParam }) =>
      unwrap(
        await client.GET("/v1/proxies", {
          params: {
            query: { limit: 100, ...(pageParam ? { after: pageParam } : {}) },
          },
        }),
      ),
    getNextPageParam: (page) => page.next ?? undefined,
  });
}

/**
 * The countries a task may run in now: those a healthy seed's check placed its exit in (what the
 * planner counts as a country served), each once, by its ISO code, in order. Every seed is read.
 */
export function useServedCountries() {
  return useQuery({
    queryKey: ["proxies", "countries"],
    queryFn: async () => {
      const served = new Set<string>();
      let after: string | undefined;
      do {
        const page = unwrap(
          await client.GET("/v1/proxies", {
            params: {
              query: { limit: 1000, ...(after ? { after } : {}) },
            },
          }),
        );
        for (const seed of page.items) {
          const country = seed.exit_place?.country;
          if (seed.healthy && country) served.add(country.toUpperCase());
        }
        after = page.next ?? undefined;
      } while (after);
      return [...served].sort();
    },
  });
}

export function useAddProxy() {
  const queries = useQueryClient();
  return useMutation({
    mutationFn: async (seed: ProxySeed) =>
      unwrap(await client.POST("/v1/proxies", { body: seed })),
    onSuccess: () => queries.invalidateQueries({ queryKey: ["proxies"] }),
  });
}

export function useDeleteProxy() {
  const queries = useQueryClient();
  return useMutation({
    mutationFn: async (id: string) => {
      const { error, response } = await client.DELETE("/v1/proxies/{id}", {
        params: { path: { id } },
      });
      if (!response.ok) unwrap({ error });
    },
    onSuccess: () => queries.invalidateQueries({ queryKey: ["proxies"] }),
  });
}
