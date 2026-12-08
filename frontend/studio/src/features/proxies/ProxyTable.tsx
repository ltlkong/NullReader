import { Trash2 } from "lucide-react";
import { useTranslation } from "react-i18next";
import type { ProxyStatus } from "@/api";
import { ago, dateTime, duration } from "@/shared/lib";
import { type Column, Confirm, IconButton, Pill, Table } from "@/shared/ui";

/** The proxy seeds: how each yields its exits, whether its last check passed, where it comes out, the marks on it. */
export function ProxyTable({
  proxies,
  nowMs,
  onDelete,
}: {
  proxies: readonly ProxyStatus[];
  nowMs: number;
  onDelete: (id: string) => void;
}) {
  const { t } = useTranslation("proxies");
  const columns: Column<ProxyStatus>[] = [
    {
      header: t("columns.seed"),
      cell: (proxy) => (
        <div className="grid">
          <span className="font-medium">{proxy.id}</span>
          {proxy.group ? (
            <span className="text-note text-line">
              {t("group", { group: proxy.group })}
            </span>
          ) : null}
        </div>
      ),
    },
    { header: t("columns.kind"), cell: (proxy) => proxy.kind },
    { header: t("columns.market"), cell: (proxy) => proxy.market ?? "—" },
    {
      header: t("columns.health"),
      cell: (proxy) => (
        <div className="grid gap-0.5">
          <Pill tone={proxy.healthy ? "ok" : "fail"}>
            {proxy.healthy ? t("healthy") : t("failing")}
          </Pill>
          <span className="text-note text-line">
            {t("checks", {
              passed: proxy.ok_checks,
              failed: proxy.fail_checks,
            })}
          </span>
          {proxy.check_error ? (
            <span className="text-note text-fail">{proxy.check_error}</span>
          ) : null}
        </div>
      ),
    },
    {
      header: t("columns.exit"),
      cell: (proxy) => (
        <div className="grid">
          <span className="font-mono text-note">{proxy.exit_ip ?? "—"}</span>
          {proxy.exit_place ? (
            <span className="text-note text-line">
              {[proxy.exit_place.country, proxy.exit_place.timezone]
                .filter(Boolean)
                .join(" · ")}
            </span>
          ) : null}
        </div>
      ),
    },
    {
      header: t("columns.speed"),
      cell: (proxy) =>
        "speed_ms" in proxy && typeof proxy.speed_ms === "number"
          ? duration(proxy.speed_ms)
          : "—",
    },
    {
      header: t("columns.marks"),
      cell: (proxy) => <Marks proxy={proxy} nowMs={nowMs} />,
    },
    {
      header: t("columns.checked"),
      className: "whitespace-nowrap",
      cell: (proxy) =>
        proxy.last_check_ms != null ? (
          <span title={dateTime(proxy.last_check_ms)}>
            {ago(proxy.last_check_ms, nowMs)}
          </span>
        ) : (
          t("never")
        ),
    },
    {
      header: "",
      className: "w-12",
      cell: (proxy) => (
        <Confirm
          trigger={
            <IconButton
              icon={Trash2}
              label={t("delete.label", { id: proxy.id })}
              showLabel={false}
            />
          }
          title={t("delete.title", { id: proxy.id })}
          body={t("delete.body")}
          action={t("delete.action")}
          onConfirm={() => onDelete(proxy.id)}
        />
      ),
    },
  ];
  return (
    <Table
      rows={proxies}
      columns={columns}
      rowKey={(proxy) => proxy.id}
      empty={t("empty")}
    />
  );
}

function Marks({ proxy, nowMs }: { proxy: ProxyStatus; nowMs: number }) {
  const { t } = useTranslation("proxies");
  const { marks } = proxy;
  const down = marks.down_until_ms != null && marks.down_until_ms > nowMs;
  const counts = (
    [
      ["slowed", marks.slowed.length],
      ["refused", marks.refused.length],
      ["leftOut", marks.left_out.length],
    ] as const
  ).filter(([, count]) => count > 0);
  if (!down && counts.length === 0)
    return <span className="text-line">{t("marks.none")}</span>;
  return (
    <div className="grid text-note">
      {down ? (
        <span className="text-fail">
          {t("marks.downUntil", {
            time: dateTime(marks.down_until_ms ?? 0),
          })}
        </span>
      ) : null}
      {counts.map(([mark, count]) => (
        <span key={mark}>{t(`marks.${mark}`, { count })}</span>
      ))}
    </div>
  );
}
