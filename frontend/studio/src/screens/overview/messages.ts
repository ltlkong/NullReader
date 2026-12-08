import type { Translation } from "@/shared/lib";

const en = {
  title: "Overview",
  about: "Run a request, connect an agent, and see how the system stands.",
  success: "Success · last {{n}}",
  ended: "{{complete}} complete · {{failed}} failed",
  median: "Median time",
  medianNote: "of the tasks that completed",
  scrapers: "Scrapers",
  noneRunning: "none running",
  proxiesHealthy: "Proxies healthy",
  countries_one: "{{count}} country served",
  countries_other: "{{count}} countries served",
  recent: "Recent tasks",
  refresh: "Refresh",
  viewAll: "View all",
  loading: "Loading",
  connect: "Connect an agent",
};

const zh: Translation<typeof en> = {
  title: "概览",
  about: "运行请求、连接智能体，并查看系统状况。",
  success: "成功率 · 最近 {{n}} 个",
  ended: "{{complete}} 完成 · {{failed}} 失败",
  median: "耗时中位数",
  medianNote: "按已完成的任务计",
  scrapers: "抓取器",
  noneRunning: "无运行中",
  proxiesHealthy: "健康代理",
  countries_other: "覆盖 {{count}} 个国家",
  recent: "最近任务",
  refresh: "刷新",
  viewAll: "查看全部",
  loading: "加载中",
  connect: "连接智能体",
};

/** This module's texts, in English and in Chinese. */
export const messages = { en, zh };
