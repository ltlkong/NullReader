import { useTranslation } from "react-i18next";
import type { MediaPart } from "@/api";
import { Address, Nothing, Section } from "./common";

/** The page's images as a gallery, its videos and audio as addresses. */
export function MediaReader({ part }: { part: MediaPart }) {
  const { t } = useTranslation("results", { keyPrefix: "readers.media" });
  const images = part.images.filter((image) => image.url);
  return (
    <div className="grid grid-cols-[minmax(0,1fr)] gap-8">
      <Section title={t("images")} count={images.length}>
        {images.length === 0 ? (
          <Nothing>{t("none")}</Nothing>
        ) : (
          <div className="grid grid-cols-[repeat(auto-fill,minmax(10rem,1fr))] gap-3">
            {images.map((image, at) => (
              <a
                // biome-ignore lint/suspicious/noArrayIndexKey: an image may repeat on a page
                key={at}
                href={image.link ?? image.url ?? undefined}
                target="_blank"
                rel="noreferrer"
                className="group grid content-start overflow-hidden rounded-lg border border-line/20 transition-colors hover:border-action"
              >
                <div className="aspect-square overflow-hidden bg-paper">
                  <img
                    src={image.url ?? undefined}
                    alt={image.alt ?? ""}
                    loading="lazy"
                    referrerPolicy="no-referrer"
                    className="size-full object-contain"
                  />
                </div>
                <span className="grid gap-0.5 border-t border-line/20 px-2 py-1.5 text-note">
                  <span className="line-clamp-2">
                    {image.alt || image.title || (
                      <span className="text-line">{t("noAlt")}</span>
                    )}
                  </span>
                  {image.width && image.height ? (
                    <span className="text-line">
                      {image.width}×{image.height}
                    </span>
                  ) : null}
                </span>
              </a>
            ))}
          </div>
        )}
      </Section>
      <Sources title={t("videos")} items={part.videos} />
      <Sources title={t("audio")} items={part.audios} />
    </div>
  );
}

function Sources({
  title,
  items,
}: {
  title: string;
  items: {
    url: string | null;
    title: string | null;
    sources: { url: string }[];
  }[];
}) {
  if (items.length === 0) return null;
  return (
    <Section title={title} count={items.length}>
      <ul className="grid gap-2">
        {items.map((item, at) => (
          // biome-ignore lint/suspicious/noArrayIndexKey: an item may repeat on a page
          <li key={at} className="grid gap-0.5">
            {item.title ? (
              <span className="font-medium">{item.title}</span>
            ) : null}
            {[item.url, ...item.sources.map((source) => source.url)]
              .filter((url): url is string => Boolean(url))
              .map((url) => (
                <Address key={url} url={url} />
              ))}
          </li>
        ))}
      </ul>
    </Section>
  );
}
