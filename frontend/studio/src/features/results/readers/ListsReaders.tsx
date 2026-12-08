import { useTranslation } from "react-i18next";
import type {
  FeedsPart,
  SelectedPart,
  SelectedValue,
  SitemapPart,
} from "@/api";
import { Code } from "@/shared/ui";
import type { Link } from "../views";
import { Address, Nothing, Section, Tag } from "./common";

/** A list of addresses: a page's links with where they stand, a map's pages, a search's results. */
export function LinksReader({
  links,
  next,
  previous,
}: {
  links: Link[];
  next?: string | null;
  previous?: string | null;
}) {
  const { t } = useTranslation("results", { keyPrefix: "readers.links" });
  return (
    <div className="grid grid-cols-[minmax(0,1fr)] gap-6">
      {next || previous ? (
        <div className="flex flex-wrap gap-4 text-ui">
          {previous ? (
            <span className="flex gap-2">
              <span className="text-line">{t("previous")}</span>
              <Address url={previous} />
            </span>
          ) : null}
          {next ? (
            <span className="flex gap-2">
              <span className="text-line">{t("next")}</span>
              <Address url={next} />
            </span>
          ) : null}
        </div>
      ) : null}
      <Section title={t("addresses")} count={links.length}>
        {links.length === 0 ? (
          <Nothing>{t("none")}</Nothing>
        ) : (
          <ol className="grid gap-3">
            {links.map((link, at) => (
              // biome-ignore lint/suspicious/noArrayIndexKey: an address may be listed twice
              <li key={at} className="grid gap-0.5">
                <span className="flex flex-wrap items-center gap-2">
                  {link.title || link.text ? (
                    <span className="font-medium">
                      {link.title || link.text}
                    </span>
                  ) : null}
                  {link.site ? <Tag>{link.site}</Tag> : null}
                  {link.places?.map((place) => (
                    <Tag key={place}>{place}</Tag>
                  ))}
                </span>
                <Address url={link.url} />
                {link.snippet ? (
                  <span className="text-ui text-line">{link.snippet}</span>
                ) : null}
              </li>
            ))}
          </ol>
        )}
      </Section>
    </div>
  );
}

/** The feeds and sitemaps a page names. */
export function FeedsReader({ part }: { part: FeedsPart }) {
  const { t } = useTranslation("results", { keyPrefix: "readers.feeds" });
  if (part.feeds.length === 0 && part.sitemaps.length === 0)
    return <Nothing>{t("none")}</Nothing>;
  return (
    <div className="grid grid-cols-[minmax(0,1fr)] gap-8">
      <Section title={t("feeds")} count={part.feeds.length}>
        <ul className="grid gap-2">
          {part.feeds.map((feed) => (
            <li key={feed.url} className="grid gap-0.5">
              <span className="flex items-center gap-2">
                <Tag>{feed.format}</Tag>
                {feed.title ? (
                  <span className="font-medium">{feed.title}</span>
                ) : null}
              </span>
              <Address url={feed.url} />
            </li>
          ))}
        </ul>
      </Section>
      {part.sitemaps.length > 0 ? (
        <Section title={t("sitemaps")} count={part.sitemaps.length}>
          <AddressList urls={part.sitemaps.map((sitemap) => sitemap.url)} />
        </Section>
      ) : null}
    </div>
  );
}

/** A sitemap's addresses, a sitemap index's sitemaps, a robots.txt's sitemaps and its text. */
export function SitemapReader({ part }: { part: SitemapPart }) {
  const { t } = useTranslation("results", { keyPrefix: "readers.sitemap" });
  return (
    <div className="grid grid-cols-[minmax(0,1fr)] gap-8">
      {part.sitemaps.length > 0 ? (
        <Section title={t("sitemaps")} count={part.sitemaps.length}>
          <AddressList urls={part.sitemaps} />
        </Section>
      ) : null}
      {part.urls.length > 0 ? (
        <Section title={t("pages")} count={part.urls.length}>
          <AddressList urls={part.urls} />
        </Section>
      ) : null}
      {part.sitemaps.length === 0 && part.urls.length === 0 ? (
        <Nothing>{t("none")}</Nothing>
      ) : null}
      {part.robots !== undefined ? (
        <Section title="robots.txt">
          <Code code={part.robots} language="text" />
        </Section>
      ) : null}
    </div>
  );
}

function AddressList({ urls }: { urls: string[] }) {
  return (
    <ol className="grid list-decimal gap-1 pl-8 marker:text-note marker:text-line">
      {urls.map((url, at) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: an address may be listed twice
        <li key={at}>
          <Address url={url} />
        </li>
      ))}
    </ol>
  );
}

/** What each selector read, by its name; one read by an earlier page's element or not read, said. */
export function SelectedReader({ part }: { part: SelectedPart }) {
  const { t } = useTranslation("results", { keyPrefix: "readers.selected" });
  const names = [
    ...new Set([...Object.keys(part.values), ...Object.keys(part.failed)]),
  ];
  if (names.length === 0) return <Nothing>{t("none")}</Nothing>;
  return (
    <dl className="divide-y divide-line/10 overflow-hidden rounded-lg border border-line/20">
      {names.map((name) => (
        <div
          key={name}
          className="grid grid-cols-[minmax(6rem,12rem)_minmax(0,1fr)] gap-4 px-4 py-3"
        >
          <dt className="grid content-start gap-1">
            <span className="font-mono text-ui font-medium">{name}</span>
            {part.refound[name] !== undefined ? (
              <span className="text-note text-line">
                {t("refound", {
                  percent: Math.round(part.refound[name] * 100),
                })}
              </span>
            ) : null}
          </dt>
          <dd className="min-w-0">
            {part.failed[name] !== undefined ? (
              <span className="text-ui text-fail">{part.failed[name]}</span>
            ) : (
              <Selected value={part.values[name] ?? null} />
            )}
          </dd>
        </div>
      ))}
    </dl>
  );
}

function Selected({ value }: { value: SelectedValue }) {
  const { t } = useTranslation("results", { keyPrefix: "readers.selected" });
  if (value === null)
    return <span className="text-line">{t("nothingFound")}</span>;
  if (typeof value === "string")
    return <span className="whitespace-pre-line break-words">{value}</span>;
  if (value.length === 0)
    return <span className="text-line">{t("empty")}</span>;
  return (
    <ol className="grid gap-1">
      {value.map((item, at) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: values keep the page's order
        <li key={at} className="flex gap-2">
          <span className="font-mono text-note text-line">{at + 1}</span>
          <Selected value={item} />
        </li>
      ))}
    </ol>
  );
}
