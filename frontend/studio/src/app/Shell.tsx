import {
  BookOpen,
  LayoutDashboard,
  ListChecks,
  PanelLeftClose,
  PanelLeftOpen,
  Play,
  Server,
  Shield,
  Sprout,
} from "lucide-react";
import { motion } from "motion/react";
import { useTranslation } from "react-i18next";
import { NavLink, Outlet } from "react-router";
import { useLocalStorage } from "usehooks-ts";
import { cn } from "@/shared/lib";
import { DotWaves, spring } from "@/shared/ui";
import { LanguageMenu } from "./LanguageMenu";
import { ThemeMenu } from "./ThemeMenu";

const SECTIONS = [
  { to: "/overview", name: "overview", icon: LayoutDashboard },
  { to: "/playground", name: "playground", icon: Play },
  { to: "/tasks", name: "tasks", icon: ListChecks },
  { to: "/system", name: "system", icon: Server },
  { to: "/proxies", name: "proxies", icon: Shield },
  { to: "/seeds", name: "seeds", icon: Sprout },
] as const;

const ITEM =
  "relative flex items-center gap-3 whitespace-nowrap rounded-lg px-3 py-2 text-ui outline-none transition-colors focus-visible:ring-2 focus-visible:ring-brand-tip";

/** How a width or a padding follows the sidebar opening and closing. */
const RESIZES = "duration-200 ease-out motion-reduce:transition-none";

/** A name in the sidebar, faded out while it is folded to its icons. */
const LABEL = "transition-opacity duration-150 motion-reduce:transition-none";

/** The console: its sections on a pane of frosted glass floating at the left, the chosen one's
 * screen beside it, the console's dotted paper showing through the pane. The pane folds to its
 * icons, each section then named by its tooltip, and stays as it was left across reloads. */
export function Shell() {
  const { t } = useTranslation();
  // Whether it is folded is kept in the browser, as the theme chosen is.
  const [folded, setFolded] = useLocalStorage(
    "nullreader.sidebar.folded",
    false,
  );
  const Fold = folded ? PanelLeftOpen : PanelLeftClose;
  return (
    <div className="bg-dots isolate h-screen bg-paper text-band">
      <DotWaves />
      <nav
        className={cn(
          "fixed inset-y-3 left-3 z-10 flex flex-col gap-1 overflow-hidden rounded-2xl border border-surface/70 bg-surface/25 p-3 text-band/70 shadow-lg shadow-brand-deep/10 backdrop-blur-[2px] transition-[width]",
          RESIZES,
          folded ? "w-16" : "w-56",
        )}
      >
        <div className="mb-5 flex h-9 items-center gap-2.5 px-0.5 pt-2">
          <img
            src="/logo.png"
            alt="NullReader"
            className={cn(
              "w-auto shrink-0 transition-[height]",
              RESIZES,
              folded ? "h-5" : "h-6",
            )}
          />
          <span
            className={cn(
              "text-title font-semibold whitespace-nowrap text-band",
              LABEL,
              folded && "opacity-0",
            )}
          >
            NullReader
          </span>
        </div>
        {SECTIONS.map(({ to, name, icon: Icon }) => {
          const label = t(`sections.${name}`);
          return (
            <NavLink
              key={to}
              to={to}
              title={folded ? label : undefined}
              aria-label={label}
              className={({ isActive }) =>
                cn(ITEM, isActive ? "text-brand-deep" : "hover:text-band")
              }
            >
              {({ isActive }) => (
                <>
                  {isActive ? (
                    <motion.span
                      layoutId="section"
                      transition={spring}
                      className="absolute inset-0 rounded-lg bg-brand/10"
                    />
                  ) : null}
                  <Icon className="relative size-4 shrink-0" />
                  <span
                    className={cn("relative", LABEL, folded && "opacity-0")}
                  >
                    {label}
                  </span>
                </>
              )}
            </NavLink>
          );
        })}
        <a
          href="/docs"
          target="_blank"
          rel="noreferrer"
          title={folded ? t("apiDocs") : undefined}
          aria-label={t("apiDocs")}
          className={cn(ITEM, "mt-auto hover:text-band")}
        >
          <BookOpen className="size-4 shrink-0" />
          <span className={cn(LABEL, folded && "opacity-0")}>
            {t("apiDocs")}
          </span>
        </a>
        <button
          type="button"
          onClick={() => setFolded(!folded)}
          title={folded ? t("openSidebar") : undefined}
          aria-label={folded ? t("openSidebar") : t("foldSidebar")}
          aria-expanded={!folded}
          className={cn(ITEM, "hover:text-band")}
        >
          <Fold className="size-4 shrink-0" />
          <span className={cn(LABEL, folded && "opacity-0")}>{t("fold")}</span>
        </button>
      </nav>
      <main
        className={cn(
          "h-full overflow-auto transition-[padding]",
          RESIZES,
          folded ? "pl-[5.5rem]" : "pl-[15.5rem]",
        )}
      >
        <Outlet />
      </main>
      {/* The language and the theme, at the console's top right. */}
      <div className="fixed top-3 right-4 z-10 flex items-center gap-1">
        <LanguageMenu />
        <ThemeMenu />
      </div>
    </div>
  );
}
