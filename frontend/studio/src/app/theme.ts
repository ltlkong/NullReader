import { useEffect } from "react";
import { useLocalStorage, useMediaQuery } from "usehooks-ts";

/** The themes the console is shown in: Auto follows the system's. */
export const THEMES = ["light", "dark", "auto"] as const;
export type Theme = (typeof THEMES)[number];

/**
 * Where the theme chosen is kept in the browser. `index.html` reads it too, before the page is
 * drawn, so that a dark console never opens light.
 */
const KEY = "nullreader.theme";

/** The theme chosen (Auto until one is), kept across reloads, and its dark set on the root. */
export function useTheme(): [Theme, (theme: Theme) => void] {
  const [stored, setTheme] = useLocalStorage<Theme>(KEY, "auto");
  const theme = THEMES.includes(stored) ? stored : "auto";
  const systemDark = useMediaQuery("(prefers-color-scheme: dark)");
  const dark = theme === "dark" || (theme === "auto" && systemDark);
  useEffect(() => {
    document.documentElement.classList.toggle("dark", dark);
  }, [dark]);
  return [theme, setTheme];
}
