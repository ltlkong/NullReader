import { useTranslation } from "react-i18next";
import type { Schemas, TaskDetail } from "@/api";
import { dateTime, duration } from "@/shared/lib";
import { type Column, Panel, Pill, Table } from "@/shared/ui";

type Step = Schemas["StepView"];
type Planned = Schemas["PlannedStepView"];

/** Everything known of a task: the request as accepted, the plan, each step that ran and how. */
export function TaskDetailView({ detail }: { detail: TaskDetail }) {
  const { t } = useTranslation("detail");
  const { request, plan } = detail;
  const planColumns: Column<Planned>[] = [
    {
      header: t("plan.step"),
      className: "w-16",
      cell: (step) => step.step_id,
    },
    {
      header: t("plan.scraper"),
      cell: (step) => <span className="font-medium">{step.kind}</span>,
    },
    { header: t("plan.class"), cell: (step) => step.class },
    { header: t("plan.route"), cell: (step) => step.route },
    {
      header: t("plan.exit"),
      cell: (step) =>
        step.proxy
          ? `${step.proxy.seed}${step.proxy.market ? ` · ${step.proxy.market}` : ""}`
          : "—",
    },
    {
      header: t("plan.timeGiven"),
      className: "text-right",
      cell: (step) => duration(step.timeout_ms),
    },
  ];
  return (
    <div className="grid grid-cols-[minmax(0,1fr)] gap-6">
      <Panel title={t("request.title")}>
        <Facts
          facts={[
            [t("request.formats"), request.formats.join(", ") || "—"],
            [t("request.country"), request.country],
            [t("request.actions"), String(request.actions?.length ?? 0)],
            [t("request.accepted"), dateTime(detail.created_at_ms)],
            [
              t("request.finished"),
              detail.finished_at_ms != null
                ? dateTime(detail.finished_at_ms)
                : "—",
            ],
            [
              t("request.total"),
              detail.total_ms != null ? duration(detail.total_ms) : "—",
            ],
            [
              t("request.readFrom"),
              detail.source === "live"
                ? t("request.live")
                : t("request.stored"),
            ],
          ]}
        />
      </Panel>
      {plan ? (
        <Panel
          title={t("plan.title")}
          actions={
            <span className="font-mono text-note text-line">{plan.origin}</span>
          }
        >
          <Table
            rows={plan.steps}
            columns={planColumns}
            rowKey={(step) => String(step.step_id)}
            empty={t("plan.empty")}
          />
          {plan.notes?.length ? (
            <ul className="grid gap-1 border-t border-line/20 px-6 py-3 text-ui text-line">
              {plan.notes.map((note) => (
                <li key={note}>{note}</li>
              ))}
            </ul>
          ) : null}
        </Panel>
      ) : null}
      {detail.steps.map((step) => (
        <StepPanel key={step.step_id} step={step} />
      ))}
      {detail.given_up.length > 0 ? (
        <Panel title={t("givenUp")}>
          <ul className="grid gap-2 px-6 py-4 text-ui">
            {detail.given_up.map((step) => (
              <li key={step.step_id}>
                {step.kind
                  ? t("stepKind", { id: step.step_id, kind: step.kind })
                  : t("step", { id: step.step_id })}
                : <span className="text-fail">{step.failure.message}</span>
              </li>
            ))}
          </ul>
        </Panel>
      ) : null}
      {detail.in_progress.length > 0 ? (
        <Panel title={t("inProgress")}>
          <ul className="grid gap-2 px-6 py-4 text-ui">
            {detail.in_progress.map((step) => (
              <li key={step.step_id}>
                {t("stepKind", { id: step.step_id, kind: step.kind })}:{" "}
                {step.state}
              </li>
            ))}
          </ul>
        </Panel>
      ) : null}
    </div>
  );
}

const OUTCOME_TONE = {
  succeeded: "ok",
  failed: "fail",
  canceled: "quiet",
} as const;

/** The phases of a step, in the order they come, each where the scraper measured it. */
const PHASES = [
  "pool_wait_ms",
  "ttfb_ms",
  "commit_ms",
  "dom_content_loaded_ms",
  "fetch_ms",
  "render_ms",
  "ready_ms",
  "hold_ms",
  "store_ms",
  "total_ms",
] as const satisfies readonly (keyof Schemas["TimingsView"])[];

function StepPanel({ step }: { step: Step }) {
  const { t } = useTranslation("detail");
  const tone =
    OUTCOME_TONE[step.outcome as keyof typeof OUTCOME_TONE] ?? "quiet";
  const total = step.timings.total_ms || 1;
  return (
    <Panel
      title={
        <span className="flex items-center gap-3">
          {t("stepTitle", { id: step.step_id, kind: step.kind })}
          <Pill tone={tone}>{step.outcome}</Pill>
          {step.http_status ? (
            <span className="font-mono text-ui text-line">
              HTTP {step.http_status}
            </span>
          ) : null}
        </span>
      }
      actions={
        step.verdict ? (
          <span className="text-ui text-line">
            {step.verdict.rule
              ? t("judgedBy", {
                  page: step.verdict.page,
                  rule: step.verdict.rule,
                })
              : t("judged", { page: step.verdict.page })}
          </span>
        ) : null
      }
    >
      <div className="grid grid-cols-[minmax(0,1fr)] gap-4 px-6 py-4">
        <p className="truncate font-mono text-note">{step.url}</p>
        {step.failure ? (
          <p className="rounded-lg bg-fail/10 px-3 py-2 text-ui text-fail">
            {step.failure.message}
          </p>
        ) : null}
        <div className="grid gap-1.5">
          {PHASES.map((key) => {
            const ms = step.timings[key];
            if (typeof ms !== "number") return null;
            return (
              <div
                key={key}
                className="grid grid-cols-[10rem_1fr_5rem] items-center gap-3 text-ui"
              >
                <span className="text-line">{t(`phases.${key}`)}</span>
                <div className="h-1.5 overflow-hidden rounded-full bg-paper">
                  <div
                    className="h-full origin-left rounded-full bg-action animate-in slide-in-from-left motion-reduce:animate-none"
                    style={{ width: `${Math.min(100, (ms / total) * 100)}%` }}
                  />
                </div>
                <span className="text-right font-mono text-note">
                  {duration(ms)}
                </span>
              </div>
            );
          })}
        </div>
        <Facts
          facts={[
            [t("facts.route"), step.route],
            [
              t("facts.exit"),
              step.proxy
                ? `${step.proxy.seed}${step.proxy.exit_ip ? ` · ${step.proxy.exit_ip}` : ""}`
                : "—",
            ],
            [
              t("facts.read"),
              t("facts.bytes", { bytes: step.bytes.toLocaleString() }),
            ],
            [
              t("facts.requests"),
              step.requests
                ? t("facts.requestCounts", {
                    sent: step.requests.sent,
                    blocked: step.requests.blocked,
                    fromStore: step.requests.from_store ?? 0,
                  })
                : "—",
            ],
            [t("facts.identity"), step.identity ?? "—"],
            [t("facts.instance"), step.instance ?? "—"],
          ]}
        />
        {step.notes?.length ? (
          <ul className="grid gap-1 text-ui text-line">
            {step.notes.map((note) => (
              <li key={note}>{note}</li>
            ))}
          </ul>
        ) : null}
        {step.parsers.length > 0 ? (
          <ul className="grid gap-1 text-ui">
            {step.parsers.map((parse) => (
              <li key={`${parse.parser}-${parse.formats.join()}`}>
                <span className="font-medium">{parse.parser}</span>{" "}
                {parse.formats.length > 0
                  ? t("parser.made", {
                      formats: parse.formats.join(", "),
                      time: duration(parse.duration_ms),
                    })
                  : t("parser.madeNothing", {
                      time: duration(parse.duration_ms),
                    })}
                {parse.failure ? (
                  <span className="text-fail">: {parse.failure.message}</span>
                ) : null}
              </li>
            ))}
          </ul>
        ) : null}
      </div>
    </Panel>
  );
}

function Facts({ facts }: { facts: [string, string][] }) {
  return (
    <dl className="grid grid-cols-[repeat(auto-fill,minmax(12rem,1fr))] gap-x-6 gap-y-3 px-6 py-4 text-ui">
      {facts.map(([label, value]) => (
        <div key={label} className="grid gap-0.5">
          <dt className="text-line">{label}</dt>
          <dd className="truncate font-medium" title={value}>
            {value}
          </dd>
        </div>
      ))}
    </dl>
  );
}
