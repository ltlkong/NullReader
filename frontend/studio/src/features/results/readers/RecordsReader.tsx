import { useTranslation } from "react-i18next";
import type { RecordsPart } from "@/api";
import { Address, Nothing, percent, Section, Tag } from "./common";

/** Each list of like items the page repeats, as a table: a record a row, a field a column. */
export function RecordsReader({ part }: { part: RecordsPart }) {
  const { t } = useTranslation("results", { keyPrefix: "readers.records" });
  if (part.lists.length === 0) return <Nothing>{t("none")}</Nothing>;
  return (
    <div className="grid grid-cols-[minmax(0,1fr)] gap-8">
      {part.lists.map((list, at) => {
        const fields =
          list.fields.length > 0
            ? list.fields
            : [...new Set(list.records.flatMap(Object.keys))].map((name) => ({
                name,
                kind: "",
                named_by: "",
                present: 1,
              }));
        return (
          <Section
            key={list.path}
            title={t("list", { number: at + 1, kind: list.kind })}
            count={list.records.length}
          >
            <p
              className="truncate font-mono text-note text-line"
              title={list.path}
            >
              {list.path}
            </p>
            <div className="max-h-[32rem] overflow-auto rounded-lg border border-line/20">
              <table className="w-full text-ui">
                <thead className="sticky top-0 bg-paper text-left">
                  <tr>
                    {fields.map((field) => (
                      <th
                        key={field.name}
                        className="border-b border-line/20 px-3 py-2 align-bottom font-medium whitespace-nowrap"
                      >
                        <span className="grid gap-0.5">
                          {field.name}
                          <span className="flex gap-1 font-normal">
                            {field.kind ? <Tag>{field.kind}</Tag> : null}
                            <span className="text-note text-line">
                              {percent(field.present)}
                            </span>
                          </span>
                        </span>
                      </th>
                    ))}
                  </tr>
                </thead>
                <tbody>
                  {list.records.map((record, row) => (
                    <tr
                      // biome-ignore lint/suspicious/noArrayIndexKey: records keep the page's order
                      key={row}
                      className="border-b border-line/10 last:border-0"
                    >
                      {fields.map((field) => (
                        <td
                          key={field.name}
                          className="max-w-72 px-3 py-2 align-top"
                        >
                          <Value value={record[field.name]} />
                        </td>
                      ))}
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </Section>
        );
      })}
    </div>
  );
}

function Value({ value }: { value: unknown }) {
  if (value === null || value === undefined)
    return <span className="text-line/50">—</span>;
  if (typeof value === "string")
    return /^https?:\/\//.test(value) ? (
      <Address url={value} className="text-note" />
    ) : (
      <span className="line-clamp-4">{value}</span>
    );
  if (typeof value === "number" || typeof value === "boolean")
    return <span className="font-mono">{String(value)}</span>;
  return <span className="font-mono text-note">{JSON.stringify(value)}</span>;
}
