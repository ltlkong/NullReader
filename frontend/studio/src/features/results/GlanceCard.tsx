import { useTranslation } from "react-i18next";
import type { Glance } from "./glance";

/** What the glance says first, in this order; any other field follows, as written. */
const ABOUT = [
  "site",
  "type",
  "language",
  "author",
  "published",
  "modified",
  "words",
  "links",
];
const SHOWN = new Set([
  "title",
  "description",
  "url",
  "canonical",
  "sections",
  ...ABOUT,
]);

const text = (value: unknown) =>
  typeof value === "string" || typeof value === "number"
    ? String(value)
    : undefined;

/** A page's glance: its title and description, where it is, what it is, and its sections. */
export function GlanceCard({ glance }: { glance: Glance }) {
  const { t } = useTranslation("results");
  const title = text(glance.title);
  const description = text(glance.description);
  const url = text(glance.url);
  const canonical = text(glance.canonical);
  const seen = new Map<string, number>();
  // A section's name may repeat: its key is the name and which time it comes.
  const sections = (
    Array.isArray(glance.sections) ? glance.sections.map(text) : []
  )
    .filter((name): name is string => name !== undefined)
    .map((name) => {
      const time = (seen.get(name) ?? 0) + 1;
      seen.set(name, time);
      return { name, key: `${name}#${time}` };
    });
  const facts = [
    ...ABOUT,
    ...Object.keys(glance).filter((key) => !SHOWN.has(key)),
  ]
    .map((key) => [key, text(glance[key])] as const)
    .filter(([, value]) => value !== undefined);

  return (
    <aside className="mx-auto mb-8 grid w-full max-w-3xl gap-3 rounded-xl border border-line/20 bg-paper/60 p-5">
      <span className="text-note font-medium tracking-wide text-line uppercase">
        {t("glance.title")}
      </span>
      {title ? <h3 className="text-lead font-semibold">{title}</h3> : null}
      {description ? <p className="text-line">{description}</p> : null}
      {url ? <Address label="url" value={url} /> : null}
      {canonical && canonical !== url ? (
        <Address label="canonical" value={canonical} />
      ) : null}
      {facts.length > 0 ? (
        <dl className="flex flex-wrap gap-x-6 gap-y-1 text-ui">
          {facts.map(([key, value]) => (
            <div key={key} className="flex gap-1.5">
              <dt className="text-line">{key}</dt>
              <dd className="font-medium">{value}</dd>
            </div>
          ))}
        </dl>
      ) : null}
      {sections.length > 0 ? (
        <ol className="flex flex-wrap gap-2">
          {sections.map((section) => (
            <li
              key={section.key}
              className="rounded-full border border-line/30 bg-surface px-3 py-0.5 text-ui"
            >
              {section.name}
            </li>
          ))}
        </ol>
      ) : null}
    </aside>
  );
}

function Address({ label, value }: { label: string; value: string }) {
  return (
    <p className="flex gap-2 text-ui">
      <span className="text-line">{label}</span>
      <a
        href={value}
        target="_blank"
        rel="noreferrer"
        className="truncate font-mono text-action hover:underline"
      >
        {value}
      </a>
    </p>
  );
}
