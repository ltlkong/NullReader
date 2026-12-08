import type { Translation } from "@/shared/lib";

const en = {
  title: "Tasks",
  about:
    "Every task, newest first: a crawl's, a map's, a search's and a batch's pages among them.",
  refresh: "Refresh",
  loading: "Loading",
  loadMore: "Load more",
};

const zh: Translation<typeof en> = {
  title: "任务",
  about:
    "所有任务，最新的在前，包括爬取、站点映射、搜索和批量任务中的各个页面。",
  refresh: "刷新",
  loading: "加载中",
  loadMore: "加载更多",
};

/** This module's texts, in English and in Chinese. */
export const messages = { en, zh };
