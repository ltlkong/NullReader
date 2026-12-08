import type { Translation } from "@/shared/lib";

const en = {
  output: "Output",
  loading: "Loading formats",
};

const zh: Translation<typeof en> = {
  output: "输出",
  loading: "正在加载格式",
};

/** This module's texts, in English and in Chinese. */
export const messages = { en, zh };
