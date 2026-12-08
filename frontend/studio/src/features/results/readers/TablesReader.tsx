import { useTranslation } from "react-i18next";
import type { TableCell, TableSlot, TablesPart } from "@/api";
import { Address, Nothing, Section, Tag } from "./common";

type Table = TablesPart["tables"][number];

const isCell = (slot: TableSlot | null): slot is TableCell =>
  slot !== null && "text" in slot;

/** Each data table drawn as a table, its cells spanning as the page spans them. */
export function TablesReader({ part }: { part: TablesPart }) {
  const { t } = useTranslation("results", { keyPrefix: "readers.tables" });
  if (part.tables.length === 0) return <Nothing>{t("none")}</Nothing>;
  return (
    <div className="grid grid-cols-[minmax(0,1fr)] gap-8">
      {part.tables.map((table, at) => (
        <Section
          // biome-ignore lint/suspicious/noArrayIndexKey: a table is named by its place in the list
          key={at}
          title={
            table.caption
              ? t("tableCaption", { number: at + 1, caption: table.caption })
              : t("table", { number: at + 1 })
          }
        >
          <p className="flex flex-wrap items-center gap-2 text-ui text-line">
            <Tag>{table.kind}</Tag>
            {t("size", { rows: table.rows.length, columns: table.columns })}
            {table.heading ? (
              <span>{t("under", { heading: table.heading })}</span>
            ) : null}
            {table.in ? (
              <span>
                {t("inside", {
                  table: table.in.table + 1,
                  row: table.in.row + 1,
                })}
              </span>
            ) : null}
          </p>
          <TableGrid table={table} />
        </Section>
      ))}
    </div>
  );
}

function TableGrid({ table }: { table: Table }) {
  // How far each cell spans: the places a cell covers name the place it starts at.
  const spans = new Map<string, { rows: number; columns: number }>();
  table.rows.forEach((row, r) => {
    row.forEach((slot, c) => {
      const [startRow, startColumn] =
        slot && "spanned_from" in slot ? slot.spanned_from : [r, c];
      const key = `${startRow},${startColumn}`;
      const span = spans.get(key) ?? { rows: 1, columns: 1 };
      span.rows = Math.max(span.rows, r - startRow + 1);
      span.columns = Math.max(span.columns, c - startColumn + 1);
      spans.set(key, span);
    });
  });
  return (
    <div className="overflow-x-auto rounded-lg border border-line/20">
      <table className="w-full border-collapse text-ui">
        <tbody>
          {table.rows.map((row, r) => (
            // biome-ignore lint/suspicious/noArrayIndexKey: rows are places on the table's grid
            <tr key={r}>
              {row.map((slot, c) => {
                if (slot !== null && !isCell(slot)) return null;
                const span = spans.get(`${r},${c}`);
                const head =
                  r < table.header_rows ||
                  c < table.header_columns ||
                  slot?.header;
                const Cell = head ? "th" : "td";
                return (
                  <Cell
                    // biome-ignore lint/suspicious/noArrayIndexKey: cells are places on the table's grid
                    key={c}
                    rowSpan={span?.rows}
                    colSpan={span?.columns}
                    className={
                      head
                        ? "border border-line/15 bg-paper px-3 py-2 text-left align-top font-medium"
                        : "border border-line/15 px-3 py-2 align-top"
                    }
                  >
                    {slot ? <CellContent cell={slot} /> : null}
                  </Cell>
                );
              })}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function CellContent({ cell }: { cell: TableCell }) {
  const { t } = useTranslation("results", { keyPrefix: "readers.tables" });
  // A cell that is its one link is drawn as that link; other links follow its text by their own.
  const [only] = cell.links;
  const whole =
    cell.links.length === 1 && only?.text.trim() === cell.text.trim();
  return (
    <div className="grid gap-1">
      {whole && only ? (
        <Address url={only.url} className="font-sans break-words">
          {cell.text}
        </Address>
      ) : (
        <>
          <span className="whitespace-pre-line">{cell.text}</span>
          {cell.links
            .filter((link) => link.text.trim())
            .map((link) => (
              <Address
                key={link.url}
                url={link.url}
                className="font-sans text-note break-words"
              >
                {link.text}
              </Address>
            ))}
        </>
      )}
      {cell.tables.map((inner) => (
        <span key={inner} className="text-note text-line">
          {t("holds", { number: inner + 1 })}
        </span>
      ))}
    </div>
  );
}
