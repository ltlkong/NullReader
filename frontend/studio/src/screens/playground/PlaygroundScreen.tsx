import { AnimatePresence, motion } from "motion/react";
import { useEffect, useRef, useState } from "react";
import { useLocation, useNavigate, useSearchParams } from "react-router";
import { type Run, useRun } from "@/api";
import {
  type Draft,
  type Mode,
  modeOf,
  NO_OPTIONS,
  OptionsMenu,
  toRun,
  UrlBar,
} from "@/features/composer";
import { FormatsMenu } from "@/features/formats";
import { ResultView } from "@/features/results";
import { CountryMenu } from "@/features/settings";
import { fade } from "@/shared/ui";

const START: Omit<Draft, "mode"> = {
  field: "",
  file: null,
  country: "",
  options: NO_OPTIONS,
  formats: ["markdown"],
};

/**
 * What a request named: a batch's addresses in order, a search's query, a parse's file by its name,
 * else its address.
 */
function askedOf(run: Run): string[] {
  switch (run.mode) {
    case "search":
      return [run.body.query];
    case "batch":
      return run.body.urls;
    case "parse":
      return [run.body.file.name];
    default:
      return [run.body.url];
  }
}

export function PlaygroundScreen() {
  // The mode is in the URL (`?mode=crawl`), so a link can open the Playground on it.
  const [params, setParams] = useSearchParams();
  const mode = modeOf(params.get("mode")) ?? "scrape";
  const setMode = (next: Mode) => setParams({ mode: next }, { replace: true });
  // A request typed elsewhere (the Overview) arrives in the navigation's state and runs once.
  const location = useLocation();
  const navigate = useNavigate();
  const arrived = location.state as { field: string; file: File | null } | null;
  const [rest, setRest] = useState<Omit<Draft, "mode">>({
    ...START,
    ...arrived,
  });
  const draft: Draft = { ...rest, mode };
  const set = (change: Partial<Omit<Draft, "mode">>) =>
    setRest((current) => ({ ...current, ...change }));
  const run = useRun();
  const ran = useRef(false);
  useEffect(() => {
    if (!arrived || ran.current) return;
    ran.current = true;
    run.mutate(toRun({ ...START, ...arrived, mode }));
    // Taken out of the history's state, so a reload does not run it again.
    navigate({ search: location.search }, { replace: true, state: null });
  }, [arrived, mode, run, navigate, location.search]);
  const asked = run.variables && askedOf(run.variables);

  return (
    // The screen never scrolls: a result fills what the composer leaves and scrolls inside itself.
    <div className="mx-auto flex h-full max-w-6xl flex-col gap-8 px-6 pt-16 pb-6">
      <div className="mx-auto flex w-full max-w-3xl shrink-0 flex-col gap-3">
        <UrlBar
          mode={draft.mode}
          onModeChange={setMode}
          value={draft.field}
          onChange={(field) => set({ field })}
          file={draft.file}
          onFileChange={(file) => set({ file })}
          onRun={() => run.mutate(toRun(draft))}
          running={run.isPending}
        />
        <div className="flex items-center gap-4">
          {/* A file has no address, so it is fetched from no country. */}
          {draft.mode === "parse" ? null : (
            <CountryMenu
              value={draft.country}
              onChange={(country) => set({ country })}
            />
          )}
          <OptionsMenu
            mode={draft.mode}
            options={draft.options}
            onChange={(change) =>
              set({ options: { ...draft.options, ...change } })
            }
          />
          {draft.mode === "scrape" ||
          draft.mode === "crawl" ||
          draft.mode === "batch" ||
          draft.mode === "parse" ? (
            <FormatsMenu
              selected={draft.formats}
              onChange={(formats) => set({ formats })}
            />
          ) : null}
        </div>
        <AnimatePresence>
          {run.error ? (
            <motion.p
              initial={{ opacity: 0, height: 0 }}
              animate={{ opacity: 1, height: "auto" }}
              exit={{ opacity: 0, height: 0 }}
              transition={fade}
              className="overflow-hidden rounded-lg bg-fail/10 px-4 py-3 text-fail"
            >
              {run.error.message}{" "}
              <span className="font-mono text-ui">({run.error.code})</span>
            </motion.p>
          ) : null}
        </AnimatePresence>
      </div>
      <AnimatePresence mode="wait">
        {run.data && asked?.length ? (
          <ResultView
            key={run.data.task_id}
            task={run.data}
            addresses={asked}
            onBack={() => run.reset()}
          />
        ) : null}
      </AnimatePresence>
    </div>
  );
}
