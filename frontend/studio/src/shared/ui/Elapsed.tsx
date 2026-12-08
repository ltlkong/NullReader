import { useState } from "react";
import { useInterval } from "usehooks-ts";

/** How often the count is drawn again: a tenth of a second, the count's own precision. */
const TICK_MS = 100;

/** The seconds gone since it was first drawn, counted up as they pass ("3.4s"). */
export function Elapsed({ className }: { className?: string }) {
  const [since] = useState(() => Date.now());
  const [now, setNow] = useState(since);
  useInterval(() => setNow(Date.now()), TICK_MS);
  return (
    <span className={className} style={{ fontVariantNumeric: "tabular-nums" }}>
      {((now - since) / 1000).toFixed(1)}s
    </span>
  );
}
