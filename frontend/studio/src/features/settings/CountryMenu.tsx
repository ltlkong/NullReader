import { Globe } from "lucide-react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { useServedCountries } from "@/api";
import { Menu, SearchList } from "@/shared/ui";
import { nameOf } from "./countries";

const AUTO = "";

/**
 * The country the task runs in, by its code: Auto (none sent: the planner chooses), or one a healthy
 * proxy exits in now.
 */
export function CountryMenu({
  value,
  onChange,
}: {
  value: string;
  onChange: (code: string) => void;
}) {
  const { t, i18n } = useTranslation("settings");
  const [open, setOpen] = useState(false);
  const served = useServedCountries();
  const items = [
    { value: AUTO, label: t("auto"), hint: t("autoHint") },
    ...(served.data ?? []).map((code) => ({
      value: code,
      label: code,
      hint: nameOf(code, i18n.resolvedLanguage) ?? "",
    })),
  ];
  const empty = served.isPending
    ? t("loading")
    : served.error
      ? served.error.message
      : t("none");
  return (
    <Menu
      icon={Globe}
      label={value || t("auto")}
      open={open}
      onOpenChange={setOpen}
    >
      <SearchList
        items={items}
        value={value}
        placeholder={t("search")}
        empty={empty}
        onPick={(code) => {
          onChange(code);
          setOpen(false);
        }}
      />
    </Menu>
  );
}
