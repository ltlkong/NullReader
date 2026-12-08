import { Check, ChevronDown } from "lucide-react";
import { DropdownMenu } from "radix-ui";
import type { ComponentType } from "react";
import { cn } from "@/shared/lib";
import { popIn } from "./motion";

/** A choice's icon, drawn before its label. */
type Icon = ComponentType<{ className?: string }>;

/**
 * One of several choices, shown as `label ▾` (its icon before it, when it has one) with the list
 * opening under it, at its start or, for one at the screen's right, its end.
 */
export function Choice<T extends string>({
  value,
  onChange,
  options,
  align = "start",
}: {
  value: T;
  onChange: (value: T) => void;
  options: readonly { value: T; label: string; icon?: Icon }[];
  align?: "start" | "end";
}) {
  const current = options.find((option) => option.value === value);
  const CurrentIcon = current?.icon;
  return (
    <DropdownMenu.Root>
      <DropdownMenu.Trigger className="group inline-flex max-w-80 items-center gap-2 rounded-md px-2 py-1.5 font-sans text-ui font-medium text-band outline-none transition-colors hover:bg-surface/70 focus-visible:ring-2 focus-visible:ring-brand data-[state=open]:bg-surface/70">
        {CurrentIcon ? <CurrentIcon className="size-4 shrink-0" /> : null}
        <span className="truncate">{current?.label}</span>
        <ChevronDown className="size-4 shrink-0 text-line transition-transform group-data-[state=open]:rotate-180" />
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content
          align={align}
          sideOffset={8}
          className={cn(
            "z-10 max-h-96 min-w-40 overflow-auto rounded-lg border border-line/30 bg-surface p-1 text-ui text-band shadow-lg",
            popIn,
          )}
        >
          <DropdownMenu.RadioGroup
            value={value}
            onValueChange={(next) => onChange(next as T)}
          >
            {options.map((option) => (
              <DropdownMenu.RadioItem
                key={option.value}
                value={option.value}
                className="flex cursor-pointer items-center justify-between gap-4 rounded px-3 py-2 outline-none transition-colors data-[highlighted]:bg-paper"
              >
                <span className="flex items-center gap-2">
                  {option.icon ? (
                    <option.icon className="size-4 text-line" />
                  ) : null}
                  {option.label}
                </span>
                <DropdownMenu.ItemIndicator>
                  <Check className="size-4 text-action" />
                </DropdownMenu.ItemIndicator>
              </DropdownMenu.RadioItem>
            ))}
          </DropdownMenu.RadioGroup>
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
  );
}
