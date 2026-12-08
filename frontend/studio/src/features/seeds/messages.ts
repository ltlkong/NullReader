import type { Translation } from "@/shared/lib";

const en = {
  noFile: "This set has no file.",
  discard: "Discard",
  saving: "Saving",
  save: "Save",
  saveChanged: "Save {{n}}",
};

const zh: Translation<typeof en> = {
  noFile: "这个种子集没有文件。",
  discard: "放弃更改",
  saving: "保存中",
  save: "保存",
  saveChanged: "保存 {{n}}",
};

/** This module's texts, in English and in Chinese. */
export const messages = { en, zh };
