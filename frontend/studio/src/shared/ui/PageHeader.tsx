import type { ReactNode } from "react";

/** A console screen's title, what it is, and its actions. */
export function PageHeader({
  title,
  about,
  actions,
}: {
  title: ReactNode;
  about?: ReactNode;
  actions?: ReactNode;
}) {
  return (
    <header className="flex flex-wrap items-end gap-4">
      <div className="min-w-0">
        <h1 className="truncate text-title font-semibold">{title}</h1>
        {about ? <p className="mt-1 text-line">{about}</p> : null}
      </div>
      <div className="ml-auto flex items-center gap-2">{actions}</div>
    </header>
  );
}
