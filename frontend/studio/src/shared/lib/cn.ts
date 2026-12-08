import { type ClassValue, clsx } from "clsx";
import { extendTailwindMerge } from "tailwind-merge";

/**
 * Tailwind's merge, told the theme's own type sizes (`shared/styles/theme.css`): unknown to it, a
 * size such as `text-note` reads as a colour, and a colour beside it would take its place.
 */
const twMerge = extendTailwindMerge({
  extend: { theme: { text: ["note", "ui", "lead", "title"] } },
});

/** Class names joined, a later Tailwind class winning over an earlier one. */
export function cn(...inputs: ClassValue[]): string {
  return twMerge(clsx(inputs));
}
