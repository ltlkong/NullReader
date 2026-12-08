import type { Translation } from "@/shared/lib";

const en = {
  loading: "Loading",
  loadingEditor: "Loading the editor",
  cancel: "Cancel",
};

const zh: Translation<typeof en> = {
  loading: "加载中",
  loadingEditor: "正在加载编辑器",
  cancel: "取消",
};

/** The common components' texts, in English and in Chinese. */
export const messages = { en, zh };
