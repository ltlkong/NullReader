import { useState } from "react";
import { useTranslation } from "react-i18next";
import type { ProxySeed } from "@/api";
import { Button, Field, SelectField } from "@/shared/ui";

const KINDS = ["rotating", "isp", "local"] as const;

/** A new proxy seed. Every field is checked by the gateway, which says what is wrong. */
export function AddProxy({
  onAdd,
  adding,
}: {
  onAdd: (seed: ProxySeed) => void;
  adding: boolean;
}) {
  const { t } = useTranslation("proxies");
  const [id, setId] = useState("");
  const [kind, setKind] = useState<(typeof KINDS)[number]>("rotating");
  const [url, setUrl] = useState("");
  const [market, setMarket] = useState("");
  const [group, setGroup] = useState("");
  const [stickyMinutes, setStickyMinutes] = useState("");

  return (
    <form
      className="grid gap-4 px-6 py-5"
      onSubmit={(event) => {
        event.preventDefault();
        onAdd({
          id,
          kind,
          ...(kind === "local" ? {} : { url }),
          ...(market ? { market: market.toUpperCase() } : {}),
          ...(group ? { group } : {}),
          ...(kind === "rotating" && stickyMinutes
            ? { sticky_ms: Number(stickyMinutes) * 60_000 }
            : {}),
        });
      }}
    >
      <div className="grid grid-cols-[repeat(auto-fill,minmax(14rem,1fr))] gap-4">
        <Field
          label={t("add.id")}
          value={id}
          onChange={(event) => setId(event.target.value)}
          placeholder="de-residential"
          required
        />
        <SelectField
          label={t("add.kind")}
          options={KINDS}
          value={kind}
          onChange={(event) =>
            setKind(event.target.value as (typeof KINDS)[number])
          }
        />
        {kind === "local" ? null : (
          <Field
            label={t("add.url")}
            value={url}
            onChange={(event) => setUrl(event.target.value)}
            placeholder="http://user:pass@host:port"
            required
          />
        )}
        <Field
          label={t("add.market")}
          value={market}
          onChange={(event) => setMarket(event.target.value)}
          placeholder="DE"
          maxLength={2}
          hint={t("add.marketHint")}
        />
        <Field
          label={t("add.group")}
          value={group}
          onChange={(event) => setGroup(event.target.value)}
          placeholder="provider-a"
          hint={t("add.groupHint")}
        />
        {kind === "rotating" ? (
          <Field
            label={t("add.sticky")}
            value={stickyMinutes}
            onChange={(event) =>
              setStickyMinutes(event.target.value.replace(/\D/g, ""))
            }
            inputMode="numeric"
            hint={t("add.stickyHint")}
          />
        ) : null}
      </div>
      <Button type="submit" disabled={adding} className="justify-self-start">
        {adding ? t("add.adding") : t("add.submit")}
      </Button>
    </form>
  );
}
