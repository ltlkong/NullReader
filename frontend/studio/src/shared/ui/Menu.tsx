import { ChevronDown } from "lucide-react";
import { Popover } from "radix-ui";
import type { ComponentType, ReactNode } from "react";
import { cn } from "@/shared/lib";
import { popIn } from "./motion";

/** A setting shown as `icon label (count) ▾`, its panel opening under it. `open` and
 * `onOpenChange` are given when the panel closes itself (a choice made in it); `wide` for a panel
 * of several fields. */
export function Menu({
  icon: Icon,
  label,
  count,
  open,
  onOpenChange,
  wide = false,
  children,
}: {
  icon: ComponentType<{ className?: string }>;
  label: string;
  count?: number;
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
  wide?: boolean;
  children: ReactNode;
}) {
  return (
    <Popover.Root open={open} onOpenChange={onOpenChange}>
      <Popover.Trigger className="group inline-flex items-center gap-1.5 rounded-md px-2 py-1 text-ui text-line outline-none transition-colors hover:text-band focus-visible:ring-2 focus-visible:ring-brand data-[state=open]:text-band">
        <Icon className="size-4" />
        <span>{label}</span>
        {count ? (
          <span
            key={count}
            className="grid h-4 min-w-4 place-items-center rounded-full bg-brand-tip/50 px-1 text-note leading-none font-medium tabular-nums text-brand-deep animate-in zoom-in-50 motion-reduce:animate-none"
          >
            {count}
          </span>
        ) : null}
        <ChevronDown className="size-3.5 transition-transform group-data-[state=open]:rotate-180" />
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Content
          align="start"
          sideOffset={8}
          className={cn(
            "z-10 max-h-[70vh] overflow-auto rounded-lg border border-line/30 bg-surface p-3 text-ui text-band shadow-lg outline-none",
            wide ? "w-[28rem]" : "w-72",
            popIn,
          )}
        >
          {children}
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  );
}
