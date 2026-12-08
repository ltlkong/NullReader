import type { Translation } from "@/shared/lib";

const en = {
  sections: {
    overview: "Overview",
    playground: "Playground",
    tasks: "Tasks",
    system: "System",
    proxies: "Proxies",
    seeds: "Seeds",
  },
  apiDocs: "API docs",
  fold: "Fold",
  foldSidebar: "Fold the sidebar",
  openSidebar: "Open the sidebar",
  theme: { light: "Light", dark: "Dark", auto: "Auto" },
  failure: { title: "The studio broke", retry: "Try again" },
};

const zh: Translation<typeof en> = {
  sections: {
    overview: "概览",
    playground: "试验场",
    tasks: "任务",
    system: "系统",
    proxies: "代理",
    seeds: "种子",
  },
  apiDocs: "API 文档",
  fold: "收起",
  foldSidebar: "收起侧栏",
  openSidebar: "展开侧栏",
  theme: { light: "浅色", dark: "深色", auto: "自动" },
  failure: { title: "控制台出错了", retry: "重试" },
};

/** The console's own texts, in English and in Chinese. */
export const messages = { en, zh };
