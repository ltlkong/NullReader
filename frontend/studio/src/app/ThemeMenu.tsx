import { Monitor, Moon, Sun } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Choice } from "@/shared/ui";
import { THEMES, type Theme, useTheme } from "./theme";

const ICONS: Record<Theme, typeof Sun> = {
  light: Sun,
  dark: Moon,
  auto: Monitor,
};

/** The theme the console is shown in, chosen at its top right. */
export function ThemeMenu() {
  const { t } = useTranslation();
  const [theme, setTheme] = useTheme();
  const options = THEMES.map((value) => ({
    value,
    label: t(`theme.${value}`),
    icon: ICONS[value],
  }));
  return (
    <Choice value={theme} onChange={setTheme} options={options} align="end" />
  );
}
