import { ArrowUpRight } from "lucide-react";
import type { ComponentType, ReactNode } from "react";
import { Link } from "react-router";

/** A figure of the system in a card, with what it is and a word on it; the card opens its section. */
export function Stat({
  to,
  icon: Icon,
  label,
  value,
  note,
}: {
  to: string;
  icon: ComponentType<{ className?: string }>;
  label: string;
  value: ReactNode;
  note: ReactNode;
}) {
  return (
    <Link
      to={to}
      className="group grid min-w-0 gap-1 rounded-xl border border-line/20 bg-surface px-5 py-4 outline-none transition hover:border-brand/40 hover:shadow-sm focus-visible:ring-2 focus-visible:ring-brand"
    >
      <span className="flex items-center gap-1.5 text-note text-line">
        <Icon className="size-3.5" />
        {label}
        <ArrowUpRight className="ml-auto size-3.5 opacity-0 transition-opacity group-hover:opacity-100" />
      </span>
      <span className="text-title font-semibold text-band tabular-nums">
        {value}
      </span>
      <span className="truncate text-note text-line">{note}</span>
    </Link>
  );
}
