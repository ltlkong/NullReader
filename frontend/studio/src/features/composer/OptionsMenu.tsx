import { SlidersHorizontal } from "lucide-react";
import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import {
  CheckField,
  Field,
  Menu,
  SelectField,
  TextAreaField,
} from "@/shared/ui";
import type { Mode } from "./modes";
import {
  DEPTH_DEFAULT,
  ENGINES,
  LIMITS,
  OPTIONS_OF,
  type Options,
  optionsSet,
  type SitemapUse,
} from "./options";

/** The ways a crawl or a map uses the sitemaps, the default first. */
const SITEMAP = ["", "include", "only", "skip"] as const;

const digits = (text: string) => text.replace(/\D/g, "");

/** The settings the mode's request takes beyond its address; one left empty is the gateway's own. */
export function OptionsMenu({
  mode,
  options,
  onChange,
}: {
  mode: Mode;
  options: Options;
  onChange: (change: Partial<Options>) => void;
}) {
  const { t } = useTranslation("composer");
  const limit = LIMITS[mode];
  const fields: Record<keyof Options, () => ReactNode> = {
    limit: () => (
      <Field
        label={t("options.limit")}
        inputMode="numeric"
        value={options.limit}
        placeholder={String(limit?.default ?? "")}
        hint={limit ? t("options.limitRange", { most: limit.most }) : undefined}
        onChange={(event) => onChange({ limit: digits(event.target.value) })}
      />
    ),
    maxDepth: () => (
      <Field
        label={t("options.depth")}
        inputMode="numeric"
        value={options.maxDepth}
        placeholder={String(DEPTH_DEFAULT)}
        hint={t("options.depthHint")}
        onChange={(event) => onChange({ maxDepth: digits(event.target.value) })}
      />
    ),
    under: () => (
      <Field
        label={t("options.under")}
        value={options.under}
        placeholder="https://example.com/docs"
        hint={t("options.underHint")}
        className="font-mono"
        onChange={(event) => onChange({ under: event.target.value })}
      />
    ),
    search: () => (
      <Field
        label={t("options.search")}
        value={options.search}
        placeholder={t("options.searchPlaceholder")}
        hint={t("options.searchHint")}
        onChange={(event) => onChange({ search: event.target.value })}
      />
    ),
    sitemap: () => (
      <SelectField
        label={t("options.sitemaps")}
        options={SITEMAP.map((value) => ({
          value,
          label: t(`options.sitemap.${value || "default"}`),
        }))}
        value={options.sitemap}
        onChange={(event) =>
          onChange({ sitemap: event.target.value as SitemapUse })
        }
      />
    ),
    include: () => (
      <TextAreaField
        label={t("options.include")}
        value={options.include}
        placeholder="^/blog/"
        hint={t("options.includeHint")}
        onChange={(event) => onChange({ include: event.target.value })}
      />
    ),
    exclude: () => (
      <TextAreaField
        label={t("options.exclude")}
        value={options.exclude}
        placeholder="/tag/"
        hint={t("options.excludeHint")}
        onChange={(event) => onChange({ exclude: event.target.value })}
      />
    ),
    includeSubdomains: () => (
      <CheckField
        label={t("options.subdomains")}
        checked={options.includeSubdomains}
        onChange={(includeSubdomains) => onChange({ includeSubdomains })}
      />
    ),
    ignoreRobots: () => (
      <CheckField
        label={t("options.ignoreRobots")}
        checked={options.ignoreRobots}
        onChange={(ignoreRobots) => onChange({ ignoreRobots })}
      />
    ),
    engine: () => (
      <>
        <Field
          label={t("options.engine")}
          value={options.engine}
          placeholder={ENGINES[0]}
          list="nullreader-engines"
          hint={t("options.engineHint")}
          onChange={(event) => onChange({ engine: event.target.value })}
        />
        <datalist id="nullreader-engines">
          {ENGINES.map((engine) => (
            <option key={engine} value={engine} />
          ))}
        </datalist>
      </>
    ),
    maxAgeSeconds: () => (
      <Field
        label={t("options.maxAge")}
        inputMode="numeric"
        value={options.maxAgeSeconds}
        placeholder={t("options.default")}
        hint={t("options.maxAgeHint")}
        onChange={(event) =>
          onChange({ maxAgeSeconds: digits(event.target.value) })
        }
      />
    ),
    timeoutSeconds: () => (
      <Field
        label={t("options.timeout")}
        inputMode="numeric"
        value={options.timeoutSeconds}
        placeholder={t("options.default")}
        onChange={(event) =>
          onChange({ timeoutSeconds: digits(event.target.value) })
        }
      />
    ),
  };
  const shown = OPTIONS_OF[mode];
  return (
    <Menu
      icon={SlidersHorizontal}
      label={t("options.title")}
      count={optionsSet(mode, options)}
      wide={shown.length > 2}
    >
      <div className="grid gap-3">
        {shown.map((key) => (
          <div key={key}>{fields[key]()}</div>
        ))}
      </div>
    </Menu>
  );
}
