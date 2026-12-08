import { Copy } from "lucide-react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { cn, copyText } from "@/shared/lib";
import { AGENTS } from "./agents";

/** The agents by their logos, and for the one chosen how to connect it to the MCP server at `url`. */
export function AgentSetup({ url }: { url: string }) {
  const { t } = useTranslation("agents");
  const [agent, setAgent] = useState(AGENTS[0]);
  const setup = agent.setup(url);
  const copy = () =>
    copyText(setup).then(
      () => toast.success(t("copied", { what: agent.name })),
      (error: Error) =>
        toast.error(
          t("notCopied", { what: agent.name, reason: error.message }),
        ),
    );
  return (
    <div className="grid grid-cols-[minmax(0,1fr)] gap-4 px-6 py-5">
      <div className="grid grid-cols-2 gap-1.5">
        {AGENTS.map((each) => (
          <button
            key={each.id}
            type="button"
            aria-pressed={each.id === agent.id}
            onClick={() => setAgent(each)}
            className={cn(
              "flex h-9 min-w-0 items-center gap-2 rounded-lg border px-2.5 text-note outline-none transition-colors focus-visible:ring-2 focus-visible:ring-brand",
              each.id === agent.id
                ? "border-brand/50 bg-brand/5 text-band"
                : "border-line/20 text-line hover:border-line/40 hover:text-band",
            )}
          >
            <img
              src={each.logo}
              alt=""
              className={cn("size-4 shrink-0", each.mono && "dark:invert")}
            />
            <span className="truncate">{each.name}</span>
          </button>
        ))}
      </div>
      <div className="grid gap-1.5">
        <div className="flex items-center justify-between text-note text-line">
          <span className="truncate font-mono">
            {agent.file ?? t("runInTerminal")}
          </span>
          <button
            type="button"
            onClick={copy}
            className="inline-flex shrink-0 items-center gap-1 rounded px-1.5 py-0.5 outline-none transition-colors hover:bg-paper hover:text-band focus-visible:ring-2 focus-visible:ring-brand"
          >
            <Copy className="size-3.5" />
            {t("copy")}
          </button>
        </div>
        <pre className="whitespace-pre-wrap rounded-lg border border-line/20 bg-paper px-3 py-2.5 font-mono text-note text-band">
          {setup}
        </pre>
      </div>
    </div>
  );
}
