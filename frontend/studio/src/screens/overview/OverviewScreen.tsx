import { Cpu, Gauge, ListChecks, RefreshCw, Shield } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Link, useNavigate } from "react-router";
import { useCapabilities, useProxies, useTasks } from "@/api";
import { AgentSetup } from "@/features/agents";
import { RecentTasks } from "@/features/tasks";
import { duration } from "@/shared/lib";
import { PageHeader, Panel } from "@/shared/ui";
import { QuickRun } from "./QuickRun";
import { Stat } from "./Stat";
import { taskStats } from "./stats";

const RECENT = 7;

const QUIET =
  "inline-flex items-center gap-1 rounded-md px-1.5 py-1 text-note text-line outline-none transition-colors hover:bg-paper hover:text-band focus-visible:ring-2 focus-visible:ring-brand disabled:opacity-40";

/** What a figure shows while it loads, or when it could not be read (its reason in the note). */
const NONE = "—";

/** Where the console starts: a request typed, the system's figures, the last tasks, an agent connected. */
export function OverviewScreen() {
  const { t } = useTranslation("overviewScreen");
  const tasks = useTasks();
  const capabilities = useCapabilities();
  const proxies = useProxies();
  const navigate = useNavigate();

  const latest = tasks.data?.pages[0]?.items ?? [];
  const run = taskStats(latest);
  const scrapers = capabilities.data?.scrapers.map((each) => each.kind) ?? [];
  const seeds = proxies.data?.pages[0]?.items ?? [];
  const healthy = seeds.filter((seed) => seed.healthy);
  const countries = new Set(
    healthy.flatMap((seed) => seed.exit_place?.country ?? []),
  );
  // The MCP server is the gateway's, at the same origin as the console.
  const mcpUrl = `${window.location.origin}/mcp`;

  return (
    <div className="mx-auto grid max-w-5xl grid-cols-[minmax(0,1fr)] gap-6 px-8 pt-12 pb-8">
      <PageHeader title={t("title")} about={t("about")} />
      <QuickRun />

      <div className="grid grid-cols-2 gap-4 lg:grid-cols-4">
        <Stat
          to="/tasks"
          icon={ListChecks}
          label={t("success", { n: latest.length })}
          value={
            run.ended
              ? `${Math.round((run.complete / run.ended) * 100)}%`
              : NONE
          }
          note={
            tasks.error?.message ??
            t("ended", { complete: run.complete, failed: run.failed })
          }
        />
        <Stat
          to="/tasks"
          icon={Gauge}
          label={t("median")}
          value={run.medianMs != null ? duration(run.medianMs) : NONE}
          note={tasks.error?.message ?? t("medianNote")}
        />
        <Stat
          to="/system"
          icon={Cpu}
          label={t("scrapers")}
          value={capabilities.data ? scrapers.length : NONE}
          note={
            capabilities.error?.message ??
            (scrapers.join(" · ") || t("noneRunning"))
          }
        />
        <Stat
          to="/proxies"
          icon={Shield}
          label={t("proxiesHealthy")}
          value={proxies.data ? `${healthy.length}/${seeds.length}` : NONE}
          note={
            proxies.error?.message ?? t("countries", { count: countries.size })
          }
        />
      </div>

      <div className="grid grid-cols-[minmax(0,1fr)] gap-6 lg:grid-cols-[minmax(0,1fr)_23rem]">
        <Panel
          title={t("recent")}
          actions={
            <>
              <button
                type="button"
                aria-label={t("refresh")}
                title={t("refresh")}
                onClick={() => tasks.refetch()}
                disabled={tasks.isFetching}
                className={QUIET}
              >
                <RefreshCw className="size-3.5" />
              </button>
              <Link to="/tasks" className={QUIET}>
                {t("viewAll")}
              </Link>
            </>
          }
        >
          {tasks.isPending ? (
            <p className="animate-pulse px-6 py-10 text-center text-line">
              {t("loading")}
            </p>
          ) : null}
          {tasks.error ? (
            <p className="px-6 py-10 text-center text-fail">
              {tasks.error.message}
            </p>
          ) : null}
          {tasks.data ? (
            <RecentTasks
              tasks={latest.slice(0, RECENT)}
              nowMs={Date.now()}
              onOpen={(task) => navigate(`/tasks/${task.task_id}`)}
            />
          ) : null}
        </Panel>
        <Panel title={t("connect")}>
          <AgentSetup url={mcpUrl} />
        </Panel>
      </div>
    </div>
  );
}
