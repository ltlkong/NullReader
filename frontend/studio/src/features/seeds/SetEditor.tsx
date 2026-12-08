import { useState } from "react";
import { useTranslation } from "react-i18next";
import type { SeedSet } from "@/api";
import { Button, Editor, TabBar } from "@/shared/ui";

/** A seed set's files, each to edit; Save replaces the set whole with them. */
export function SetEditor({
  set,
  saving,
  onSave,
}: {
  set: SeedSet;
  saving: boolean;
  onSave: (files: Record<string, string>) => void;
}) {
  const { t } = useTranslation("seeds");
  const names = Object.keys(set.files);
  const [files, setFiles] = useState<Record<string, string>>(set.files);
  const [chosen, setChosen] = useState(names[0] ?? "");
  const changed = names.filter((name) => files[name] !== set.files[name]);

  if (names.length === 0)
    return <p className="px-6 py-10 text-center text-line">{t("noFile")}</p>;
  return (
    <div className="grid grid-cols-[minmax(0,1fr)]">
      <div className="flex items-center gap-3 border-b border-line/20 px-6">
        {/* Many files scroll sideways; the save buttons stay in view. */}
        <div className="min-w-0 flex-1 overflow-x-auto">
          <TabBar
            value={chosen}
            onChange={setChosen}
            tabs={names.map((name) => ({
              value: name,
              label: changed.includes(name) ? `${name} •` : name,
            }))}
          />
        </div>
        <div className="flex shrink-0 items-center gap-2">
          {changed.length > 0 ? (
            <Button
              onClick={() => setFiles(set.files)}
              className="bg-transparent text-band hover:bg-paper"
            >
              {t("discard")}
            </Button>
          ) : null}
          <Button
            onClick={() => onSave(files)}
            disabled={saving || changed.length === 0}
          >
            {saving
              ? t("saving")
              : changed.length
                ? t("saveChanged", { n: changed.length })
                : t("save")}
          </Button>
        </div>
      </div>
      <div className="p-4">
        <Editor
          key={chosen}
          value={files[chosen] ?? ""}
          onChange={(text) =>
            setFiles((current) => ({ ...current, [chosen]: text }))
          }
          language={chosen.endsWith(".json") ? "json" : "yaml"}
        />
      </div>
    </div>
  );
}
