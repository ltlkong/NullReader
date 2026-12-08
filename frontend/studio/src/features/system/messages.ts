import type { Translation } from "@/shared/lib";

const en = {
  scrapers: {
    title: "Scrapers running",
    none: "No scraper is running.",
    running: "running",
    features: "Features",
    actions: "Actions",
    storesPagesAs: "Stores pages as",
    outputs: "Outputs",
    warm: "Warm states held",
  },
  parsers: {
    title: "Parsers running",
    none: "No parser is running.",
  },
  formats: {
    title: "Formats",
    limits: "default {{formats}} · at most {{max}} actions a request",
    noDefault: "none",
    none: "No format can be made now.",
    columns: {
      format: "Format",
      extension: "Extension",
      contentType: "Content type",
      kind: "Kind",
    },
    text: "text",
    binary: "binary",
  },
};

const zh: Translation<typeof en> = {
  scrapers: {
    title: "运行中的抓取器",
    none: "没有运行中的抓取器。",
    running: "运行中",
    features: "功能",
    actions: "动作",
    storesPagesAs: "页面存储为",
    outputs: "输出",
    warm: "保有的预热状态",
  },
  parsers: {
    title: "运行中的解析器",
    none: "没有运行中的解析器。",
  },
  formats: {
    title: "格式",
    limits: "默认 {{formats}} · 每个请求最多 {{max}} 个动作",
    noDefault: "无",
    none: "目前没有可生成的格式。",
    columns: {
      format: "格式",
      extension: "扩展名",
      contentType: "内容类型",
      kind: "类别",
    },
    text: "文本",
    binary: "二进制",
  },
};

/** This module's texts, in English and in Chinese. */
export const messages = { en, zh };
