import { Copy, Download, Link2, Maximize2, Minimize2 } from "lucide-react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { type Artifact, blobUrl, type Task, useBlobText } from "@/api";
import { copyText } from "@/shared/lib";
import { IconButton } from "@/shared/ui";
import { StatusBadge } from "./StatusBadge";
import { fileNameOf, isText } from "./views";

/** What can be done with the tab shown: copy it, copy its link, download it, see it full screen. */
export function ResultToolbar({
  task,
  artifact,
  full,
  onFull,
}: {
  task: Task;
  artifact: Artifact | undefined;
  full: boolean;
  onFull: () => void;
}) {
  const { t } = useTranslation("results");
  const text = useBlobText(
    artifact && isText(artifact) ? artifact.storage_key : undefined,
  );
  const copy = (what: string, value: string) =>
    copyText(value).then(
      () => toast.success(t("toolbar.copied", { what })),
      (error: Error) =>
        toast.error(t("toolbar.notCopied", { what, error: error.message })),
    );
  const copyShown = () =>
    artifact
      ? text.data !== undefined && copy(artifact.format, text.data)
      : copy(t("view.response"), JSON.stringify(task, null, 2));

  return (
    <div className="ml-auto flex flex-wrap items-center gap-2">
      <StatusBadge task={task} />
      <IconButton
        icon={Copy}
        label={t("toolbar.copy")}
        onClick={copyShown}
        disabled={artifact !== undefined && text.data === undefined}
      />
      {artifact ? (
        <>
          <IconButton
            icon={Link2}
            label={t("toolbar.copyLink")}
            onClick={() =>
              copy(t("toolbar.link"), blobUrl(artifact.storage_key))
            }
          />
          <IconButton
            icon={Download}
            label={t("toolbar.download")}
            href={blobUrl(artifact.storage_key)}
            download={fileNameOf(artifact)}
          />
        </>
      ) : null}
      <IconButton
        icon={full ? Minimize2 : Maximize2}
        label={full ? t("toolbar.exitFullScreen") : t("toolbar.fullScreen")}
        showLabel={false}
        onClick={onFull}
      />
    </div>
  );
}
