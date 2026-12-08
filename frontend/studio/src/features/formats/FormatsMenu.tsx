import { FileCode2 } from "lucide-react";
import { useTranslation } from "react-i18next";
import { useCapabilities } from "@/api";
import { Menu } from "@/shared/ui";

/** The formats to produce, listed from what the running system can make now. */
export function FormatsMenu({
  selected,
  onChange,
}: {
  selected: string[];
  onChange: (formats: string[]) => void;
}) {
  const { t } = useTranslation("formats");
  const { data, error, isPending } = useCapabilities();
  const toggle = (format: string) =>
    onChange(
      selected.includes(format)
        ? selected.filter((name) => name !== format)
        : [...selected, format],
    );
  return (
    <Menu icon={FileCode2} label={t("output")} count={selected.length}>
      {isPending ? <p className="text-line">{t("loading")}</p> : null}
      {error ? <p className="text-fail">{error.message}</p> : null}
      <ul className="grid grid-cols-2 gap-1">
        {data?.formats.map(({ format }) => (
          <li key={format}>
            <label className="flex cursor-pointer items-center gap-2 rounded px-2 py-1 hover:bg-paper">
              <input
                type="checkbox"
                checked={selected.includes(format)}
                onChange={() => toggle(format)}
                className="accent-action"
              />
              {format}
            </label>
          </li>
        ))}
      </ul>
    </Menu>
  );
}
