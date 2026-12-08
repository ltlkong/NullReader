import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import type { BrandingPart, Logo, Look } from "@/api";
import { copyText } from "@/shared/lib";
import { Nothing, percent, Section, Tag } from "./common";

/** What a site calls itself and what it looks like: names, logos, colours and type, each with where
 * it was read. Nothing is picked for the reader: every candidate is shown. */
export function BrandingReader({ part }: { part: BrandingPart }) {
  const { t } = useTranslation("results", { keyPrefix: "readers.branding" });
  const { style } = part;
  const looks: [string, Look | null][] = [
    [t("looks.page"), style.page],
    ...(["h1", "h2", "h3", "h4", "h5", "h6"] as const).map(
      (level) =>
        [level.toUpperCase(), style.headings[level]] as [string, Look | null],
    ),
    [t("looks.link"), style.link],
    [t("looks.button"), style.button],
  ];
  return (
    <div className="grid grid-cols-[minmax(0,1fr)] gap-8">
      <Section title={t("names")}>
        {part.names.length === 0 ? (
          <Nothing>{t("noName")}</Nothing>
        ) : (
          <div className="grid gap-2">
            {part.names.map((name, at) => (
              <div
                key={name.value}
                className="flex flex-wrap items-center gap-2"
              >
                <span
                  className={
                    at === 0 ? "text-title font-semibold" : "text-lead"
                  }
                >
                  {name.value}
                </span>
                {name.sources.map((source) => (
                  <Tag key={source}>{source}</Tag>
                ))}
              </div>
            ))}
          </div>
        )}
        {part.taglines.map((tagline) => (
          <p
            key={tagline.value}
            className="flex flex-wrap items-center gap-2 text-line"
          >
            {tagline.value}
            {tagline.sources.map((source) => (
              <Tag key={source}>{source}</Tag>
            ))}
          </p>
        ))}
      </Section>

      <Section title={t("logos")} count={part.logos.length}>
        {part.logos.length === 0 ? (
          <Nothing>{t("noLogo")}</Nothing>
        ) : (
          <div className="grid grid-cols-[repeat(auto-fill,minmax(11rem,1fr))] gap-3">
            {part.logos.map((logo, at) => (
              // A logo may repeat its address under another source: its place keys it.
              // biome-ignore lint/suspicious/noArrayIndexKey: the list is fixed and never reordered
              <LogoTile key={at} logo={logo} />
            ))}
          </div>
        )}
      </Section>

      <Section title={t("colours")}>
        <div className="grid gap-4">
          {part.declared_colors.length > 0 ? (
            <div className="flex flex-wrap gap-3">
              {part.declared_colors.map((declared) => (
                <Swatch
                  key={`${declared.source}${declared.color}`}
                  color={declared.color}
                  note={declared.source}
                />
              ))}
            </div>
          ) : null}
          {style.palette.length > 0 ? (
            <>
              <div className="flex h-8 overflow-hidden rounded-lg border border-line/20">
                {style.palette.map((entry) => (
                  <div
                    key={entry.color}
                    title={`${entry.color} · ${percent(entry.share)}`}
                    style={{
                      backgroundColor: entry.color,
                      flexGrow: entry.share,
                    }}
                  />
                ))}
              </div>
              <div className="flex flex-wrap gap-3">
                {style.palette.map((entry) => (
                  <Swatch
                    key={entry.color}
                    color={entry.color}
                    note={t("share", { percent: percent(entry.share) })}
                  />
                ))}
              </div>
            </>
          ) : (
            <Nothing>{t("noColour")}</Nothing>
          )}
        </div>
      </Section>

      <Section title={t("type")}>
        {style.fonts.length > 0 ? (
          <ul className="grid gap-2">
            {style.fonts.map((font) => (
              <li key={font.families.join(",")} className="grid gap-1">
                <div className="flex items-baseline justify-between gap-3 text-ui">
                  <span
                    className="truncate font-medium"
                    style={{ fontFamily: font.families.join(", ") }}
                  >
                    {font.families.join(", ") || t("defaultFamily")}
                  </span>
                  <span className="font-mono text-line">
                    {percent(font.share)}
                  </span>
                </div>
                <div className="h-1.5 overflow-hidden rounded-full bg-paper">
                  <div
                    className="h-full rounded-full bg-brand"
                    style={{ width: percent(font.share) }}
                  />
                </div>
              </li>
            ))}
          </ul>
        ) : null}
        <div className="overflow-hidden rounded-lg border border-line/20">
          {looks.map(([name, look]) => (
            <Specimen key={name} name={name} look={look} />
          ))}
        </div>
      </Section>
    </div>
  );
}

/** A logo on a checkered ground, so a white or transparent one shows. An inline svg is drawn as an
 * image: an image runs none of its scripts. */
function LogoTile({ logo }: { logo: Logo }) {
  const { t } = useTranslation("results", { keyPrefix: "readers.branding" });
  const src =
    logo.url ??
    (logo.markup
      ? `data:image/svg+xml;charset=utf-8,${encodeURIComponent(logo.markup)}`
      : undefined);
  const size =
    logo.width && logo.height ? `${logo.width}×${logo.height}` : logo.sizes;
  return (
    <figure className="grid overflow-hidden rounded-lg border border-line/20">
      <div className="grid h-28 place-items-center bg-[repeating-conic-gradient(var(--color-paper)_0_25%,white_0_50%)] bg-[length:16px_16px] p-4">
        {src ? (
          <img
            src={src}
            alt={logo.alt ?? logo.source}
            referrerPolicy="no-referrer"
            loading="lazy"
            className="max-h-full max-w-full object-contain"
          />
        ) : (
          <span className="text-ui text-line">{t("noImage")}</span>
        )}
      </div>
      <figcaption className="grid gap-1 border-t border-line/20 px-3 py-2 text-note">
        <span className="flex flex-wrap items-center gap-1">
          <Tag>{logo.source}</Tag>
          <span className="text-line">{logo.evidence}</span>
        </span>
        <span className="flex flex-wrap items-center gap-2 text-line">
          {size ? <span>{size}</span> : null}
          {logo.type ? <span>{logo.type}</span> : null}
          {logo.color ? <Dot color={logo.color} /> : null}
        </span>
      </figcaption>
    </figure>
  );
}

/** A colour, its hex copied on a click. */
function Swatch({ color, note }: { color: string; note: string }) {
  const { t } = useTranslation("results", { keyPrefix: "readers.branding" });
  return (
    <button
      type="button"
      onClick={() =>
        copyText(color).then(
          () => toast.success(t("copied", { color })),
          (error: Error) => toast.error(error.message),
        )
      }
      className="flex items-center gap-2 rounded-lg border border-line/20 py-1.5 pr-3 pl-1.5 text-left transition-colors hover:bg-paper"
    >
      <span
        className="size-8 rounded-md border border-line/20"
        style={{ backgroundColor: color }}
      />
      <span className="grid">
        <span className="font-mono text-ui">{color}</span>
        <span className="text-note text-line">{note}</span>
      </span>
    </button>
  );
}

function Dot({ color }: { color: string }) {
  return (
    <span className="inline-flex items-center gap-1 font-mono">
      <span
        className="size-3 rounded-full border border-line/20"
        style={{ backgroundColor: color }}
      />
      {color}
    </span>
  );
}

/** One kind of element drawn as the page draws it, with its measures. */
function Specimen({ name, look }: { name: string; look: Look | null }) {
  const { t } = useTranslation("results", { keyPrefix: "readers.branding" });
  return (
    <div className="grid grid-cols-[5rem_minmax(0,1fr)] items-center gap-4 border-b border-line/10 px-4 py-3 last:border-0">
      <span className="text-note font-medium tracking-wide text-line uppercase">
        {name}
      </span>
      {look ? (
        <div className="grid min-w-0 gap-1">
          <span
            className="truncate"
            style={{
              color: look.color ?? undefined,
              backgroundColor: look.background ?? undefined,
              fontFamily: look.font_families.join(", ") || undefined,
              fontSize: look.font_size_px
                ? `${Math.min(look.font_size_px, 48)}px`
                : undefined,
              fontWeight: look.font_weight ?? undefined,
              justifySelf: "start",
              padding: look.background ? "0.125rem 0.5rem" : undefined,
              borderRadius: "0.25rem",
            }}
          >
            {t("specimen")}
          </span>
          <span className="flex flex-wrap items-center gap-x-3 gap-y-1 text-note text-line">
            {look.font_size_px ? (
              <span>{Number(look.font_size_px.toFixed(1))}px</span>
            ) : null}
            {look.font_weight ? <span>{look.font_weight}</span> : null}
            <span className="truncate">
              {look.font_families.join(", ") || t("defaultFont")}
            </span>
            {look.color ? <Dot color={look.color} /> : null}
            {look.background ? <Dot color={look.background} /> : null}
          </span>
        </div>
      ) : (
        <span className="text-ui text-line">{t("noneShown")}</span>
      )}
    </div>
  );
}
