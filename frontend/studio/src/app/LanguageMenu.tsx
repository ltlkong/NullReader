import { Languages } from "lucide-react";
import { Choice } from "@/shared/ui";
import type { Locale } from "./i18n";
import { useLocale } from "./locale";

/** Each language by its own name, as a reader of it looks for it. */
const OPTIONS: readonly {
  value: Locale;
  label: string;
  icon: typeof Languages;
}[] = [
  { value: "en", label: "English", icon: Languages },
  { value: "zh", label: "中文", icon: Languages },
];

/** The language the console is shown in, chosen at its top right. */
export function LanguageMenu() {
  const [locale, setLocale] = useLocale();
  return (
    <Choice value={locale} onChange={setLocale} options={OPTIONS} align="end" />
  );
}
