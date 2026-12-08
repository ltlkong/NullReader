import i18next from "i18next";
import { useEffect } from "react";
import { useLocalStorage } from "usehooks-ts";
import { firstLocale, LOCALE_KEY, LOCALES, type Locale } from "./i18n";

/** The language chosen (the browser's own until one is), kept across reloads, and shown. */
export function useLocale(): [Locale, (locale: Locale) => void] {
  const [stored, setLocale] = useLocalStorage<Locale>(LOCALE_KEY, firstLocale);
  const locale = LOCALES.includes(stored) ? stored : "en";
  useEffect(() => {
    i18next.changeLanguage(locale);
    document.documentElement.lang = locale === "zh" ? "zh-CN" : "en";
  }, [locale]);
  return [locale, setLocale];
}
