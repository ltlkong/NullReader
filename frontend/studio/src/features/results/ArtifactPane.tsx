import { lazy, Suspense, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { type Artifact, blobUrl, useBlobText } from "@/api";
import { Code, Segmented } from "@/shared/ui";
import { PageFrame } from "./PageFrame";
import { readerOf } from "./readers";
import { languageOf, parseJson, viewOf } from "./views";

// The Markdown reader (and the parsers under it) loads on first use, out of the page's first download.
const MarkdownReader = lazy(() => import("./MarkdownReader"));

const READ = ["reader", "source"] as const;

/** One artifact's content, drawn by what it is; `address` is the page it was made of. */
export function ArtifactPane({
  artifact,
  address,
}: {
  artifact: Artifact;
  address: string;
}) {
  const { t } = useTranslation("results");
  const view = viewOf(artifact);
  if (view === "image")
    return (
      <img
        src={blobUrl(artifact.storage_key)}
        alt={artifact.format}
        className="mx-auto max-w-full rounded border border-line/20"
      />
    );
  if (view === "binary")
    return (
      <p className="text-line">
        {t("artifact.binary", { size: artifact.size.toLocaleString() })}
      </p>
    );
  return <TextPane artifact={artifact} address={address} />;
}

function TextPane({
  artifact,
  address,
}: {
  artifact: Artifact;
  address: string;
}) {
  const { t } = useTranslation("results");
  const view = viewOf(artifact);
  const [mode, setMode] = useState<"reader" | "source">("reader");
  const { data, error, isPending } = useBlobText(artifact.storage_key);
  const json = useMemo(
    () => (view === "json" && data !== undefined ? parseJson(data) : undefined),
    [view, data],
  );
  const reader = useMemo(
    () => (json !== undefined ? readerOf(artifact.format, json) : undefined),
    [artifact.format, json],
  );
  if (isPending)
    return <p className="animate-pulse text-line">{t("loading")}</p>;
  if (error) return <p className="text-fail">{error.message}</p>;
  const readable =
    view === "markdown" || view === "page" || reader !== undefined;
  const source = json !== undefined ? JSON.stringify(json, null, 2) : data;
  return (
    // As tall as the card's content: a page drawn in its frame fills what is left of it.
    <div className="flex h-full min-w-0 flex-col gap-4">
      {readable ? (
        <div className="flex shrink-0 items-center justify-between">
          <Segmented
            value={mode}
            onChange={setMode}
            options={READ.map((value) => ({
              value,
              label: t(`artifact.${value}`),
            }))}
          />
          <span className="text-note text-line">
            {t("artifact.bytes", { size: artifact.size.toLocaleString() })}
          </span>
        </div>
      ) : null}
      {readable && mode === "reader" ? (
        view === "page" ? (
          <PageFrame html={data} address={address} />
        ) : (
          (reader ?? (
            <Suspense
              fallback={
                <p className="animate-pulse text-line">{t("loading")}</p>
              }
            >
              <MarkdownReader markdown={data} />
            </Suspense>
          ))
        )
      ) : (
        <Code code={source} language={languageOf(artifact)} fill />
      )}
    </div>
  );
}
