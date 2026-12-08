import type { FallbackProps } from "react-error-boundary";
import { useTranslation } from "react-i18next";
import { Button } from "@/shared/ui";

/** What a fault in the studio's own code shows, in place of a blank page. */
export function Failure({ error, resetErrorBoundary }: FallbackProps) {
  const { t } = useTranslation();
  return (
    <main className="grid min-h-screen place-items-center bg-paper p-6 text-band">
      <div className="grid max-w-lg gap-4">
        <h1 className="text-lead font-semibold">{t("failure.title")}</h1>
        <pre className="overflow-auto whitespace-pre-wrap rounded-lg bg-surface p-4 font-mono text-ui text-fail">
          {error instanceof Error ? error.message : String(error)}
        </pre>
        <Button onClick={resetErrorBoundary} className="justify-self-start">
          {t("failure.retry")}
        </Button>
      </div>
    </main>
  );
}
