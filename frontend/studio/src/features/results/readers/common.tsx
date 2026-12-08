import type { ReactNode } from "react";
import { cn } from "@/shared/lib";

/** A titled part of a reader, with how many it holds. */
export function Section({
  title,
  count,
  children,
}: {
  title: string;
  count?: number;
  children: ReactNode;
}) {
  return (
    <section className="grid grid-cols-[minmax(0,1fr)] gap-3">
      <h3 className="flex items-baseline gap-2 text-note font-medium tracking-wide text-line uppercase">
        {title}
        {count !== undefined ? (
          <span className="rounded-full bg-paper px-2 font-mono normal-case">
            {count}
          </span>
        ) : null}
      </h3>
      {children}
    </section>
  );
}

/** An address that opens beside the studio. */
export function Address({
  url,
  children,
  className,
}: {
  url: string;
  children?: ReactNode;
  className?: string;
}) {
  return (
    <a
      href={url}
      target="_blank"
      rel="noreferrer"
      className={cn(
        "break-all font-mono text-ui text-action hover:underline",
        className,
      )}
    >
      {children ?? url}
    </a>
  );
}

/** A small label: where a value was read, what kind it is. */
export function Tag({ children }: { children: ReactNode }) {
  return (
    <span className="rounded border border-line/20 bg-paper px-1.5 py-px font-mono text-note text-line">
      {children}
    </span>
  );
}

/** What a reader shows when the part holds nothing. */
export function Nothing({ children }: { children: ReactNode }) {
  return <p className="text-line">{children}</p>;
}

/** A share (0 to 1) as a percentage. */
export const percent = (share: number) =>
  `${(share * 100).toFixed(share < 0.1 ? 1 : 0)}%`;
