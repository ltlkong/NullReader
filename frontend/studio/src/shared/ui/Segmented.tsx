import { motion } from "motion/react";
import { ToggleGroup } from "radix-ui";
import { useId } from "react";
import { spring } from "./motion";

/** A small pill of choices, one of them chosen (the white pill slides to it). */
export function Segmented<T extends string>({
  value,
  onChange,
  options,
}: {
  value: T;
  onChange: (value: T) => void;
  options: readonly { value: T; label: string }[];
}) {
  const pill = useId();
  return (
    <ToggleGroup.Root
      type="single"
      value={value}
      onValueChange={(next) => next && onChange(next as T)}
      className="inline-flex gap-0.5 rounded-full border border-line/30 bg-paper p-0.5"
    >
      {options.map((option) => (
        <ToggleGroup.Item
          key={option.value}
          value={option.value}
          className="relative rounded-full px-3 py-0.5 text-note text-line outline-none transition-colors hover:text-band focus-visible:ring-2 focus-visible:ring-brand data-[state=on]:text-band"
        >
          {option.value === value ? (
            <motion.span
              layoutId={pill}
              transition={spring}
              className="absolute inset-0 rounded-full bg-surface shadow-sm"
            />
          ) : null}
          <span className="relative">{option.label}</span>
        </ToggleGroup.Item>
      ))}
    </ToggleGroup.Root>
  );
}
