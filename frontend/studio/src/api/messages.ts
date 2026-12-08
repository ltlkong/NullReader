import type { Translation } from "@/shared/lib";

const en = {
  status: {
    success: "Complete",
    failed: "Failed",
    running: "Running",
    todo: "Waiting",
  },
};

const zh: Translation<typeof en> = {
  status: {
    success: "完成",
    failed: "失败",
    running: "运行中",
    todo: "等待中",
  },
};

/** The API's own words as the studio shows them, in English and in Chinese. */
export const messages = { en, zh };
