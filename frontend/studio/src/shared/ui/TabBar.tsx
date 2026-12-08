import { motion } from "motion/react";
import { Tabs } from "radix-ui";
import { useId } from "react";
import { spring } from "./motion";

/** A row of tabs, the chosen one underlined (the line slides to it). Only the bar: the caller draws the content. */
export function TabBar({
  value,
  onChange,
  tabs,
}: {
  value: string;
  onChange: (value: string) => void;
  tabs: readonly { value: string; label: string }[];
}) {
  const line = useId();
  return (
    <Tabs.Root value={value} onValueChange={onChange}>
      <Tabs.List className="flex gap-6">
        {tabs.map((tab) => (
          <Tabs.Trigger
            key={tab.value}
            value={tab.value}
            className="relative py-4 text-line outline-none transition-colors hover:text-band focus-visible:text-brand data-[state=active]:text-band"
          >
            {tab.label}
            {tab.value === value ? (
              <motion.span
                layoutId={line}
                transition={spring}
                className="absolute inset-x-0 -bottom-px h-0.5 bg-band"
              />
            ) : null}
          </Tabs.Trigger>
        ))}
      </Tabs.List>
    </Tabs.Root>
  );
}
