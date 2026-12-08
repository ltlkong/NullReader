import type { ReactNode } from "react";
import { cn } from "@/shared/lib";

const TONES = {
  ok: "bg-ok/10 text-ok",
  fail: "bg-fail/10 text-fail",
  busy: "bg-brand-tip/30 text-brand-deep",
  quiet: "bg-paper text-line",
} as const;

/** A short state in a coloured pill, with a dot. */
export function Pill({
  tone,
  children,
}: {
  tone: keyof typeof TONES;
  children: ReactNode;
}) {
  return (
    <span
      className={cn(
        "inline-flex items-center gap-1.5 whitespace-nowrap rounded-full px-2.5 py-0.5 text-ui",
        TONES[tone],
      )}
    >
      <span
        className={cn(
          "size-1.5 rounded-full bg-current",
          tone === "busy" && "animate-pulse",
        )}
      />
      {children}
    </span>
  );
}
