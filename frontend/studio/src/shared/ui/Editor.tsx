import { lazy, Suspense } from "react";
import { useTranslation } from "react-i18next";

// The editor and its languages load when one is first shown, out of the page's first download.
const CodeView = lazy(() => import("./CodeView"));

/** A text to edit, coloured by its language. */
export function Editor(props: {
  value: string;
  onChange: (value: string) => void;
  language: "yaml" | "json";
}) {
  const { t } = useTranslation("ui");
  return (
    <Suspense
      fallback={<p className="animate-pulse text-line">{t("loadingEditor")}</p>}
    >
      <CodeView {...props} height="60vh" />
    </Suspense>
  );
}
