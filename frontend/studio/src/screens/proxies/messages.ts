import type { Translation } from "@/shared/lib";

const en = {
  title: "Proxies",
  about:
    "The proxy seeds routes go out through, with what their health checks last measured and the marks sites left on them.",
  refresh: "Refresh",
  close: "Close",
  addSeed: "Add seed",
  newSeed: "New seed",
  added: "{{id}} added",
  notAdded: "{{id}} not added: {{reason}}",
  deleted: "{{id}} deleted",
  notDeleted: "{{id}} not deleted: {{reason}}",
  loading: "Loading",
  loadMore: "Load more",
};

const zh: Translation<typeof en> = {
  title: "代理",
  about: "路由经由的代理种子，以及最近一次健康检查测得的结果和站点留下的标记。",
  refresh: "刷新",
  close: "关闭",
  addSeed: "添加种子",
  newSeed: "新种子",
  added: "已添加 {{id}}",
  notAdded: "{{id}} 未添加：{{reason}}",
  deleted: "已删除 {{id}}",
  notDeleted: "{{id}} 未删除：{{reason}}",
  loading: "加载中",
  loadMore: "加载更多",
};

/** This module's texts, in English and in Chinese. */
export const messages = { en, zh };
