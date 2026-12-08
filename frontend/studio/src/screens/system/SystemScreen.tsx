import { RefreshCw } from "lucide-react";
import { useTranslation } from "react-i18next";
import { useCapabilities } from "@/api";
import { Producers } from "@/features/system";
import { IconButton, PageHeader } from "@/shared/ui";

export function SystemScreen() {
  const { t } = useTranslation("systemScreen");
  const capabilities = useCapabilities();
  return (
    <div className="mx-auto grid max-w-6xl grid-cols-[minmax(0,1fr)] gap-6 p-8">
      <PageHeader
        title={t("title")}
        about={t("about")}
        actions={
          <IconButton
            icon={RefreshCw}
            label={t("refresh")}
            onClick={() => capabilities.refetch()}
            disabled={capabilities.isFetching}
          />
        }
      />
      {capabilities.isPending ? (
        <p className="animate-pulse text-line">{t("loading")}</p>
      ) : null}
      {capabilities.error ? (
        <p className="rounded-lg bg-fail/10 px-4 py-3 text-fail">
          {capabilities.error.message}
        </p>
      ) : null}
      {capabilities.data ? (
        <Producers capabilities={capabilities.data} />
      ) : null}
    </div>
  );
}
