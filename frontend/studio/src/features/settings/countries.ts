import countries from "i18n-iso-countries";
import en from "i18n-iso-countries/langs/en.json";
import zh from "i18n-iso-countries/langs/zh.json";

countries.registerLocale(en);
countries.registerLocale(zh);

/**
 * A country's name from its ISO 3166-1 alpha-2 code, when the code is one, in the language given
 * (English when none is, or when the language is not one the console is shown in).
 */
export function nameOf(code: string, language = "en"): string | undefined {
  return countries.getName(code, language === "zh" ? "zh" : "en", {
    select: "official",
  });
}
