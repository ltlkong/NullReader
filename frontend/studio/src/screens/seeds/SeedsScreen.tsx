import { useState } from "react";
import { useTranslation } from "react-i18next";
import { useNavigate, useParams } from "react-router";
import { toast } from "sonner";
import {
  SEED_KINDS,
  type SeedKind,
  useReplaceSeedSet,
  useSeedSets,
} from "@/api";
import { SetEditor } from "@/features/seeds";
import { Choice, PageHeader, Panel, TabBar } from "@/shared/ui";

export function SeedsScreen() {
  const { t } = useTranslation("seedsScreen");
  const params = useParams();
  const kind = (SEED_KINDS as readonly string[]).includes(params.kind ?? "")
    ? (params.kind as SeedKind)
    : "judge";
  const navigate = useNavigate();
  const sets = useSeedSets(kind);
  const replace = useReplaceSeedSet(kind);
  const [chosen, setChosen] = useState<string>();
  const set = sets.data?.find((each) => each.name === chosen) ?? sets.data?.[0];

  return (
    <div className="mx-auto grid max-w-6xl grid-cols-[minmax(0,1fr)] gap-6 p-8">
      <PageHeader title={t("title")} about={t("about")} />
      <div className="border-b border-line/20">
        <TabBar
          value={kind}
          onChange={(next) => {
            setChosen(undefined);
            navigate(`/seeds/${next}`);
          }}
          tabs={SEED_KINDS.map((each) => ({ value: each, label: each }))}
        />
      </div>
      {sets.isPending ? (
        <p className="animate-pulse text-line">{t("loading")}</p>
      ) : null}
      {sets.error ? (
        <p className="rounded-lg bg-fail/10 px-4 py-3 text-fail">
          {sets.error.message}
        </p>
      ) : null}
      {sets.data && sets.data.length === 0 ? (
        <p className="text-line">{t("noSet")}</p>
      ) : null}
      {set ? (
        <Panel
          title={
            sets.data && sets.data.length > 1 ? (
              <Choice
                value={set.name}
                onChange={setChosen}
                options={sets.data.map((each) => ({
                  value: each.name,
                  label: t("set", { name: each.name }),
                }))}
              />
            ) : (
              t("set", { name: set.name })
            )
          }
        >
          <SetEditor
            key={`${kind}/${set.name}`}
            set={set}
            saving={replace.isPending}
            onSave={(files) =>
              replace.mutate(
                { set: set.name, files },
                {
                  onSuccess: (applied) =>
                    toast.success(
                      t("replaced", {
                        kind: applied.kind,
                        set: applied.set,
                        version: applied.version,
                      }),
                    ),
                  onError: (error) =>
                    toast.error(t("notSaved", { reason: error.message })),
                },
              )
            }
          />
        </Panel>
      ) : null}
    </div>
  );
}
