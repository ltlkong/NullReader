import { ArrowRight } from "lucide-react";
import { useTranslation } from "react-i18next";
import { cn, useTyping } from "@/shared/lib";
import { Button, Choice, Elapsed, startDotWave } from "@/shared/ui";
import { BatchField } from "./BatchField";
import { MODES, type Mode } from "./modes";
import { ParseField } from "./ParseField";
import { withoutScheme } from "./url";

/** What the address field's placeholder types, one after another. */
const ADDRESSES = [
  "news.ycombinator.com",
  "github.com/rust-lang/rust",
  "en.wikipedia.org/wiki/Web_scraping",
  "www.python.org",
  "docs.rs/tokio",
] as const;
/** What a search's placeholder types. */
const QUERIES = [
  "best rust web frameworks",
  "how to scrape a website politely",
  "open source web crawlers",
  "latest papers on retrieval augmented generation",
] as const;

/**
 * The mode and the one input: an address (with `https://` shown before it), for a search a query,
 * for a batch its addresses (`BatchField`), for a parse its file (`ParseField`). Each part is as
 * tall as the others, so that the mode, the input and run stand on one line in every mode.
 */
export function UrlBar({
  mode,
  onModeChange,
  value,
  onChange,
  file = null,
  onFileChange,
  onRun,
  running = false,
}: {
  mode: Mode;
  onModeChange: (mode: Mode) => void;
  value: string;
  onChange: (value: string) => void;
  file?: File | null;
  onFileChange?: (file: File | null) => void;
  onRun?: () => void;
  running?: boolean;
}) {
  const { t } = useTranslation("composer");
  const search = mode === "search";
  // Examples typed out one after another while the field is empty.
  const placeholder = useTyping(search ? QUERIES : ADDRESSES);
  const ready = mode === "parse" ? file !== null : value.trim() !== "";
  const modes = MODES.map((each) => ({
    value: each,
    label: t(`modes.${each}`),
  }));
  return (
    <form
      className="flex items-start gap-3"
      onSubmit={(event) => {
        event.preventDefault();
        // A run sends a ripple through the page's dots out from the whole bar.
        if (onRun && !running && ready) {
          startDotWave(event.currentTarget.getBoundingClientRect());
        }
        onRun?.();
      }}
    >
      <div className="flex h-10 shrink-0 items-center gap-3">
        <Choice value={mode} onChange={onModeChange} options={modes} />
        <span className="h-5 w-px bg-line/40" />
      </div>
      {mode === "batch" ? (
        <BatchField value={value} onChange={onChange} />
      ) : mode === "parse" ? (
        <ParseField file={file} onChange={(chosen) => onFileChange?.(chosen)} />
      ) : (
        <label className="flex h-10 flex-1 items-center font-mono text-lead">
          {search ? null : <span className="text-band">https://</span>}
          <input
            value={value}
            onChange={(event) =>
              onChange(
                search ? event.target.value : withoutScheme(event.target.value),
              )
            }
            placeholder={placeholder}
            aria-label={search ? t("bar.query") : t("bar.address")}
            className="w-full bg-transparent text-band outline-none placeholder:text-line/70"
          />
        </label>
      )}
      <Button
        type="submit"
        disabled={!onRun || !ready || running}
        aria-label={running ? t("bar.running") : t("bar.run")}
        // While it runs, the button counts the seconds the request has taken.
        className={cn(
          "grid h-10 min-w-10 shrink-0 place-items-center rounded-lg p-0",
          running && "px-3 disabled:opacity-100",
        )}
      >
        {running ? (
          <Elapsed className="font-mono text-note" />
        ) : (
          <ArrowRight className="size-4" />
        )}
      </Button>
    </form>
  );
}
