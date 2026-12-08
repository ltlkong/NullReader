import { useTranslation } from "react-i18next";
import type { Capabilities } from "@/api";
import { type Column, Panel, Pill, Table } from "@/shared/ui";

type Format = Capabilities["formats"][number];

/** What the running system can do now: each scraper and parser with what it declared, the formats, the limits. */
export function Producers({ capabilities }: { capabilities: Capabilities }) {
  const { t } = useTranslation("system");
  const { scrapers, parsers, formats, limits } = capabilities;
  const formatColumns: Column<Format>[] = [
    {
      header: t("formats.columns.format"),
      cell: (format) => <span className="font-medium">{format.format}</span>,
    },
    {
      header: t("formats.columns.extension"),
      cell: (format) => <span className="font-mono">.{format.extension}</span>,
    },
    {
      header: t("formats.columns.contentType"),
      cell: (format) => (
        <span className="font-mono text-note">{format.content_type}</span>
      ),
    },
    {
      header: t("formats.columns.kind"),
      cell: (format) => (format.text ? t("formats.text") : t("formats.binary")),
    },
  ];
  return (
    <div className="grid grid-cols-[minmax(0,1fr)] gap-6">
      <section className="grid gap-3">
        <h2 className="font-semibold">{t("scrapers.title")}</h2>
        {scrapers.length === 0 ? (
          <p className="text-line">{t("scrapers.none")}</p>
        ) : null}
        <div className="grid grid-cols-[repeat(auto-fill,minmax(22rem,1fr))] gap-4">
          {scrapers.map((scraper) => (
            <Panel
              key={scraper.kind}
              title={scraper.kind}
              actions={
                <Pill tone="ok">
                  {scraper.accepts.input === "step"
                    ? scraper.accepts.class
                    : t("scrapers.running")}
                </Pill>
              }
            >
              <dl className="grid gap-3 px-6 py-4 text-ui">
                {scraper.accepts.input === "step" ? (
                  <>
                    <Tags
                      label={t("scrapers.features")}
                      values={scraper.accepts.features}
                    />
                    <Tags
                      label={t("scrapers.actions")}
                      values={scraper.accepts.acts ?? []}
                    />
                    <Tags
                      label={t("scrapers.storesPagesAs")}
                      values={scraper.accepts.kinds}
                    />
                  </>
                ) : null}
                <Tags
                  label={t("scrapers.outputs")}
                  values={scraper.outputs.map((output) => output.format)}
                />
                <div className="flex gap-2">
                  <dt className="text-line">{t("scrapers.warm")}</dt>
                  <dd className="font-medium">{scraper.warm}</dd>
                </div>
              </dl>
            </Panel>
          ))}
        </div>
      </section>
      <section className="grid gap-3">
        <h2 className="font-semibold">{t("parsers.title")}</h2>
        {parsers.length === 0 ? (
          <p className="text-line">{t("parsers.none")}</p>
        ) : null}
        <div className="grid grid-cols-[repeat(auto-fill,minmax(22rem,1fr))] gap-4">
          {parsers.map((parser) => (
            <Panel key={parser.parser} title={parser.parser}>
              <ul className="grid gap-2 px-6 py-4 text-ui">
                {parser.accepts.input === "content"
                  ? parser.accepts.kinds.map((accepted) => (
                      <li
                        key={accepted.kind}
                        className="flex flex-wrap items-center gap-1.5"
                      >
                        <span className="font-medium">{accepted.kind}</span>
                        <span className="text-line">→</span>
                        {accepted.makes.map((format) => (
                          <Tag key={format}>{format}</Tag>
                        ))}
                      </li>
                    ))
                  : null}
              </ul>
            </Panel>
          ))}
        </div>
      </section>
      <Panel
        title={t("formats.title")}
        actions={
          <span className="text-ui text-line">
            {t("formats.limits", {
              formats:
                limits.default_formats.join(", ") || t("formats.noDefault"),
              max: limits.max_actions,
            })}
          </span>
        }
      >
        <Table
          rows={formats}
          columns={formatColumns}
          rowKey={(format) => format.format}
          empty={t("formats.none")}
        />
      </Panel>
    </div>
  );
}

function Tags({ label, values }: { label: string; values: readonly string[] }) {
  return (
    <div className="grid gap-1">
      <dt className="text-line">{label}</dt>
      <dd className="flex flex-wrap gap-1.5">
        {values.length
          ? values.map((value) => <Tag key={value}>{value}</Tag>)
          : "—"}
      </dd>
    </div>
  );
}

function Tag({ children }: { children: string }) {
  return (
    <span className="rounded border border-line/30 bg-paper px-1.5 py-0.5 font-mono text-note">
      {children}
    </span>
  );
}
