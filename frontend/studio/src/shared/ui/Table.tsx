import type { ReactNode } from "react";
import { cn } from "@/shared/lib";

export type Column<T> = {
  header: string;
  cell: (row: T) => ReactNode;
  className?: string;
};

/** Rows under named columns; a row is a link when `onOpen` is given. `fixed`: the columns keep the
 * widths their classes give, and those with none share the rest (a long address truncates in it). */
export function Table<T>({
  rows,
  columns,
  rowKey,
  onOpen,
  empty,
  fixed = false,
}: {
  rows: readonly T[];
  columns: readonly Column<T>[];
  rowKey: (row: T) => string;
  onOpen?: (row: T) => void;
  empty: string;
  fixed?: boolean;
}) {
  if (rows.length === 0)
    return <p className="px-6 py-10 text-center text-line">{empty}</p>;
  return (
    <div className="overflow-x-auto">
      <table
        className={cn(
          "w-full text-left text-ui",
          fixed && "min-w-[44rem] table-fixed",
        )}
      >
        <thead className="border-b border-line/20 text-note tracking-wide text-line uppercase">
          <tr>
            {columns.map((column) => (
              <th
                key={column.header}
                className={cn(
                  "px-4 py-3 font-medium first:pl-6 last:pr-6",
                  column.className,
                )}
              >
                {column.header}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {rows.map((row) => (
            <tr
              key={rowKey(row)}
              onClick={onOpen ? () => onOpen(row) : undefined}
              onKeyDown={
                onOpen
                  ? (event) => event.key === "Enter" && onOpen(row)
                  : undefined
              }
              tabIndex={onOpen ? 0 : undefined}
              className={cn(
                "border-b border-line/10 transition-colors last:border-0",
                onOpen &&
                  "cursor-pointer outline-none hover:bg-paper focus-visible:bg-paper",
              )}
            >
              {columns.map((column) => (
                <td
                  key={column.header}
                  className={cn(
                    "px-4 py-3 first:pl-6 last:pr-6",
                    column.className,
                  )}
                >
                  {column.cell(row)}
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
