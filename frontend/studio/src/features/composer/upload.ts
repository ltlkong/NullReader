import Papa from "papaparse";

/** The files a batch's addresses are read from: tables (CSV, TSV, Excel) and lists of lines. */
export const BATCH_FILES = [
  ".csv",
  ".tsv",
  ".txt",
  ".xlsx",
  "text/csv",
  "text/tab-separated-values",
  "text/plain",
  "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
].join(",");

/**
 * Whether a cell is an address: an http(s) URL, or one written without its scheme
 * (`example.com/page`), its host named with a top-level domain. A header, a name or a number is not.
 */
export function isAddress(cell: unknown): cell is string {
  if (typeof cell !== "string") return false;
  const text = cell.trim();
  if (text === "" || /\s/.test(text)) return false;
  const scheme = /^https?:\/\//i.test(text);
  if (/^[a-z][a-z0-9+.-]*:/i.test(text) && !scheme) return false;
  try {
    const url = new URL(scheme ? text : `https://${text}`);
    return /\.[a-z]{2,}$/i.test(url.hostname);
  } catch {
    return false;
  }
}

/** The addresses among a table's cells, in their order, as written. */
export function addressesIn(cells: readonly unknown[]): string[] {
  return cells.filter(isAddress).map((cell) => cell.trim());
}

/** The addresses a table's text holds (CSV, TSV, a list of lines): its cells row by row. */
export function addressesInText(text: string): string[] {
  const { data } = Papa.parse<string[]>(text, { skipEmptyLines: true });
  return addressesIn(data.flat());
}

/** Whether a file is an Excel workbook (`.xlsx`). */
function isWorkbook(file: File): boolean {
  return /\.xlsx$/i.test(file.name) || file.type.includes("spreadsheetml");
}

/**
 * The addresses an uploaded file holds, read in the browser: a workbook's cells sheet by sheet, row
 * by row (read-excel-file, loaded when a workbook is first read), else its text's
 * (`addressesInText`).
 */
export async function addressesInFile(file: File): Promise<string[]> {
  if (!isWorkbook(file)) return addressesInText(await file.text());
  const { default: readXlsxFile } = await import("read-excel-file/browser");
  const sheets = await readXlsxFile(file);
  return addressesIn(sheets.flatMap((sheet) => sheet.data.flat()));
}
