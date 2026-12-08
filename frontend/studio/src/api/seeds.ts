import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { client, type Schemas, unwrap } from "./client";

/** The kinds of seed data, as the API names them in `/v1/seeds/{kind}`. */
export const SEED_KINDS = [
  "judge",
  "actions",
  "planner",
  "parser",
  "url-clean",
] as const;
export type SeedKind = (typeof SEED_KINDS)[number];

export type SeedSet = Schemas["Page_SetListed"]["items"][number];

/** A kind's sets with their files, in the order the services merge them. */
export function useSeedSets(kind: SeedKind) {
  return useQuery({
    queryKey: ["seeds", kind],
    queryFn: async () => {
      const sets: SeedSet[] = [];
      let after: string | undefined;
      // A kind has a few sets: every page is read, so that the order the services merge them is whole.
      do {
        const page = unwrap(
          await client.GET("/v1/seeds/{kind}", {
            params: {
              path: { kind },
              query: { limit: 1000, ...(after ? { after } : {}) },
            },
          }),
        );
        sets.push(...page.items);
        after = page.next ?? undefined;
      } while (after);
      return sets;
    },
  });
}

/** Replaces a set whole: every file it is to have, by name. */
export function useReplaceSeedSet(kind: SeedKind) {
  const queries = useQueryClient();
  return useMutation({
    mutationFn: async ({
      set,
      files,
    }: {
      set: string;
      files: Record<string, string>;
    }) =>
      unwrap(
        await client.PUT("/v1/seeds/{kind}/{set}", {
          params: { path: { kind, set } },
          body: { files },
        }),
      ),
    onSuccess: () => queries.invalidateQueries({ queryKey: ["seeds", kind] }),
  });
}
