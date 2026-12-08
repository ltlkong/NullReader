import type { Translation } from "@/shared/lib";

const en = {
  loading: "Loading",
  uploadedFile: "an uploaded file",
};

const zh: Translation<typeof en> = {
  loading: "加载中",
  uploadedFile: "上传的文件",
};

/** The task screen's texts, in English and in Chinese. */
export const messages = { en, zh };
