import type { Translation } from "@/shared/lib";

const en = {
  title: "System",
  about:
    "The scrapers and parsers running now, as each declared itself, and the formats a request can ask for.",
  refresh: "Refresh",
  loading: "Loading",
};

const zh: Translation<typeof en> = {
  title: "系统",
  about: "当前运行的抓取器和解析器及各自声明的能力，以及请求可以要求的格式。",
  refresh: "刷新",
  loading: "加载中",
};

/** This module's texts, in English and in Chinese. */
export const messages = { en, zh };
