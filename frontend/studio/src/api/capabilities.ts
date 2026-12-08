import { useQuery } from "@tanstack/react-query";
import { client, type Schemas, unwrap } from "./client";

export type Capabilities = Schemas["CapabilitiesView"];

/** What the running system can do now; the forms are drawn from it. */
export function useCapabilities() {
  return useQuery({
    queryKey: ["capabilities"],
    queryFn: async () => unwrap(await client.GET("/v1/capabilities")),
  });
}
