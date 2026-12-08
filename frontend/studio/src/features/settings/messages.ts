import type { Translation } from "@/shared/lib";

const en = {
  auto: "Auto",
  autoHint: "the planner chooses",
  loading: "Loading the proxies' countries",
  none: "No proxy exits in such a country",
  search: "Search a code or a country",
};

const zh: Translation<typeof en> = {
  auto: "自动",
  autoHint: "由规划器选择",
  loading: "正在加载代理的国家",
  none: "没有代理从该国家出口",
  search: "搜索国家代码或名称",
};

/** This module's texts, in English and in Chinese. */
export const messages = { en, zh };
