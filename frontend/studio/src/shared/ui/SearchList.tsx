import { Command } from "cmdk";
import { Check, Search } from "lucide-react";

export type SearchItem = { value: string; label: string; hint?: string };

/** A list to pick one item from, narrowed as one types (by its label, its hint and its value). */
export function SearchList({
  items,
  value,
  onPick,
  placeholder,
  empty,
}: {
  items: readonly SearchItem[];
  value: string;
  onPick: (value: string) => void;
  placeholder: string;
  empty: string;
}) {
  return (
    <Command className="grid gap-2" loop>
      <div className="flex items-center gap-2 rounded border border-line/40 px-2 focus-within:border-brand">
        <Search className="size-4 text-line" />
        <Command.Input
          placeholder={placeholder}
          className="w-full bg-transparent py-1.5 outline-none placeholder:text-line/70"
        />
      </div>
      <Command.List className="max-h-64 overflow-auto">
        <Command.Empty className="px-2 py-3 text-line">{empty}</Command.Empty>
        {items.map((item) => (
          <Command.Item
            key={item.value}
            value={item.value}
            keywords={[item.label, item.hint ?? ""]}
            onSelect={() => onPick(item.value)}
            className="flex cursor-pointer items-center gap-2 rounded px-2 py-1.5 transition-colors data-[selected=true]:bg-paper"
          >
            <span className="flex-1 truncate">{item.label}</span>
            {item.hint ? (
              <span className="font-mono text-note text-line">{item.hint}</span>
            ) : null}
            <Check
              className={
                item.value === value ? "size-4 text-action" : "size-4 opacity-0"
              }
            />
          </Command.Item>
        ))}
      </Command.List>
    </Command>
  );
}
