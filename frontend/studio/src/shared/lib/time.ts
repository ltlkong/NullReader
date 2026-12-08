import i18next from "i18next";

const STEPS: [Intl.RelativeTimeFormatUnit, number][] = [
  ["second", 60],
  ["minute", 60],
  ["hour", 24],
  ["day", 30],
  ["month", 12],
  ["year", Number.POSITIVE_INFINITY],
];

/** How long ago a time was, in words ("3 minutes ago"), from `now`, in the language shown. */
export function ago(atMs: number, nowMs: number): string {
  const relative = new Intl.RelativeTimeFormat(i18next.language, {
    numeric: "auto",
  });
  let amount = (atMs - nowMs) / 1000;
  for (const [unit, size] of STEPS) {
    if (Math.abs(amount) < size)
      return relative.format(Math.round(amount), unit);
    amount /= size;
  }
  return relative.format(Math.round(amount), "year");
}

/** A time in full, in the reader's own time zone and the language shown. */
export function dateTime(atMs: number): string {
  return new Intl.DateTimeFormat(i18next.language, {
    dateStyle: "medium",
    timeStyle: "medium",
  }).format(atMs);
}

/** A duration as a person reads it: 840 ms, 2.7 s, 3 min 4 s. */
export function duration(ms: number): string {
  if (ms < 1000) return `${Math.round(ms)} ms`;
  if (ms < 60_000) return `${(ms / 1000).toFixed(1)} s`;
  return `${Math.floor(ms / 60_000)} min ${Math.round((ms % 60_000) / 1000)} s`;
}
