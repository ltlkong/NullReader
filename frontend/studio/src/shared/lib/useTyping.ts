import { useEffect, useState } from "react";
import { useMediaQuery } from "usehooks-ts";

/** How long a character takes to be typed, and to be taken back, in ms. */
const TYPE_MS = 80;
const ERASE_MS = 40;
/** How long a whole text stays, and the empty field before the next is typed, in ms. */
const HOLD_MS = 2000;
const EMPTY_MS = 500;

/**
 * `texts` as if typed, one after another and round again: a character at a time, held, then
 * taken back. The first, whole and still, where the system asks for less motion.
 */
export function useTyping(texts: readonly string[]): string {
  const still = useMediaQuery("(prefers-reduced-motion: reduce)");
  const [at, setAt] = useState(0);
  const [typed, setTyped] = useState(0);
  const [erasing, setErasing] = useState(false);
  // Other texts are typed from the first's start.
  const key = texts.join("\n");
  const [typing, setTyping] = useState(key);
  if (typing !== key) {
    setTyping(key);
    setAt(0);
    setTyped(0);
    setErasing(false);
  }
  const text = texts[at % texts.length] ?? "";
  useEffect(() => {
    if (still) return;
    const whole = typed >= text.length;
    const delay = erasing
      ? typed === 0
        ? EMPTY_MS
        : ERASE_MS
      : whole
        ? HOLD_MS
        : TYPE_MS;
    const timer = setTimeout(() => {
      if (erasing) {
        if (typed > 0) {
          setTyped(typed - 1);
        } else {
          setErasing(false);
          setAt((at + 1) % texts.length);
        }
      } else if (whole) {
        setErasing(true);
      } else {
        setTyped(typed + 1);
      }
    }, delay);
    return () => clearTimeout(timer);
  }, [still, text, typed, erasing, at, texts.length]);
  return still ? (texts[0] ?? "") : text.slice(0, typed);
}
