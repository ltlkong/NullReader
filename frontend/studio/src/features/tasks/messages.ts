import type { Translation } from "@/shared/lib";

const en = {
  noTaskRecent: "No task yet: run one above.",
  noTask: "No task yet: run one in the Playground.",
  uploadedFile: "an uploaded file",
  pageOf: "a page of {{parent}}…",
  columns: {
    status: "Status",
    type: "Type",
    address: "Address",
    accepted: "Accepted",
    time: "Time",
  },
};

const zh: Translation<typeof en> = {
  noTaskRecent: "还没有任务：在上方运行一个。",
  noTask: "还没有任务：去试验场运行一个。",
  uploadedFile: "上传的文件",
  pageOf: "{{parent}}… 的页面",
  columns: {
    status: "状态",
    type: "类型",
    address: "地址",
    accepted: "接收时间",
    time: "耗时",
  },
};

/** This module's texts, in English and in Chinese. */
export const messages = { en, zh };
