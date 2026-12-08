import type { Translation } from "@/shared/lib";

const en = {
  runInTerminal: "Run in a terminal",
  copy: "Copy",
  copied: "{{what}} copied",
  notCopied: "{{what}} not copied: {{reason}}",
};

const zh: Translation<typeof en> = {
  runInTerminal: "在终端中运行",
  copy: "复制",
  copied: "已复制 {{what}}",
  notCopied: "{{what}} 未复制：{{reason}}",
};

/** This module's texts, in English and in Chinese. */
export const messages = { en, zh };
