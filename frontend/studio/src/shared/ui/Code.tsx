import { lazy, Suspense } from "react";
import { useTranslation } from "react-i18next";
import type { Language } from "./language";

// The viewer and its languages load when one is first shown, out of the page's first download.
const CodeView = lazy(() => import("./CodeView"));

/**
 * Source text to read, coloured by its language; only the lines in view are drawn. `fill`: as tall
 * as what holds it (a flex column's rest), scrolling inside itself; else as tall as its text, up to
 * a bound.
 */
export function Code({
  code,
  language,
  fill = false,
}: {
  code: string;
  language: Language;
  fill?: boolean;
}) {
  const { t } = useTranslation("ui");
  return (
    <Suspense
      fallback={<p className="animate-pulse text-line">{t("loading")}</p>}
    >
      <div className={fill ? "min-h-0 flex-1" : undefined}>
        <CodeView
          value={code}
          language={language}
          {...(fill ? { height: "100%" } : { maxHeight: "24rem" })}
        />
      </div>
    </Suspense>
  );
}
