import { Upload, X } from "lucide-react";
import { type DragEvent, type ReactNode, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { cn } from "@/shared/lib";

/**
 * A box a file is chosen in or dropped on, as tall as the composer's other inputs while empty.
 * Empty, it shows `prompt` (with `kinds`, the files it takes) and opens the picker; with a file,
 * it shows `children` and a button that takes the file away (`onClear`).
 */
export function FileDrop({
  accept,
  prompt,
  kinds,
  loaded,
  onFile,
  onClear,
  children,
}: {
  accept?: string;
  prompt: string;
  kinds: string;
  loaded: boolean;
  onFile: (file: File) => void;
  onClear: () => void;
  children?: ReactNode;
}) {
  const { t } = useTranslation("composer");
  const picker = useRef<HTMLInputElement>(null);
  const [over, setOver] = useState(false);
  const drop = (event: DragEvent) => {
    event.preventDefault();
    setOver(false);
    const dropped = event.dataTransfer.files[0];
    if (dropped) onFile(dropped);
  };
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: a drop target; the button in it picks a file
    <div
      onDragOver={(event) => {
        event.preventDefault();
        setOver(true);
      }}
      onDragLeave={() => setOver(false)}
      onDrop={drop}
      className={cn(
        "relative grid min-h-10 flex-1 content-center gap-1 rounded-lg border border-dashed border-line/40 px-3 py-1.5 transition-colors",
        over && "border-brand bg-brand-tip/20",
      )}
    >
      {loaded ? (
        <>
          {children}
          <button
            type="button"
            aria-label={t("file.remove")}
            onClick={onClear}
            className="absolute top-2.5 right-2.5 rounded p-0.5 text-line transition-colors hover:text-band"
          >
            <X className="size-4" />
          </button>
        </>
      ) : (
        <button
          type="button"
          onClick={() => picker.current?.click()}
          className="flex min-w-0 items-center gap-2 text-left text-line transition-colors hover:text-band"
        >
          <Upload className="size-4 shrink-0" />
          <span className="truncate">
            {prompt} <span className="text-note">{kinds}</span>
          </span>
        </button>
      )}
      <input
        ref={picker}
        type="file"
        accept={accept}
        hidden
        onChange={(event) => {
          const chosen = event.target.files?.[0];
          if (chosen) onFile(chosen);
          event.target.value = "";
        }}
      />
    </div>
  );
}
