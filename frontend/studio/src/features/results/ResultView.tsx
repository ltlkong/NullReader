import { ArrowLeft, ArrowUpRight } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import type { Task } from "@/api";
import { cn } from "@/shared/lib";
import { Choice, Favicon, fade, IconButton, TabBar } from "@/shared/ui";
import { ArtifactPane } from "./ArtifactPane";
import { ResultToolbar } from "./ResultToolbar";
import { TaskPane } from "./TaskPane";
import { titleOf } from "./views";

const RESPONSE = "response";

/** One page of a result: a crawl's page, or a batch's address with its own task. */
type Page = {
  task_id: string;
  url: string;
  replied_url?: string | null;
  artifacts: Task["artifacts"];
  error?: Task["error"];
};

/**
 * A result's pages: a crawl's, or a batch's (its `results`, in the order of the addresses it
 * named, each named by its address); none for a task of one page.
 */
export function pagesOf(task: Task, addresses: readonly string[]): Page[] {
  if (task.pages) return task.pages;
  return (task.results ?? []).map((result, at) => ({
    task_id: result.task_id,
    url: addresses[at] ?? result.task_id,
    artifacts: result.artifacts,
    error: result.error,
  }));
}

/**
 * A finished request: its address, then a tab for the task's answer and one per artifact; a crawl's
 * or a batch's pages picked one at a time. `addresses`: those the request named (a batch's, in
 * order; else its one). It fills the height of the flex column it is put in, and its content
 * scrolls inside its card.
 */
export function ResultView({
  task,
  addresses,
  onBack,
}: {
  task: Task;
  addresses: readonly string[];
  onBack: () => void;
}) {
  const { t } = useTranslation("results");
  const pages = pagesOf(task, addresses);
  const [pageId, setPageId] = useState(pages[0]?.task_id ?? "");
  const page = pages.find((each) => each.task_id === pageId);
  const artifacts = page ? page.artifacts : task.artifacts;
  const [chosen, setChosen] = useState(artifacts[0]?.format ?? RESPONSE);
  // A page of a crawl may lack the format chosen on another: its first tab is shown then.
  const artifact = artifacts.find((each) => each.format === chosen);
  const tab =
    artifact || chosen === RESPONSE
      ? chosen
      : (artifacts[0]?.format ?? RESPONSE);
  const shownArtifact = artifacts.find((each) => each.format === tab);
  const [full, setFull] = useState(false);
  const shown = page ? (page.replied_url ?? page.url) : (addresses[0] ?? "");

  return (
    <motion.section
      initial={{ opacity: 0, y: 12 }}
      animate={{ opacity: 1, y: 0 }}
      exit={{ opacity: 0, y: 12 }}
      transition={fade}
      className="flex min-h-0 min-w-0 flex-1 flex-col gap-4"
    >
      <header className="flex shrink-0 items-center gap-4">
        <IconButton
          icon={ArrowLeft}
          label={t("view.back")}
          showLabel={false}
          onClick={onBack}
        />
        {/* The page shown: its address (a parse's, its file's name), or with pages the list to pick one from; ↗ opens it. */}
        <h2 className="flex min-w-0 flex-1 items-center gap-3">
          <Favicon address={shown} className="size-7" />
          {pages.length > 0 ? (
            <div className="min-w-0">
              <Choice
                value={pageId}
                onChange={setPageId}
                options={pages.map((each, at) => ({
                  value: each.task_id,
                  label: `${at + 1}/${pages.length} ${each.url}${each.error ? ` · ${t("view.pageFailed")}` : ""}`,
                }))}
              />
            </div>
          ) : (
            <span className="truncate font-mono text-ui">{shown}</span>
          )}
          {/* A parse's file is named by its name, which is no page to open. */}
          {/^https?:\/\//i.test(shown) ? (
            <a
              href={shown}
              target="_blank"
              rel="noreferrer"
              aria-label={t("view.openPage")}
              className="shrink-0 text-line transition-colors hover:text-brand"
            >
              <ArrowUpRight className="size-3.5" />
            </a>
          ) : null}
        </h2>
      </header>
      {page?.error ? (
        // A batch's page that failed: its own failure, its task having made nothing to show.
        <p className="shrink-0 rounded-lg bg-fail/10 px-4 py-3 text-fail">
          {page.error.message}{" "}
          <span className="font-mono text-ui">({page.error.reason})</span>
        </p>
      ) : null}
      <motion.div
        layout
        transition={fade}
        className={cn(
          "flex min-h-0 min-w-0 flex-1 flex-col rounded-xl border border-line/30 bg-surface",
          full && "fixed inset-4 z-20 shadow-2xl",
        )}
      >
        <div className="flex shrink-0 flex-wrap items-center gap-3 border-b border-line/20 px-6">
          <TabBar
            value={tab}
            onChange={setChosen}
            tabs={[
              { value: RESPONSE, label: t("view.response") },
              ...artifacts.map((each) => ({
                value: each.format,
                label: titleOf(each.format),
              })),
            ]}
          />
          <ResultToolbar
            task={task}
            artifact={shownArtifact}
            full={full}
            onFull={() => setFull(!full)}
          />
        </div>
        <AnimatePresence mode="wait" initial={false}>
          <motion.div
            key={shownArtifact?.storage_key ?? RESPONSE}
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            transition={fade}
            // The content scrolls in the card, never the screen around it.
            className="min-h-0 flex-1 overflow-auto p-6"
          >
            {shownArtifact ? (
              <ArtifactPane artifact={shownArtifact} address={shown} />
            ) : (
              <TaskPane task={task} />
            )}
          </motion.div>
        </AnimatePresence>
      </motion.div>
    </motion.section>
  );
}
