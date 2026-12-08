import type { ReactNode } from "react";
import { cn } from "@/shared/lib";

/** A white panel on the console's paper, with a title row when given. */
export function Panel({
  title,
  actions,
  children,
  className,
}: {
  title?: ReactNode;
  actions?: ReactNode;
  children: ReactNode;
  className?: string;
}) {
  return (
    <section
      className={cn(
        "overflow-hidden rounded-xl border border-line/20 bg-surface",
        className,
      )}
    >
      {title || actions ? (
        <header className="flex min-h-12 items-center gap-3 border-b border-line/20 px-6 py-2">
          <h2 className="font-semibold">{title}</h2>
          <div className="ml-auto flex items-center gap-2">{actions}</div>
        </header>
      ) : null}
      {children}
    </section>
  );
}
