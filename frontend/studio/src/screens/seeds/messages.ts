import type { Translation } from "@/shared/lib";

const en = {
  title: "Seeds",
  about:
    "The data the services work by, a kind at a time, its sets in the order they are merged. A set saved here replaces the stored one; the services check it as they take it.",
  loading: "Loading",
  noSet: "This kind has no set.",
  set: "Set {{name}}",
  replaced: "{{kind}}/{{set}} replaced (version {{version}})",
  notSaved: "Not saved: {{reason}}",
};

const zh: Translation<typeof en> = {
  title: "种子",
  about:
    "各服务依据的数据，按类别查看，种子集按合并的顺序排列。在此保存的种子集会替换已存储的；各服务载入时会校验它。",
  loading: "加载中",
  noSet: "该类别没有种子集。",
  set: "种子集 {{name}}",
  replaced: "已替换 {{kind}}/{{set}}（版本 {{version}}）",
  notSaved: "未保存：{{reason}}",
};

/** This module's texts, in English and in Chinese. */
export const messages = { en, zh };
