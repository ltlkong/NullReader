import { FileText } from "lucide-react";
import { useTranslation } from "react-i18next";
import { FileDrop } from "./FileDrop";

/** How large a file is, as a person reads it. */
function sizeOf(bytes: number): string {
  const units = ["B", "KB", "MB", "GB"];
  let size = bytes;
  let unit = 0;
  while (size >= 1024 && unit < units.length - 1) {
    size /= 1024;
    unit += 1;
  }
  return `${unit === 0 ? size : size.toFixed(1)} ${units[unit]}`;
}

/**
 * The file a parse sends, chosen or dropped: any file; what it is, the gateway tells from its type,
 * its name or its bytes. Shown by its name and size.
 */
export function ParseField({
  file,
  onChange,
}: {
  file: File | null;
  onChange: (file: File | null) => void;
}) {
  const { t } = useTranslation("composer");
  return (
    <FileDrop
      prompt={t("parse.choose")}
      kinds={t("parse.kinds")}
      loaded={file !== null}
      onFile={onChange}
      onClear={() => onChange(null)}
    >
      {file ? (
        <div className="flex items-center gap-2 pr-6">
          <FileText className="size-4 shrink-0 text-line" />
          <span className="truncate font-medium">{file.name}</span>
          <span className="shrink-0 text-note text-line">
            {sizeOf(file.size)}
          </span>
        </div>
      ) : null}
    </FileDrop>
  );
}
