import i18next from "i18next";
import { initReactI18next } from "react-i18next";
import { messages as api } from "@/api";
import { messages as agents } from "@/features/agents";
import { messages as composer } from "@/features/composer";
import { messages as detail } from "@/features/detail";
import { messages as formats } from "@/features/formats";
import { messages as proxies } from "@/features/proxies";
import { messages as results } from "@/features/results";
import { messages as seeds } from "@/features/seeds";
import { messages as settings } from "@/features/settings";
import { messages as system } from "@/features/system";
import { messages as tasks } from "@/features/tasks";
import { messages as overviewScreen } from "@/screens/overview";
import { messages as proxiesScreen } from "@/screens/proxies";
import { messages as seedsScreen } from "@/screens/seeds";
import { messages as systemScreen } from "@/screens/system";
import { messages as taskScreen } from "@/screens/task";
import { messages as tasksScreen } from "@/screens/tasks";
import { messages as ui } from "@/shared/ui";
import { messages as app } from "./messages";

/**
 * Every module's texts, a namespace each: a component asks for its own module's
 * (`useTranslation("composer")`); the console's own are the default.
 */
const NAMESPACES = {
  app,
  ui,
  api,
  agents,
  composer,
  detail,
  formats,
  proxies,
  results,
  seeds,
  settings,
  system,
  tasks,
  overviewScreen,
  proxiesScreen,
  seedsScreen,
  systemScreen,
  taskScreen,
  tasksScreen,
};

/** The languages the console is shown in. */
export const LOCALES = ["en", "zh"] as const;
export type Locale = (typeof LOCALES)[number];

/** Where the language chosen is kept in the browser (as usehooks-ts keeps a value: JSON). */
export const LOCALE_KEY = "nullreader.language";

type Namespaces = typeof NAMESPACES;
type Texts = { [N in keyof Namespaces]: Namespaces[N]["en"] };

declare module "i18next" {
  interface CustomTypeOptions {
    defaultNS: "app";
    resources: Texts;
  }
}

/** Each namespace's texts in a language. */
function textsIn(locale: Locale) {
  return Object.fromEntries(
    Object.entries(NAMESPACES).map(([name, texts]) => [name, texts[locale]]),
  );
}

/** The language chosen before, else the browser's own when it is Chinese, else English. */
export function firstLocale(): Locale {
  try {
    const kept = JSON.parse(localStorage.getItem(LOCALE_KEY) ?? "null");
    if (LOCALES.includes(kept)) return kept;
  } catch {}
  return navigator.language.toLowerCase().startsWith("zh") ? "zh" : "en";
}

i18next.use(initReactI18next).init({
  lng: firstLocale(),
  fallbackLng: "en",
  resources: Object.fromEntries(
    LOCALES.map((locale) => [locale, textsIn(locale)]),
  ),
  ns: Object.keys(NAMESPACES),
  defaultNS: "app",
  interpolation: { escapeValue: false },
  initAsync: false,
});
