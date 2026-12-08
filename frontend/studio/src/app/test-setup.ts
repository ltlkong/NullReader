import "@testing-library/jest-dom/vitest";
import i18next from "i18next";
import "./i18n";

// Tests read the console in English, whatever the machine's language.
i18next.changeLanguage("en");
