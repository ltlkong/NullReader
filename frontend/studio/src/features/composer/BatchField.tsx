import { FileSpreadsheet } from "lucide-react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { cn } from "@/shared/lib";
import { FileDrop } from "./FileDrop";
import { addressesOf } from "./request";
import { addressesInFile, BATCH_FILES } from "./upload";

/** The most addresses a batch may list (the API's `BATCH_URLS_MOST`). */
const MOST = 1_000;
/** How many of the file's addresses are shown. */
const SHOWN = 2;

/**
 * A batch's addresses, taken from a file only, chosen or dropped (CSV, TSV, Excel, a list of lines)
 * and read in the browser: the file's name, how many addresses it holds and the first of them.
 * `value` holds them one a line.
 */
export function BatchField({
  value,
  onChange,
}: {
  value: string;
  onChange: (value: string) => void;
}) {
  const { t } = useTranslation("composer");
  const [file, setFile] = useState<string>();
  const [failure, setFailure] = useState<string>();
  const addresses = addressesOf(value);

  const read = async (chosen: File) => {
    setFailure(undefined);
    try {
      const found = await addressesInFile(chosen);
      setFile(chosen.name);
      onChange(found.join("\n"));
      if (found.length === 0)
        setFailure(t("batch.none", { name: chosen.name }));
    } catch (error) {
      setFile(undefined);
      onChange("");
      setFailure(
        t("file.notRead", {
          name: chosen.name,
          reason: (error as Error).message,
        }),
      );
    }
  };

  return (
    <div className="grid flex-1 gap-1">
      <FileDrop
        accept={BATCH_FILES}
        prompt={t("batch.choose")}
        kinds={t("batch.kinds")}
        loaded={Boolean(file) && addresses.length > 0}
        onFile={(chosen) => void read(chosen)}
        onClear={() => {
          setFile(undefined);
          onChange("");
        }}
      >
        <div className="flex items-center gap-2 pr-6">
          <FileSpreadsheet className="size-4 shrink-0 text-line" />
          <span className="truncate font-medium">{file}</span>
          <span
            className={cn(
              "shrink-0 text-note text-line",
              addresses.length > MOST && "text-fail",
            )}
          >
            {t("batch.count", { count: addresses.length })}
            {addresses.length > MOST
              ? ` ${t("batch.most", { most: MOST })}`
              : ""}
          </span>
        </div>
        <ul className="grid font-mono text-note text-line">
          {addresses.slice(0, SHOWN).map((address, at) => (
            // biome-ignore lint/suspicious/noArrayIndexKey: a file may list an address twice
            <li key={at} className="truncate">
              {address}
            </li>
          ))}
          {addresses.length > SHOWN ? (
            <li>
              <span className="mt-0.5 inline-block rounded-full bg-brand-tip/40 px-2 font-sans text-brand-deep">
                {t("batch.more", { count: addresses.length - SHOWN })}
              </span>
            </li>
          ) : null}
        </ul>
      </FileDrop>
      {failure ? <p className="text-note text-fail">{failure}</p> : null}
    </div>
  );
}
